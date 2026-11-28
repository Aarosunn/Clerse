//! Live mode of the workbench: the `Model`, the daemon connection and the UI-only state the
//! scene is derived from (PLAN §1). The view code lives in `workbench.rs`; this file holds the
//! plumbing that does not draw: sending calls, feeding responses and events into the model, the
//! reconnect loop and the countdown ticker.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clerse_protocol::{Call, Event, NodeId, Outcome, ServerMsg, socket_path};
use futures::StreamExt;
use gpui::{Context, Keystroke, Task, Window};
use serde_json::Value;

use super::Workbench;
use super::stats::FrameStats;
use crate::client::{self, Conn, Incoming};
use crate::derive::UiState;
use crate::state::{ModalGuard, Model};

pub struct Live {
    pub model: Model,
    pub ui: UiState,
    pub conn: Option<Conn>,
    pub guard: ModalGuard,
    /// Origin of the guard's clock (tests move it to step time).
    pub started: Instant,
    /// Events or keys changed the model since the last derive (re-derived once per frame).
    pub dirty: bool,
    /// Which node each thread item shows / which window shows a node (from the last derive).
    pub node_of_item: std::collections::HashMap<(crate::scene::WinId, usize), NodeId>,
    pub win_of_node: std::collections::HashMap<NodeId, crate::scene::WinId>,
    /// Scene derives so far (one per frame at most, however many events arrived).
    pub derives: u64,
    /// Time of the derive in the frame being built, for the frame stats.
    pub derive_ms: Option<f64>,
    /// `CLERSE_FRAME_STATS` recording, if enabled.
    pub stats: Option<FrameStats>,
    /// What the camera last brought into view: (selected node, its window, the window's rect,
    /// pending requests). The camera moves again only when this changes.
    pub followed: Option<(
        Option<NodeId>,
        crate::scene::WinId,
        crate::scene::Rect,
        usize,
    )>,
    /// The fresh project whose "New thread" window was centred.
    pub centred: Option<clerse_protocol::ProjectId>,
    /// Tests: calls sent while there is no connection land here instead of failing.
    #[cfg(test)]
    pub outbox: Vec<Call>,
}

impl Live {
    pub fn new(cwd: &str) -> Self {
        Live {
            model: Model::new(cwd),
            ui: UiState {
                minimap: true,
                // The camera scales the label (chrome::zoom_label): 100% = natural size (D3).
                zoom_percent: 100,
                ..UiState::default()
            },
            conn: None,
            guard: ModalGuard::default(),
            started: Instant::now(),
            dirty: true,
            node_of_item: Default::default(),
            win_of_node: Default::default(),
            derives: 0,
            derive_ms: None,
            followed: None,
            centred: None,
            stats: FrameStats::from_env(),
            #[cfg(test)]
            outbox: vec![],
        }
    }

    /// Monotonic clock for the modal guard.
    pub fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Tell the guard what is in front, so its grace period starts when the request appears.
    pub fn sync_guard(&mut self) {
        let now = self.now_ms();
        self.guard.sync(self.model.front_request(), now);
    }

    pub fn send_all(&mut self, calls: Vec<Call>) {
        for call in calls {
            #[cfg(test)]
            if self.conn.is_none() {
                self.outbox.push(call);
                continue;
            }
            let res = match self.conn.as_mut() {
                Some(conn) => conn
                    .send(call.clone())
                    .map_err(|e| format!("send failed: {e}")),
                None => Err("not connected".to_string()),
            };
            if let Err(msg) = res {
                self.model.on_send_failed(&call); // prompts come back
                self.model.set_error(msg);
            }
        }
        self.dirty = true;
    }

