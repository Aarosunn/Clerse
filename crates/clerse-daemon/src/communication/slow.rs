use super::socket::{Events, Next, forwards};
use crate::data::store::{Kind, Thing};
use crate::features::missed;
use crate::in_time::in_place;
use crate::{App, EVENTS_KEPT, NO_PROJECT};
use clerse_protocol::{Event, EventMsg, ProjectId};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

const TEXT_KEPT_UP_TO: usize = if cfg!(test) { 16 } else { 256 };

enum Waits {
    Event(ProjectId, Arc<EventMsg>),
    AsItIsThen(LeftOut),
}

struct LeftOut {
    project: ProjectId,
    thing: Thing,
    n: u64,
    last: u64,
}

impl Waits {
    fn number(&self) -> Option<u64> {
        match self {
            Self::Event(_, event) => event.n,
            Self::AsItIsThen(left_out) => Some(left_out.n),
        }
    }

    fn told(self, app: &App, to: Option<ProjectId>) -> Result<Option<Arc<EventMsg>>, Missed> {
        match self {
            Self::Event(project, event) => Ok(forwards(to, project, &event.event).then_some(event)),
            Self::AsItIsThen(LeftOut {
                project, thing, n, ..
            }) => match project == NO_PROJECT || to == Some(project) {
                true => in_place(|| whole(app, thing, n)),
                false => Ok(None),
            },
        }
    }

    fn is_deletion(&self) -> bool {
        matches!(
            self,
            Self::Event(_, event) if matches!(
                event.event,
                Event::NodeDeleted { .. } | Event::AsideDeleted { .. } | Event::ChatWiped { .. }
            )
        )
    }
}

#[derive(Default)]
pub(super) struct Slow {
    waits: VecDeque<Waits>,
}

pub(super) struct Missed(pub u64);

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
    fn comes_whole(&mut self, thing: Thing) -> Option<&mut LeftOut> {
        let since_a_deletion = (self.waits.iter_mut().rev()).take_while(|w| !w.is_deletion());
        since_a_deletion
            .filter_map(|waits| match waits {
                Waits::AsItIsThen(left_out) => Some(left_out),
                Waits::Event(..) => None,
            })
            .find(|left_out| left_out.thing == thing)
    }

    fn take_in(&mut self, project: ProjectId, event: Arc<EventMsg>) -> Result<(), Missed> {
        let text_of = adds_text_to(&event.event);
        let about = text_of.or_else(|| is_all_of(&event.event));
        if let Some(left_out) = about.and_then(|thing| self.comes_whole(thing)) {
            left_out.last = event.n.unwrap_or(left_out.last);
            return Ok(());
        }
        let waits = match (text_of, event.n) {
            (Some(thing), Some(n)) if self.waits.len() >= TEXT_KEPT_UP_TO => {
                Waits::AsItIsThen(LeftOut {
                    project,
                    thing,
                    n,
                    last: n,
                })
            }
            _ => Waits::Event(project, event),
        };
        self.waits.push_back(waits);
        match self.waits.len().checked_sub(EVENTS_KEPT) {
            Some(n @ 1..) => Err(Missed(n as u64)),
            _ => Ok(()),
        }
    }

    fn take_in_all(&mut self, rx: &mut Events) -> Result<(), Missed> {
        loop {
            match rx.try_recv() {
                Ok((project, event)) => self.take_in(project, event)?,
                Err(TryRecvError::Lagged(n)) => return Err(Missed(n)),
                Err(TryRecvError::Empty | TryRecvError::Closed) => return Ok(()),
            }
        }
    }

    async fn take_in_until_too_much(&mut self, rx: Option<&mut Events>) -> Missed {
        let Some(rx) = rx else {
            return std::future::pending().await;
        };
        loop {
            let taken = match rx.recv().await {
                Ok((project, event)) => self.take_in(project, event),
                Err(RecvError::Lagged(n)) => return Missed(n),
                Err(RecvError::Closed) => return std::future::pending().await,
            };
            if let Err(too_much) = taken {
                return too_much;
            }
        }
    }

    fn first(&mut self, app: &App, to: Option<ProjectId>) -> Result<Option<Arc<EventMsg>>, Missed> {
        while let Some(first) = self.waits.pop_front() {
            let told = first.told(app, to)?;
            if told.is_some() {
                return Ok(told);
            }
        }
        Ok(None)
    }

    fn comes_at_its_last(&mut self, left_out: LeftOut) {
        let n = left_out.last;
        let behind = self.waits.iter().position(|w| w.number() > Some(n));
        let waits = Waits::AsItIsThen(LeftOut { n, ..left_out });
        self.waits.insert(behind.unwrap_or(self.waits.len()), waits);
    }

    pub(super) fn before(
        &mut self,
        rx: Option<&mut Events>,
        app: &App,
        at: u64,
        to: Option<ProjectId>,
    ) -> Result<Vec<Arc<EventMsg>>, Missed> {
        if let Some(rx) = rx {
            self.take_in_all(rx)?;
        }
        let later = self.waits.iter().position(|w| w.number() > Some(at));
        let later = self.waits.split_off(later.unwrap_or(self.waits.len()));
        let mut before = vec![];
        for waits in std::mem::replace(&mut self.waits, later) {
            match waits {
                Waits::AsItIsThen(left_out) if left_out.last > at => {
                    self.comes_at_its_last(left_out);
                }
                _ => before.extend(waits.told(app, to)?),
            }
        }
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
            if let Err(Missed(n)) = taken {
                return Next::Missed(n);
            }
            match self.first(app, to) {
                Ok(Some(event)) => return Next::Event(event),
                Ok(None) => {}
                Err(Missed(n)) => return Next::Missed(n),
            }
            let Some(rx) = rx else {
                return std::future::pending().await;
            };
            match rx.recv().await {
                Ok((project, event)) => {
                    if let Err(Missed(n)) = self.take_in(project, event) {
                        return Next::Missed(n);
                    }
                }
                Err(RecvError::Lagged(n)) => return Next::Missed(n),
                Err(RecvError::Closed) => return Next::Closed,
            }
        }
    }

    pub(super) async fn while_nobody_reads(&mut self, rx: &mut Option<Events>) -> Next {
        let Missed(n) = self.take_in_until_too_much(rx.as_mut()).await;
        Next::Missed(n)
    }

    pub(super) async fn write(
        &mut self,
        wr: &mut OwnedWriteHalf,
        rx: Option<&mut Events>,
        out: &str,
    ) -> Result<bool, Missed> {
        tokio::select! {
            biased;
            written = wr.write_all(out.as_bytes()) => Ok(written.is_ok()),
            too_much = self.take_in_until_too_much(rx) => Err(too_much),
        }
    }
}

fn whole(app: &App, thing: Thing, n: u64) -> Result<Option<Arc<EventMsg>>, Missed> {
    let now = missed::as_it_is(app, thing).map_err(|e| {
        let why = e.message;
        eprintln!("clerse-daemon: {thing:?} is not told whole: {why}");
        Missed(1)
    })?;
    let now = now.into_iter().next();
    let now = now.filter(|now| is_all_of(&now.event).is_some());
    Ok(now.map(|now| Arc::new(EventMsg { n: Some(n), ..now })))
}
