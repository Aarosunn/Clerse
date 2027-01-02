use std::collections::VecDeque;
use std::pin::pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use clerse_protocol::{Event, ServerMsg, daemon_socket};
use futures::StreamExt;
use futures::channel::{mpsc::UnboundedReceiver, oneshot};
use futures::future::select;
use gpui::{AsyncWindowContext, BackgroundExecutor, Context, Task, WeakEntity, Window};

use crate::app::client::remote;
use crate::app::client::{Connection, Finder, Incoming};
use crate::app::workbench::Workbench;
use crate::state::no_daemon::{FarState, NoDaemon, Press};

mod updates;

const MAX_BATCH: usize = 256;

const BEHIND: usize = 16;

fn is_delta(m: &Incoming) -> bool {
    matches!(m, Incoming::Msg(m) if matches!(&**m, ServerMsg::Event(ev)
        if matches!(ev.event, Event::AssistantDelta { .. } | Event::ThinkingDelta { .. }
            | Event::ToolOutput { .. } | Event::AsideDelta { .. })))
}

fn together(waiting: &VecDeque<Incoming>) -> usize {
    if waiting.iter().filter(|m| !is_delta(m)).count() >= BEHIND {
        return waiting.len();
    }
    waiting.iter().take_while(|m| is_delta(m)).count().max(1)
}

pub(crate) async fn pump(
    this: &WeakEntity<Workbench>,
    cx: &mut AsyncWindowContext,
    mut rx: UnboundedReceiver<Incoming>,
) -> bool {
    let mut waiting = VecDeque::new();
    loop {
        if waiting.is_empty() {
            match rx.next().await {
                Some(m) => waiting.push_back(m),
                None => return true,
            }
        }
        while waiting.len() < MAX_BATCH
            && let Ok(m) = rx.try_recv()
        {
            waiting.push_back(m);
        }
        let batch = waiting.drain(..together(&waiting)).collect::<Vec<_>>();
        let ok = this.update_in(cx, |v, window, cx| {
            let t = std::time::Instant::now();
            v.hear(window, cx, batch);
            if let Some(s) = v.live_mut().and_then(|l| l.stats.as_mut()) {
                s.handled(t);
            }
        });
        if ok.is_err() {
            return false;
        }
        let mut asked = false;
        std::future::poll_fn(|cx| {
            if std::mem::replace(&mut asked, true) {
                return Poll::Ready(());
            }
            cx.waker().wake_by_ref();
            Poll::Pending
        })
        .await;
    }
}

const SECOND: Duration = Duration::from_secs(1);

const HELD: Duration = Duration::from_secs(60);

const LONGEST: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Lost {
    daemon: i64,
    wait: Duration,
}

fn pause(last: Option<Lost>, daemon: i64, held: Duration) -> Duration {
    match last {
        Some(last) if last.daemon == daemon && held < HELD => {
            (last.wait * 2).clamp(SECOND, LONGEST)
        }
        _ => Duration::ZERO,
    }
}

pub enum Way {
    Here(Finder),
    Far(Box<remote::Finder>),
}

enum Next {
    Looks,
    After(Duration),
    OnPress,
    OnPressOrAfter(Duration),
}

impl Way {
    fn find(&mut self, pressed: Option<Press>) -> Result<Connection, NoDaemon> {
        match self {
            Way::Here(finder) => finder.find(&daemon_socket(), pressed),
            Way::Far(finder) => {
                pressed.into_iter().for_each(|press| finder.press(press));
                finder.find()
            }
        }
    }

    fn daemon(&self) -> i64 {
        match self {
            Way::Here(finder) => finder.daemon(),
            Way::Far(finder) => finder.daemon(),
        }
    }

    fn after(&self, no: &NoDaemon) -> Next {
        match (self, no) {
            (Way::Here(_), _) => Next::After(SECOND),
            (_, NoDaemon::Far { is, .. }) if *is == FarState::Opening => Next::Looks,
            (_, NoDaemon::Old { .. }) => Next::OnPressOrAfter(updates::AGAIN),
            _ => Next::OnPress,
        }
    }
}

async fn wait_for(mut finder: Finder, wait: Duration) -> Option<Way> {
    let (done, waited) = oneshot::channel();
    std::thread::spawn(move || {
        finder.wait(&daemon_socket(), wait);
        done.send(Way::Here(finder)).ok()
    });
    waited.await.ok()
}

fn show(
    this: &WeakEntity<Workbench>,
    no: NoDaemon,
    cx: &mut AsyncWindowContext,
) -> gpui::Result<()> {
    this.update_in(cx, |v, window, cx| {
        v.with_live(window, cx, |l| l.model.on_unreachable(no));
    })
}

fn on_late(this: WeakEntity<Workbench>, cx: &AsyncWindowContext) -> Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SECOND).await;
        let late = |v: &mut Workbench, window: &mut Window, cx: &mut Context<_>| {
            v.with_live(window, cx, |l| l.model.on_late());
        };
        this.update_in(cx, late).ok();
    })
}

async fn pressed(this: &WeakEntity<Workbench>, cx: &mut AsyncWindowContext) {
    let is_pressed = |v: &Workbench| v.live_ref().is_some_and(|l| l.model.pressed.is_some());
    let (tx, rx) = oneshot::channel();
    let mut tx = Some(tx);
    let looks = this.update(cx, |v, cx| {
        let mut look = move |v: &Workbench| {
            if let Some(tx) = tx.take_if(|_| is_pressed(v)) {
                tx.send(()).ok();
            }
        };
        look(v);
        cx.observe_self(move |v, _| look(v))
    });
    if let Ok(_looks) = looks {
        rx.await.ok();
    }
}