    pub fn on_incoming(&mut self, msg: Incoming) {
        match msg {
            Incoming::Msg(ServerMsg::Event(ev)) => {
                if let Some(s) = &mut self.stats {
                    s.event(
                        matches!(ev, Event::AssistantDelta { .. }),
                        matches!(ev, Event::Result { .. }),
                    );
                }
                if let Event::Result {
                    node_id, ref usage, ..
                } = ev
                    && let Some(n) = context_tokens(usage)
                {
                    // Keyed by the thread's head node (WinId = head NodeId).
                    let head = self
                        .win_of_node
                        .get(&node_id)
                        .map_or(node_id, |&w| w as NodeId);
                    self.ui.context_tokens.insert(head, n);
                }
                self.model.apply(ev);
            }
            Incoming::Msg(ServerMsg::Response(r)) => {
                let Some(call) = self.conn.as_mut().and_then(|c| c.take(r.id)) else {
                    return;
                };
                let result = match r.outcome {
                    Outcome::Result(v) => Ok(v),
                    Outcome::Error(e) => Err(e),
                };
                let next = self.model.on_response(&call, result);
                self.send_all(next);
            }
            Incoming::Closed(why) => {
                if let Some(mut conn) = self.conn.take() {
                    for call in conn.drain() {
                        self.model.on_send_failed(&call);
                    }
                }
                self.model.on_disconnected(&why);
            }
        }
        self.sync_guard();
        self.dirty = true;
    }
}

/// Tokens in the context after a turn: everything claude read plus what it wrote.
fn context_tokens(usage: &Value) -> Option<u64> {
    let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
    let total = n("input_tokens")
        + n("cache_read_input_tokens")
        + n("cache_creation_input_tokens")
        + n("output_tokens");
    (total > 0).then_some(total)
}

/// Wall clock for the scene (tab ages, countdowns), unix ms.
pub fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Connects (spawning the daemon on first try), pumps messages into the model, and reconnects
/// every second after the daemon goes away. On reconnect the model reloads the tree.
pub fn run_connection(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let socket = socket_path();
        let mut first = true;
        loop {
            let path = socket.clone();
            let spawn_ok = first;
            let result = cx
                .background_executor()
                .spawn(async move {
                    if spawn_ok {
                        client::connect_or_spawn(&path)
                    } else {
                        client::connect(&path).map_err(|e| {
                            format!("can't reach clerse-daemon at {}: {e}", path.display())
                        })
                    }
                })
                .await;
            first = false;
            match result {
                Ok((conn, mut rx)) => {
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
                    while let Some(msg) = rx.next().await {
                        let ok = this.update_in(cx, |v, window, cx| {
                            let t = std::time::Instant::now();
                            v.with_live(window, cx, |l| l.on_incoming(msg));
                            if let Some(s) = v.live_mut().and_then(|l| l.stats.as_mut()) {
                                s.handled(t);
                            }
                        });
                        if ok.is_err() {
                            return;
                        }
                    }
                }
                Err(e) => {
                    let ok = this.update_in(cx, |v, window, cx| {
                        v.with_live(window, cx, |l| {
                            if l.model.status != e {
                                l.model.set_error(e.clone());
                            }
                        });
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

/// Marks the scene dirty once a second while a request is pending, so its countdown ticks;
/// also flushes the frame stats once the turn has gone quiet.
pub fn run_ticker(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let ok = this.update(cx, |v, cx| {
                if let Some(l) = v.live_mut() {
                    if let Some(s) = &mut l.stats {
                        s.maybe_write();
                    }
                    if !l.model.permissions.is_empty() {
                        l.dirty = true;
                        cx.notify();
                    }
                }
            });
            if ok.is_err() {
                return;
            }
        }
    })
}

/// gpui keystroke → the key names `Model::key` understands (see state.rs docs).
pub fn key_name(ks: &Keystroke) -> Option<String> {
    let m = &ks.modifiers;
    // Option-typed characters (macOS): alt alone with a produced char is text.
    if m.alt
        && !m.control
        && !m.platform
        && let Some(ch) = ks.key_char.as_ref().filter(|c| !c.is_empty())
    {
        return Some(ch.clone());
    }
    if m.control || m.alt || m.platform {
        let prefix = if m.control {
            "ctrl-"
        } else if m.alt {
            "alt-"
        } else {
            "cmd-"
        };
        return Some(format!("{prefix}{}", ks.key));
    }
    match ks.key.as_str() {
        "enter" | "escape" | "backspace" | "delete" | "left" | "right" | "up" | "down" | "home"
        | "end" | "tab" => Some(ks.key.clone()),
        "space" => Some(" ".into()),
        _ => ks.key_char.clone().filter(|c| !c.is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn context_tokens_sum_what_claude_read_and_wrote() {
        let u = json!({"input_tokens": 10, "cache_read_input_tokens": 11000,
            "cache_creation_input_tokens": 700, "output_tokens": 90});
        assert_eq!(context_tokens(&u), Some(11800));
        assert_eq!(context_tokens(&Value::Null), None);
    }
}
