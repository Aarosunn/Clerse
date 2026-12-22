//! The workbench's two loops: the daemon connection (connect, pump messages into the model,
//! reconnect) and the once-a-second ticker.

use std::collections::VecDeque;
use std::task::Poll;
use std::time::Duration;

use clerse_protocol::{Event, ServerMsg, socket_path};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{AsyncWindowContext, BackgroundExecutor, Context, Task, WeakEntity, Window};

use super::live::unix_ms;
use crate::app::client::{Finder, Incoming};
use crate::app::workbench::Workbench;

/// Messages applied in one go at most.
const MAX_BATCH: usize = 256;

/// So many messages, streamed text aside, wait only when the window falls behind the daemon.
const BEHIND: usize = 16;

/// A streamed piece of text: many arrive per frame, and nothing reads the scene between two.
fn is_delta(m: &Incoming) -> bool {
    matches!(m, Incoming::Msg(m) if matches!(&**m, ServerMsg::Event(ev)
        if matches!(**ev, Event::AssistantDelta { .. } | Event::ThinkingDelta { .. }
            | Event::ToolOutput { .. } | Event::AsideDelta { .. })))
}

/// How many of the messages that wait are applied at once, for one derive. Pieces of text are
/// gathered; any other message goes alone, after a derive of everything before it. A window that is
/// behind takes all of them, as it takes the whole tree on a reconnect: with a derive for each it
/// would never catch up once a derive takes longer than the next message.
fn together(waiting: &VecDeque<Incoming>) -> usize {
    if waiting.iter().filter(|m| !is_delta(m)).count() >= BEHIND {
        return waiting.len();
    }
    waiting.iter().take_while(|m| is_delta(m)).count().max(1)
}

/// Applies what the daemon says until the connection is gone. False: the window is.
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
            v.with_live(window, cx, |l| {
                for msg in batch {
                    l.on_incoming(msg);
                }
            });
            if let Some(s) = v.live_mut().and_then(|l| l.stats.as_mut()) {
                s.handled(t);
            }
        });
        if ok.is_err() {
            return false;
        }
        // Frames and input have their turn after each step, whatever waits: when a step takes longer
        // than the next message needs to come, there is always one.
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

/// Connects (starting the daemon if none runs, replacing an older one: [`Finder`]), pumps messages
/// into the model, and tries again every second after the daemon goes away. On reconnect the model
/// reloads the tree.
pub fn run_connection(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    let look = |executor: &BackgroundExecutor, mut finder: Finder, pressed| {
        executor.spawn(async move {
            let result = finder.find(&socket_path(), pressed);
            (finder, result)
        })
    };
    // The first look begins here, beside the window's first frame: neither waits for the other.
    let mut looking = look(cx.background_executor(), Finder::default(), false);
    cx.spawn_in(window, async move |this, cx| {
        loop {
            let (finder, result) = looking.await;
            match result {
                Ok((conn, rx)) => {
                    let ok = this.update_in(cx, |v, window, cx| {
                        v.with_live(window, cx, |l| {
                            l.conn = Some(conn);
                            let calls = l.model.on_connected();
                            l.send_all(calls);
                        });
                    });
                    if ok.is_err() {
                        return; // window closed
                    }
                    if !pump(&this, cx, rx).await {
                        return;
                    }
                }
                Err(no) => {
                    let ok = this.update_in(cx, |v, window, cx| {
                        v.with_live(window, cx, |l| l.model.on_unreachable(no));
                    });
                    if ok.is_err() {
                        return;
                    }
                }
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let pressed = this.update(cx, |v, _| {
                v.live_mut()
                    .is_some_and(|l| std::mem::take(&mut l.model.restart_daemon))
            });
            let Ok(pressed) = pressed else {
                return; // window closed
            };
            looking = look(cx.background_executor(), finder, pressed);
        }
    })
}

/// Marks the scene dirty once a second while a request is pending (its countdown ticks) or a
/// turn is running (its seconds tick on the tab); also flushes the frame stats once the turn
/// has gone quiet.
pub fn run_ticker(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        // When this tick last asked for a redraw (`Model::ticks`: the Hub's minute texts).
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
                    // Hub inbox answers whose undo window ended (hub::live::Held).
                    let due =
                        crate::hub::live::due(&mut l.model.menu, &l.model.permissions, unix_ms());
                    if !due.is_empty() {
                        l.send_all(due);
                    }
                    let now = unix_ms();
                    if l.model.ticks(now, drawn) {
                        drawn = now;
                        l.dirty = true;
                        cx.notify();
                    }
                }
                v.tick_shells(cx);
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
        // Behind: everything.
        let mut many: VecDeque<_> = (1..BEHIND).map(|_| gone()).collect();
        assert_eq!(together(&many), 1);
        many.extend([text(), gone()]);
        assert_eq!(together(&many), BEHIND + 1);
    }
}
            offset: None,