pub fn run_connection(way: Way, window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    let look = |executor: &BackgroundExecutor, mut way: Way, pressed| {
        executor.spawn(async move {
            let result = way.find(pressed);
            (way, result)
        })
    };
    let mut looking = look(cx.background_executor(), way, None);
    cx.spawn_in(window, async move |this, cx| {
        let mut last = None;
        let mut _late = Task::ready(());
        let mut _updates = Task::ready(());
        loop {
            let (mut way, result) = looking.await;
            match result {
                Ok((conn, rx)) => {
                    let since = Instant::now();
                    let ok = this.update_in(cx, |v, window, cx| {
                        if let Some(met) = &conn.met {
                            v.meet(met, window, cx);
                        }
                        v.with_live(window, cx, |l| {
                            l.conn = Some(conn);
                            let calls = l.model.on_connected();
                            l.send_all(calls);
                        });
                    });
                    if ok.is_err() {
                        return;
                    }
                    _updates = updates::keep_up(&mut way, &this, cx);
                    if !pump(&this, cx, rx).await {
                        return;
                    }
                    _late = on_late(this.clone(), cx);
                    let daemon = way.daemon();
                    let wait = pause(last, daemon, since.elapsed());
                    last = Some(Lost { daemon, wait });
                    way = match way {
                        Way::Here(finder) if !wait.is_zero() => {
                            let Some(back) = wait_for(finder, wait).await else {
                                return;
                            };
                            back
                        }
                        Way::Far(finder) if !wait.is_zero() => {
                            if show(&this, finder.out_of_reach(), cx).is_err() {
                                return;
                            }
                            pressed(&this, cx).await;
                            Way::Far(finder)
                        }
                        way => way,
                    };
                }
                Err(no) => {
                    let next = way.after(&no);
                    if show(&this, no, cx).is_err() {
                        return;
                    }
                    match next {
                        Next::Looks => {}
                        Next::After(wait) => cx.background_executor().timer(wait).await,
                        Next::OnPress => pressed(&this, cx).await,
                        Next::OnPressOrAfter(wait) => {
                            let waited = cx.background_executor().timer(wait);
                            select(pin!(pressed(&this, cx)), waited).await;
                        }
                    }
                }
            }
            let pressed = this.update(cx, |v, _| v.live_mut().and_then(|l| l.model.pressed.take()));
            let Ok(pressed) = pressed else {
                return;
            };
            looking = look(cx.background_executor(), way, pressed);
        }
    })
}

pub fn run_ticker(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let mut drawn = super::live::unix_ms();
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let ok = this.update(cx, |v, cx| {
                let front = v.in_front;
                if let Some(l) = v.live_mut() {
                    l.look(front);
                    if let Some(s) = &mut l.stats {
                        s.maybe_write();
                    }
                    if l.model.connected || l.model.is_away() {
                        let now = l.model.unix_ms();
                        let pending = &l.model.permissions;
                        let due = crate::hub::live::due(&mut l.model.menu, pending, now);
                        due.iter().for_each(|call| l.model.answer_sent(call));
                        if !due.is_empty() {
                            l.send_all(due);
                        }
                    }
                    let now = l.model.unix_ms();
                    if l.model.ticks(now, drawn) {
                        drawn = now;
                        l.touch([]);
                        cx.notify();
                    }
                }
                v.tick_shells(cx);
                v.look_at_docked_files(cx);
                v.look_where_copies_go(cx);
                v.look_for_erased();
                v.keep_unsent(cx);
            });
            if ok.is_err() {
                return;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_keeps_losing_the_connection_waits_ever_longer() {
        let secs = Duration::from_secs;
        let mut last = None;
        let mut waits = vec![];
        for _ in 0..8 {
            let wait = pause(last, 1, secs(5));
            last = Some(Lost { daemon: 1, wait });
            waits.push(wait.as_secs());
        }
        assert_eq!(waits, [0, 1, 2, 4, 8, 16, 30, 30]);
        assert_eq!(pause(last, 1, secs(60)), secs(0), "it kept up for a minute");
    }

    #[test]
    fn a_new_daemon_is_connected_to_at_once_and_counted_anew() {
        let secs = Duration::from_secs;
        let slow = Lost {
            daemon: 1,
            wait: secs(16),
        };
        assert_eq!(pause(Some(slow), 2, secs(5)), secs(0));
        let first = Lost {
            daemon: 2,
            wait: secs(0),
        };
        assert_eq!(pause(Some(first), 2, secs(5)), secs(1));
    }

    #[test]
    fn only_streamed_text_is_gathered_into_one_batch() {
        let ev = |e: Event| Incoming::msg(ServerMsg::event(e));
        let delta = ev(Event::AssistantDelta {
            node_id: 2,
            text: "a".into(),
            offset: None,
        });
        let aside = ev(Event::AsideDelta {
            aside_id: 1,
            text: "b".into(),
            offset: None,
        });
        assert!(is_delta(&delta) && is_delta(&aside));
        assert!(!is_delta(&ev(Event::NodeDeleted { node_id: 2 })));
        assert!(!is_delta(&Incoming::Closed("gone".into())));

        let gone = || ev(Event::NodeDeleted { node_id: 2 });
        let text = || {
            ev(Event::ToolOutput {
                node_id: 2,
                id: "t".into(),
                text: "a".into(),
            })
        };
        let some = VecDeque::from([text(), text(), gone(), text()]);
        assert_eq!(together(&some), 2);
        assert_eq!(together(&VecDeque::from([gone(), text()])), 1);
        let mut many: VecDeque<_> = (1..BEHIND).map(|_| gone()).collect();
        assert_eq!(together(&many), 1);
        many.extend([text(), gone()]);
        assert_eq!(together(&many), BEHIND + 1);
    }
}
