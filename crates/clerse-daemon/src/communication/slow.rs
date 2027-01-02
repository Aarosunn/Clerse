use super::socket::{Events, Next, forwards};
use crate::data::store::{Kind, Thing};
use crate::features::missed;
use crate::in_time::in_place;
use crate::{App, EVENTS_KEPT, NO_PROJECT};
use clerse_protocol::{Event, EventMsg, ProjectId};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

const TEXT_KEPT_UP_TO: usize = if cfg!(test) { 16 } else { 256 };

enum Waits {
    Event(ProjectId, Arc<EventMsg>),
    AsItIsThen(ProjectId, Thing, u64),
}

impl Waits {
    fn number(&self) -> Option<u64> {
        match self {
            Self::Event(_, event) => event.n,
            Self::AsItIsThen(.., n) => Some(*n),
        }
    }
}

#[derive(Default)]
pub(super) struct Slow {
    waits: VecDeque<Waits>,
    comes_whole: HashSet<Thing>,
}

pub(super) struct TooMuch(pub u64);

fn adds_text_to(event: &Event) -> Option<Thing> {
    match event {
        Event::AssistantDelta { node_id, .. }
        | Event::ThinkingDelta { node_id, .. }
        | Event::ToolOutput { node_id, .. } => Some(Thing::of(Kind::Node, *node_id)),
        Event::AsideDelta { aside_id, .. } => Some(Thing::of(Kind::Aside, *aside_id)),
        _ => None,
    }
}

fn is_all_of(event: &Event) -> Option<Thing> {
    match event {
        Event::NodeCreated { node } | Event::NodeUpdated { node } => {
            Some(Thing::of(Kind::Node, node.id))
        }
        Event::AsideUpdated { aside } => Some(Thing::of(Kind::Aside, aside.id)),
        _ => None,
    }
}

impl Slow {
    fn take_in(&mut self, project: ProjectId, event: Arc<EventMsg>) -> Result<(), TooMuch> {
        let text_of = adds_text_to(&event.event);
        let about = text_of.or_else(|| is_all_of(&event.event));
        if about.is_some_and(|thing| self.comes_whole.contains(&thing)) {
            return Ok(());
        }
        let waits = match (text_of, event.n) {
            (Some(thing), Some(n)) if self.waits.len() >= TEXT_KEPT_UP_TO => {
                self.comes_whole.insert(thing);
                Waits::AsItIsThen(project, thing, n)
            }
            _ => Waits::Event(project, event),
        };
        if let Waits::Event(_, event) = &waits
            && matches!(
                event.event,
                Event::NodeDeleted { .. } | Event::AsideDeleted { .. } | Event::ChatWiped { .. }
            )
        {
            self.comes_whole.clear();
        }
        self.waits.push_back(waits);
        match self.waits.len().checked_sub(EVENTS_KEPT) {
            Some(n @ 1..) => Err(TooMuch(n as u64)),
            _ => Ok(()),
        }
    }

    fn take_in_all(&mut self, rx: &mut Events) -> Result<(), TooMuch> {
        loop {
            match rx.try_recv() {
                Ok((project, event)) => self.take_in(project, event)?,
                Err(TryRecvError::Lagged(n)) => return Err(TooMuch(n)),
                Err(TryRecvError::Empty | TryRecvError::Closed) => return Ok(()),
            }
        }
    }

    async fn take_in_until_too_much(&mut self, rx: Option<&mut Events>) -> TooMuch {
        let Some(rx) = rx else {
            return std::future::pending().await;
        };
        loop {
            let taken = match rx.recv().await {
                Ok((project, event)) => self.take_in(project, event),
                Err(RecvError::Lagged(n)) => return TooMuch(n),
                Err(RecvError::Closed) => return std::future::pending().await,
            };
            if let Err(too_much) = taken {
                return too_much;
            }
        }
    }

    fn first(&mut self, app: &App, to: Option<ProjectId>) -> Option<Arc<EventMsg>> {
        while let Some(first) = self.waits.pop_front() {
            match first {
                Waits::Event(project, event) if forwards(to, project, &event.event) => {
                    return Some(event);
                }
                Waits::Event(..) => {}
                Waits::AsItIsThen(project, thing, n) => {
                    self.comes_whole.remove(&thing);
                    if project == NO_PROJECT || to == Some(project) {
                        let now = in_place(|| whole(app, thing, n));
                        if now.is_some() {
                            return now;
                        }
                    }
                }
            }
        }
        None
    }

    pub(super) fn before(
        &mut self,
        rx: Option<&mut Events>,
        app: &App,
        at: u64,
        to: Option<ProjectId>,
    ) -> Result<Vec<Arc<EventMsg>>, TooMuch> {
        if let Some(rx) = rx {
            self.take_in_all(rx)?;
        }
        let is_before = |waits: &Waits| waits.number().is_none_or(|n| n <= at);
        let later = self.waits.iter().position(|waits| !is_before(waits));
        let later = self.waits.split_off(later.unwrap_or(self.waits.len()));
        let before = std::iter::from_fn(|| self.first(app, to)).collect();
        self.waits = later;
        Ok(before)
    }

    pub(super) async fn next(
        &mut self,
        rx: &mut Option<Events>,
        app: &App,
        to: Option<ProjectId>,
    ) -> Next {
        loop {
            let taken = match rx.as_mut() {
                Some(rx) => self.take_in_all(rx),
                None => Ok(()),
            };
            if let Err(TooMuch(n)) = taken {
                return Next::Missed(n);
            }
            if let Some(event) = self.first(app, to) {
                return Next::Event(event);
            }
            let Some(rx) = rx else {
                return std::future::pending().await;
            };
            match rx.recv().await {
                Ok((project, event)) => {
                    if let Err(TooMuch(n)) = self.take_in(project, event) {
                        return Next::Missed(n);
                    }
                }
                Err(RecvError::Lagged(n)) => return Next::Missed(n),
                Err(RecvError::Closed) => return Next::Closed,
            }
        }
    }

    pub(super) async fn while_nobody_reads(&mut self, rx: &mut Option<Events>) -> Next {
        let TooMuch(n) = self.take_in_until_too_much(rx.as_mut()).await;
        Next::Missed(n)
    }

    pub(super) async fn write(
        &mut self,
        wr: &mut OwnedWriteHalf,
        rx: Option<&mut Events>,
        out: &str,
    ) -> Result<bool, TooMuch> {
        tokio::select! {
            biased;
            written = wr.write_all(out.as_bytes()) => Ok(written.is_ok()),
            too_much = self.take_in_until_too_much(rx) => Err(too_much),
        }
    }
}

fn whole(app: &App, thing: Thing, n: u64) -> Option<Arc<EventMsg>> {
    let now = missed::as_it_is(app, thing).unwrap_or_else(|e| {
        let why = e.message;
        eprintln!("clerse-daemon: {thing:?} is not told whole: {why}");
        vec![]
    });
    let now = now.into_iter().next()?;
    let stands = is_all_of(&now.event).is_some();
    stands.then(|| Arc::new(EventMsg { n: Some(n), ..now }))
}
