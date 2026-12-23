//! The workbench's two loops: the daemon connection and the once-a-second ticker.

use std::collections::VecDeque;
use std::task::Poll;
use std::time::{Duration, Instant};

use clerse_protocol::{Event, ServerMsg, socket_path};
use futures::StreamExt;
use futures::channel::{mpsc::UnboundedReceiver, oneshot};
use gpui::{AsyncWindowContext, BackgroundExecutor, Context, Task, WeakEntity, Window};

use super::live::unix_ms;
use crate::app::client::{Finder, Incoming};
use crate::app::workbench::Workbench;

const MAX_BATCH: usize = 256;

const BEHIND: usize = 16;

fn is_delta(m: &Incoming) -> bool {
    matches!(m, Incoming::Msg(m) if matches!(&**m, ServerMsg::Event(ev)
        if matches!(**ev, Event::AssistantDelta { .. } | Event::ThinkingDelta { .. }
            | Event::ToolOutput { .. } | Event::AsideDelta { .. })))
}

/// How many of the messages that wait are applied for one derive. Pieces of text are gathered; any
/// other message goes alone, after a derive of everything before it. A window that is behind takes
/// all of them: with a derive for each it would never catch up.
fn together(waiting: &VecDeque<Incoming>) -> usize {
    if waiting.iter().filter(|m| !is_delta(m)).count() >= BEHIND {
        return waiting.len();
    }
    waiting.iter().take_while(|m| is_delta(m)).count().max(1)
}

/// Until the connection is gone. False: the window is.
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
    /// [`Finder::daemon`].
    daemon: i64,
    wait: Duration,
}

/// At once; but an app too slow for the daemon is let go of, reads everything again and is let go
/// of again, so the wait grows with each connection to the same daemon that held only briefly.
fn pause(last: Option<Lost>, daemon: i64, held: Duration) -> Duration {
    match last {
        Some(last) if last.daemon == daemon && held < HELD => {
            (last.wait * 2).clamp(SECOND, LONGEST)
        }
        _ => Duration::ZERO,
    }
}

/// On a thread of its own: it can take longer than the executor's few may be held.
async fn wait_for(mut finder: Finder, wait: Duration) -> Option<Finder> {
    let (done, waited) = oneshot::channel();
    std::thread::spawn(move || {
        finder.wait(&socket_path(), wait);
        done.send(finder).ok()
    });
    waited.await.ok()
}

/// Connects ([`Finder`] starts the daemon, or replaces an older one), pumps messages into the
/// model, and connects again when the connection is lost.
pub fn run_connection(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    let look = |executor: &BackgroundExecutor, mut finder: Finder, pressed| {
        executor.spawn(async move {
            let result = finder.find(&socket_path(), pressed);
            (finder, result)
        })
    };
    let mut looking = look(cx.background_executor(), Finder::default(), None);
    cx.spawn_in(window, async move |this, cx| {
        let mut last = None;
        let mut _late = Task::ready(());
        loop {
            let (mut finder, result) = looking.await;
            match result {
                Ok((conn, rx)) => {
                    let since = Instant::now();
                    let ok = this.update_in(cx, |v, window, cx| {
                        v.with_live(window, cx, |l| {
                            l.conn = Some(conn);
                            let calls = l.model.on_connected();
                            l.send_all(calls);
                        });
                    });
                    if ok.is_err() {
                        return;
                    }
                    if !pump(&this, cx, rx).await {
                        return;
                    }
                    let this = this.clone();
                    _late = cx.spawn(async move |cx| {
                        cx.background_executor().timer(SECOND).await;
                        let late = |v: &mut Workbench, window: &mut Window, cx: &mut Context<_>| {
                            v.with_live(window, cx, |l| l.model.on_late());
                        };
                        this.update_in(cx, late).ok();
                    });
                    let daemon = finder.daemon();
                    let wait = pause(last, daemon, since.elapsed());
                    last = Some(Lost { daemon, wait });
                    if !wait.is_zero() {
                        let Some(back) = wait_for(finder, wait).await else {
                            return;
                        };
                        finder = back;
                    }
                }
                Err(no) => {
                    let ok = this.update_in(cx, |v, window, cx| {
                        v.with_live(window, cx, |l| l.model.on_unreachable(no));
                    });
                    if ok.is_err() {
                        return;
                    }
                    cx.background_executor().timer(SECOND).await;
                }
            }
            let pressed = this.update(cx, |v, _| v.live_mut().and_then(|l| l.model.pressed.take()));
            let Ok(pressed) = pressed else {
                return;
            };
            looking = look(cx.background_executor(), finder, pressed);
        }
    })
}

pub fn run_ticker(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let mut drawn = unix_ms();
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
                        let pending = &l.model.permissions;
                        let due = crate::hub::live::due(&mut l.model.menu, pending, unix_ms());
                        due.iter().for_each(|call| l.model.answer_sent(call));
                        if !due.is_empty() {
                            l.send_all(due);
                        }
                    }
                    let now = unix_ms();
                    if l.model.ticks(now, drawn) {
                        drawn = now;
                        l.touch([]);
                        cx.notify();
                    }
                }
                v.tick_shells(cx);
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
        let ev = |e: Event| Incoming::Msg(Box::new(ServerMsg::Event(Box::new(e))));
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
