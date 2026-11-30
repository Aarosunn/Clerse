//! Live mode of the workbench: the `Model`, the daemon connection and the UI-only state the
//! scene is derived from (ADR 0004 "UI layers"). The view code lives in `workbench.rs`; this file holds the
//! plumbing that does not draw: sending calls, feeding responses and events into the model, the
//! reconnect loop and the countdown ticker.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clerse_protocol::{Call, Event, NodeId, NodeStatus, Outcome, ServerMsg, socket_path};
use clerse_theme::motion;
use futures::StreamExt;
use gpui::{Context, Keystroke, Task, Window};
use serde_json::Value;

use super::Workbench;
use super::stats::FrameStats;
use crate::client::{self, Conn, Incoming};
use crate::derive::UiState;
use crate::state::{ModalGuard, Model};

/// A turn this UI watched end: how long it took, and when it ended (unix ms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub ms: i64,
    pub ended_ms: i64,
}

/// A finished turn's time as a window draws it: under item `item`, the last one of the reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnTime {
    pub item: usize,
    pub node: NodeId,
    /// "4s", "1m 12s".
    pub text: String,
    pub ended_ms: i64,
}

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
    /// Which pending request each canvas card shows (from the last canvas derive).
    pub request_of_item: std::collections::HashMap<(crate::scene::WinId, usize), String>,
    /// Which windows can be renamed, and the key their title is kept under (from the last derive).
    pub title_key: std::collections::HashMap<crate::scene::WinId, crate::derive::TitleKey>,
    /// Scene derives so far (one per frame at most, however many events arrived).
    pub derives: u64,
    /// Time of the derive in the frame being built, for the frame stats.
    pub derive_ms: Option<f64>,
    /// `CLERSE_FRAME_STATS` recording, if enabled.
    pub stats: Option<FrameStats>,
    /// What the camera last followed (see `camera::Follow`).
    pub follow: super::camera::Follow,
    /// Turns that ended while this UI was running, by reply node. In memory only: the protocol
    /// has no finished-at, so older turns (and every turn after a restart) show no time.
    pub turns: std::collections::HashMap<NodeId, Turn>,
    /// When each running tool use was seen to start (unix ms), by tool-use id, with its reply node.
    pub tool_started: std::collections::HashMap<String, (NodeId, i64)>,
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
            request_of_item: Default::default(),
            title_key: Default::default(),
            derives: 0,
            derive_ms: None,
            follow: Default::default(),
            turns: Default::default(),
            tool_started: Default::default(),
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
            Incoming::Msg(m) => match *m {
                ServerMsg::Event(ev) => {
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
                    self.apply_event(ev, unix_ms());
                }
                ServerMsg::Response(r) => {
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
            },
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

impl Live {
    /// Feed one daemon event to the model, and clock the turns it ends: a node that was
    /// streaming before the event and is not after it (done, failed or stopped) took from its
    /// `created_at` (the daemon makes the reply node when the turn starts) to `now_ms`.
    pub fn apply_event(&mut self, ev: Event, now_ms: i64) {
        let streaming = |m: &Model| -> Vec<(NodeId, i64)> {
            m.nodes
                .iter()
                .filter(|n| n.status == NodeStatus::Streaming)
                .map(|n| (n.id, n.created_at))
                .collect()
        };
        // A tool's time: ToolUse to ToolResult as this UI saw them (the protocol has none).
        match &ev {
            Event::ToolUse { id, node_id, .. } => {
                self.tool_started.insert(id.clone(), (*node_id, now_ms));
            }
            // The daemon sends the tool use before it asks: the owner's wait is not run time,
            // so a tool of that reply that waited for approval gets no time.
            Event::ControlRequest(req) => {
                self.tool_started.retain(|_, (n, _)| *n != req.node_id);
            }
            Event::ToolResult { tool_use_id, .. } => {
                if let Some((_, t)) = self.tool_started.remove(tool_use_id) {
                    self.ui
                        .tool_ms
                        .insert(tool_use_id.clone(), (now_ms - t).max(0) as u64);
                }
            }
            _ => {}
        }
        let before = streaming(&self.model);
        self.model.apply(ev);
        if before.is_empty() {
            return;
        }
        let after = streaming(&self.model);
        for (id, started) in before {
            // Still in the tree (not a project switch) and no longer streaming.
            let ended =
                !after.iter().any(|(a, _)| *a == id) && self.model.nodes.iter().any(|n| n.id == id);
            if ended {
                let ms = (now_ms - started).max(0);
                // A tool that never got its result will not get one now.
                self.tool_started.retain(|_, (n, _)| *n != id);
                self.ui.turn_ms.insert(id, ms as u64);
                self.turns.insert(
                    id,
                    Turn {
                        ms,
                        ended_ms: now_ms,
                    },
                );
            }
        }
    }

    /// The clocked turns shown in window `win`, each under the last item of its reply (after
    /// its tool lines). Uses the item map of the last derive.
    pub fn turn_times(&self, win: crate::scene::WinId) -> Vec<TurnTime> {
        let mut last: std::collections::HashMap<NodeId, usize> = Default::default();
        for (&(w, item), &node) in &self.node_of_item {
            // A stopped reply shows its time in its own "stopped" line.
            let stopped =
                (self.model.nodes.iter()).any(|n| n.id == node && crate::derive::was_cancelled(n));
            if w == win && self.turns.contains_key(&node) && !stopped {
                let e = last.entry(node).or_insert(item);
                *e = (*e).max(item);
            }
        }
        let mut out: Vec<TurnTime> = last
            .into_iter()
            .map(|(node, item)| TurnTime {
                item,
                node,
                text: crate::derive::format_duration(self.turns[&node].ms),
                ended_ms: self.turns[&node].ended_ms,
            })
            .collect();
        out.sort_by_key(|t| t.item);
        out
    }
}

/// The launch splash: the mark plays once per app launch over the whole window, waits for the first
/// connection, then fades out. A reconnect never brings it back (it is dropped
/// once `Gone`). The view only draws the phase.
pub struct Splash {
    started: Instant,
    launch: Duration,
    out: Duration,
    leaving: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashPhase {
    /// The launch animation is playing.
    Launch,
    /// Played, but the daemon has not answered yet: the mark hovers, its eye turning.
    Waiting,
    /// Played and connected: fading out.
    Leaving,
    /// Faded out: drop it.
    Gone,
}

impl Splash {
    /// Starts now, with the motion tokens' durations (zero with motion off).
    pub fn new() -> Self {
        Self::with_durations(
            Instant::now(),
            motion::dur((clerse_theme::mark::LAUNCH_SECS * 1000.) as u64),
            motion::dur(motion::SPLASH_OUT_MS),
        )
    }

    fn with_durations(started: Instant, launch: Duration, out: Duration) -> Self {
        Splash {
            started,
            launch,
            out,
            leaving: None,
        }
    }

    /// Seconds since the splash started (the launch animation's clock).
    pub fn seconds(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.started).as_secs_f32()
    }

    /// The phase at `now`. Leaving starts the first time it is asked after the launch has played
    /// with the daemon connected, and then runs to `Gone` whatever the connection does.
    pub fn phase(&mut self, now: Instant, connected: bool) -> SplashPhase {
        let leaving = match self.leaving {
            Some(t) => t,
            None if now < self.started + self.launch => return SplashPhase::Launch,
            None if !connected => return SplashPhase::Waiting,
            None => *self.leaving.insert(now),
        };
        if now < leaving + self.out {
            SplashPhase::Leaving
        } else {
            SplashPhase::Gone
        }
    }
}

impl Default for Splash {
    fn default() -> Self {
        Self::new()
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

/// Marks the scene dirty once a second while a request is pending (its countdown ticks) or a
/// turn is running (its seconds tick on the tab); also flushes the frame stats once the turn
/// has gone quiet.
pub fn run_ticker(window: &Window, cx: &mut Context<Workbench>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let ok = this.update(cx, |v, cx| {
                if let Some(l) = v.live_mut() {
                    if let Some(s) = &mut l.stats {
                        s.maybe_write();
                    }
                    let running = (l.model.nodes.iter()).any(|n| n.status == NodeStatus::Streaming);
                    if running || !l.model.permissions.is_empty() {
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
    fn a_tool_is_timed_from_use_to_result_as_this_ui_saw_them() {
        let mut l = live_with_streaming_reply(0);
        let result = |id: &str| Event::ToolResult {
            node_id: 2,
            tool_use_id: id.into(),
            content: "ok".into(),
            is_error: false,
            finished_at: None,
        };
        let r#use = Event::ToolUse {
            node_id: 2,
            id: "t1".into(),
            name: "Bash".into(),
            input: json!({}),
            started_at: None,
        };
        l.apply_event(result("old"), 5_000); // started before this UI: no time
        l.apply_event(r#use, 10_000);
        l.apply_event(result("t1"), 11_250);
        assert_eq!(l.ui.tool_ms.get("t1"), Some(&1250));
        assert_eq!(l.ui.tool_ms.get("old"), None);
    }

    #[test]
    fn a_tool_that_waited_for_approval_gets_no_time() {
        use clerse_protocol::PermissionRequest;
        let mut l = live_with_streaming_reply(0);
        let tool = |id: &str| Event::ToolUse {
            node_id: 2,
            id: id.into(),
            name: "Bash".into(),
            input: json!({}),
            started_at: None,
        };
        let result = |id: &str| Event::ToolResult {
            node_id: 2,
            tool_use_id: id.into(),
            content: "ok".into(),
            is_error: false,
            finished_at: None,
        };
        l.apply_event(tool("t1"), 1_000);
        l.apply_event(
            Event::ControlRequest(PermissionRequest {
                request_id: "r".into(),
                project_id: 1,
                node_id: 2,
                tool_name: "Bash".into(),
                input: json!({}),
                description: None,
                decision_reason: None,
                deadline_ms: 100_000,
                tool_use_id: None,
            }),
            1_100,
        );
        l.apply_event(result("t1"), 30_000);
        assert_eq!(l.ui.tool_ms.get("t1"), None, "the wait is not run time");
        l.apply_event(tool("t2"), 31_000);
        l.apply_event(result("t2"), 32_000);
        assert_eq!(l.ui.tool_ms.get("t2"), Some(&1000));
    }

    /// A connected model with one project holding a prompt (1) and its reply (2), which
    /// started streaming at `started`.
    fn live_with_streaming_reply(started: i64) -> Live {
        use clerse_protocol::{Node, NodeContent, Role};
        let node = |id, parent, role, status| Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status,
            content: NodeContent::default(),
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: started,
        };
        let mut l = Live::new("/w");
        l.model.on_connected();
        l.model.on_response(
            &Call::ProjectList {},
            Ok(json!([{"id": 1, "path": "/w", "name": "w", "created_at": 0}])),
        );
        l.model.on_response(
            &Call::NodeList { project_id: 1 },
            Ok(json!([
                node(1, None, Role::User, NodeStatus::Done),
                node(2, Some(1), Role::Assistant, NodeStatus::Streaming),
            ])),
        );
        l
    }

    fn result(node_id: NodeId) -> Event {
        Event::Result {
            node_id,
            text: "done".into(),
            cost_usd: None,
            session_id: None,
            usage: Value::Null,
            is_error: false,
            reason: None,
        }
    }

    #[test]
    fn a_turn_is_clocked_when_its_reply_stops_streaming() {
        let mut l = live_with_streaming_reply(1_000);
        // Still streaming: nothing to show yet.
        l.apply_event(
            Event::AssistantDelta {
                node_id: 2,
                text: "hi".into(),
            },
            3_000,
        );
        assert!(l.turns.is_empty());
        l.apply_event(result(2), 5_200);
        assert_eq!(
            l.turns.get(&2),
            Some(&Turn {
                ms: 4_200,
                ended_ms: 5_200
            })
        );
        // Later events about the finished node do not re-clock it.
        l.apply_event(result(2), 9_000);
        assert_eq!(l.turns[&2].ms, 4_200);
        // Drawn under the reply's last item: its text is item 1, a tool line would be item 2.
        l.node_of_item = [((1, 0), 1), ((1, 1), 2), ((1, 2), 2), ((7, 0), 2)].into();
        assert_eq!(
            l.turn_times(1),
            [TurnTime {
                item: 2,
                node: 2,
                text: "4s".into(),
                ended_ms: 5_200
            }]
        );
        assert!(l.turn_times(3).is_empty());
    }

    #[test]
    fn a_stopped_turn_is_clocked_and_an_old_one_is_not() {
        let mut l = live_with_streaming_reply(1_000);
        l.apply_event(
            Event::Error {
                node_id: Some(2),
                message: "cancelled".into(),
                reason: None,
            },
            2_500,
        );
        assert_eq!(l.turns[&2].ms, 1_500);
        // A turn that was already over when this UI first saw it has no time.
        let mut l = live_with_streaming_reply(1_000);
        l.model.nodes[1].status = NodeStatus::Done;
        l.apply_event(result(2), 9_000);
        assert!(l.turns.is_empty());
    }

    #[test]
    fn context_tokens_sum_what_claude_read_and_wrote() {
        let u = json!({"input_tokens": 10, "cache_read_input_tokens": 11000,
            "cache_creation_input_tokens": 700, "output_tokens": 90});
        assert_eq!(context_tokens(&u), Some(11800));
        assert_eq!(context_tokens(&Value::Null), None);
    }

    #[test]
    fn splash_plays_waits_for_the_daemon_then_leaves_for_good() {
        use SplashPhase::*;
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut s = Splash::with_durations(t0, ms(1000), ms(200));
        assert_eq!(
            s.phase(t0 + ms(500), true),
            Launch,
            "plays even if connected"
        );
        assert_eq!(s.phase(t0 + ms(1500), false), Waiting);
        assert_eq!(
            s.phase(t0 + ms(3000), true),
            Leaving,
            "fade starts when it connects"
        );
        assert_eq!(
            s.phase(t0 + ms(3100), false),
            Leaving,
            "a drop does not stop the fade"
        );
        assert_eq!(s.phase(t0 + ms(3200), false), Gone);
    }
}
