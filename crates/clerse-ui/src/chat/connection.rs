//! The workbench's two loops: the daemon connection (connect, pump messages into the model,
//! reconnect) and the once-a-second ticker.

use std::time::Duration;

use clerse_protocol::{Event, ServerMsg, socket_path};
use futures::StreamExt;
use gpui::{Context, Task, Window};

use super::live::unix_ms;
use crate::app::client::{Finder, Incoming};
use crate::app::workbench::Workbench;
use crate::state::NoDaemon;

/// Deltas applied in one go at most (a long backlog still lets frames through).
const MAX_BATCH: usize = 256;

/// A streamed piece of text: many arrive per frame, and nothing reads the scene between two.
fn is_delta(m: &Incoming) -> bool {
    matches!(m, Incoming::Msg(m) if matches!(&**m, ServerMsg::Event(ev)
        if matches!(**ev, Event::AssistantDelta { .. } | Event::AsideDelta { .. })))
}

/// Connects (starting the daemon if none runs, replacing an older one: [`Finder`]), pumps messages
/// into the model, and tries again every second after the daemon goes away. On reconnect the model
/// reloads the tree. Until then the first failure stays on screen: why the daemon did not start
/// says more than the "can't reach" of each later try.
pub fn run_connection(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let socket = socket_path();
        let mut finder = Finder::default();
        let mut failure: Option<String> = None;
        loop {
            let path = socket.clone();
            let restart = this.update(cx, |v, _| {
                v.live_mut()
                    .is_some_and(|l| std::mem::take(&mut l.model.restart_daemon))
            });
            let Ok(restart) = restart else {
                return; // window closed
            };
            let (back, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = finder.find(&path, restart);
                    (finder, result)
                })
                .await;
            finder = back;
            match result {
                Ok((conn, mut rx)) => {
                    failure = None;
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
                    // A message taken while gathering deltas, applied on its own next.
                    let mut held: Option<Incoming> = None;
                    loop {
                        let msg = match held.take() {
                            Some(m) => m,
                            None => match rx.next().await {
                                Some(m) => m,
                                None => break,
                            },
                        };
                        // Deltas that have already arrived are applied at once: one derive and
                        // one notify for a burst, not one per delta. Any other message is applied
                        // alone, after a derive of everything before it (as it always was).
                        let mut batch = vec![msg];
                        while is_delta(&batch[0]) && batch.len() < MAX_BATCH {
                            match rx.try_recv() {
                                Ok(m) if is_delta(&m) => batch.push(m),
                                Ok(m) => {
                                    held = Some(m);
                                    break;
                                }
                                _ => break,
                            }
                        }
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
                            return;
                        }
                    }
                }
                Err(no) => {
                    let no = match no {
                        NoDaemon::Down(why) => NoDaemon::Down(failure.get_or_insert(why).clone()),
                        other => {
                            failure = None;
                            other
                        }
                    };
                    let ok = this.update_in(cx, |v, window, cx| {
                        v.with_live(window, cx, |l| l.model.on_unreachable(no));
                    });
                    if ok.is_err() {
                        return;
                    }
                }
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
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
                if let Some(l) = v.live_mut() {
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
        });
        let aside = ev(Event::AsideDelta {
            aside_id: 1,
            text: "b".into(),
        });
        assert!(is_delta(&delta) && is_delta(&aside));
        assert!(!is_delta(&ev(Event::NodeDeleted { node_id: 2 })));
        assert!(!is_delta(&Incoming::Closed("gone".into())));
    }
}
