//! Live mode of the workbench: the `Model`, the daemon connection and the UI-only state the
//! scene is derived from (ADR 0004 "UI layers"). The view code lives in `app/workbench`; this file holds the
//! plumbing that does not draw: sending calls, feeding responses and events into the model, the
//! reconnect loop and the countdown ticker.

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clerse_protocol::{Call, Event, NodeId, Outcome, ServerMsg, socket_path};
use clerse_theme::motion;
use futures::StreamExt;
use gpui::{Context, Keystroke, Task, Window};
use serde_json::Value;

use crate::app::client::{self, Conn, Incoming};
use crate::app::stats::FrameStats;
use crate::app::workbench::Workbench;
use crate::canvas::scene::WinId;
use crate::derive::UiState;
use crate::state::{ModalGuard, Model};

/// Deltas applied in one go at most (a long backlog still lets frames through).
const MAX_BATCH: usize = 256;

/// A streamed piece of text: many arrive per frame, and nothing reads the scene between two.
fn is_delta(m: &Incoming) -> bool {
    matches!(m, Incoming::Msg(m) if matches!(&**m, ServerMsg::Event(ev)
        if matches!(**ev, Event::AssistantDelta { .. } | Event::AsideDelta { .. })))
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
    pub node_of_item: std::collections::HashMap<(crate::canvas::scene::WinId, usize), NodeId>,
    pub win_of_node: std::collections::HashMap<NodeId, crate::canvas::scene::WinId>,
    /// Which pending request each canvas card shows (from the last canvas derive).
    pub request_of_item: std::collections::HashMap<(crate::canvas::scene::WinId, usize), String>,
    /// Which windows can be renamed, and the key their title is kept under (from the last derive).
    pub title_key: std::collections::HashMap<crate::canvas::scene::WinId, crate::derive::TitleKey>,
    /// The daemon window each thread window shows (`Derived::daemon_window`, from the last
    /// derive): its tip is what `chat.get_mode`, `chat.set_mode` and `chat.clear` name.
    pub daemon_window:
        std::collections::HashMap<crate::canvas::scene::WinId, crate::derive::DaemonWindow>,
    /// The branches folded onto a message's switcher, and the message each version pill flips
    /// where an item stands for it (from the last derive).
    pub docks: Vec<crate::derive::Dock>,
    pub attempt_node: std::collections::HashMap<(crate::canvas::scene::WinId, usize), NodeId>,
    /// Scene derives so far (one per frame at most, however many events arrived).
    pub derives: u64,
    /// Time of the derive in the frame being built, for the frame stats.
    pub derive_ms: Option<f64>,
    /// `CLERSE_FRAME_STATS` recording, if enabled.
    pub stats: Option<FrameStats>,
    /// What the camera last followed (see `camera::Follow`).
    pub follow: crate::canvas::camera::Follow,
    /// Every chat's section as drawn (`Derived::sections`): what gestures start from.
    pub sections: Vec<crate::canvas::section::Drawn>,
    /// The chats that were closed at the last derive, so the next one can tell one came back.
    pub closed_chats: std::collections::BTreeSet<NodeId>,
    /// The last derive had the saved canvas, so the next one can tell what changed since.
    pub canvas_shown: bool,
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
            daemon_window: Default::default(),
            docks: vec![],
            attempt_node: Default::default(),
            derives: 0,
            derive_ms: None,
            follow: Default::default(),
            sections: vec![],
            closed_chats: Default::default(),
            canvas_shown: false,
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
        // Undo tokens, given back as each call is written or fails. A test's outbox is answered
        // by call (`Model::on_response`), so its handed-out calls stay unsent.
        let tokens = if cfg!(test) && self.conn.is_none() {
            vec![None; calls.len()]
        } else {
            self.model.batch_tokens(&calls)
        };
        for (call, token) in calls.into_iter().zip(tokens) {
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
            match res {
                Ok(req) => self.model.on_sent(req, token),
                Err(msg) => {
                    self.model.on_unwritten(&call, token); // prompts come back
                    self.model.set_error(msg);
                }
            }
        }
        self.dirty = true;
    }

    pub fn on_incoming(&mut self, msg: Incoming) {
        match msg {
            Incoming::Msg(m) => match *m {
                ServerMsg::Event(ev) => {
                    let ev = *ev;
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
                    let fetch = match &ev {
                        // The breakdown behind a stored snapshot: one small call.
                        Event::ContextUsage { node_id, .. } => Some(*node_id),
                        _ => None,
                    };
                    // Only a result arriving now, never one read back from history.
                    let failed = match &ev {
                        Event::ToolResult {
                            node_id,
                            tool_use_id,
                            is_error: true,
                            ..
                        } => Some((*node_id, tool_use_id.clone())),
                        _ => None,
                    };
                    self.model.apply(ev);
                    if let Some(node_id) = fetch {
                        self.send_all(vec![Call::ContextUsage { node_id }]);
                    }
                    if let Some((node_id, tool)) = failed {
                        let calls = crate::viewer::open_failed_command(&self.model, node_id, &tool);
                        self.send_all(calls);
                    }
                }
                ServerMsg::Response(r) => {
                    let Some(call) = self.conn.as_mut().and_then(|c| c.take(r.id)) else {
                        return;
                    };
                    let result = match r.outcome {
                        Outcome::Result(v) => Ok(v),
                        Outcome::Error(e) => Err(e),
                    };
                    let next = self.model.on_answer(r.id, &call, result);
                    self.send_all(next);
                }
            },
            Incoming::Closed(why) => {
                if let Some(mut conn) = self.conn.take() {
                    for (req, call) in conn.drain() {
                        self.model.on_lost(req, &call);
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
    /// The finished turns shown in each window, each under the last item of its reply (after
    /// its tool lines). The time is the daemon's (`finished_at - created_at`), so it exists for
    /// every turn whose end the daemon recorded, not only the ones this UI watched. Uses the
    /// item map of the last derive. One pass over the items for all windows.
    pub fn turn_times(&self) -> HashMap<WinId, Vec<TurnTime>> {
        let nodes: HashMap<NodeId, &clerse_protocol::Node> =
            self.model.nodes.iter().map(|n| (n.id, n)).collect();
        let mut last: HashMap<(WinId, NodeId), usize> = HashMap::new();
        for (&(w, item), &node) in &self.node_of_item {
            let Some(n) = nodes.get(&node) else {
                continue;
            };
            // A stopped reply shows its time in its own "stopped" line.
            if n.content.finished_at.is_some() && !crate::derive::was_cancelled(n) {
                let e = last.entry((w, node)).or_insert(item);
                *e = (*e).max(item);
            }
        }
        let mut out: HashMap<WinId, Vec<TurnTime>> = HashMap::new();
        for ((w, node), item) in last {
            let n = nodes[&node];
            let (Some(ms), Some(ended_ms)) = (crate::derive::turn_ms(n), n.content.finished_at)
            else {
                continue;
            };
            out.entry(w).or_default().push(TurnTime {
                item,
                node,
                text: crate::derive::format_duration(ms),
                ended_ms,
            });
        }
        for v in out.values_mut() {
            v.sort_by_key(|t| t.item);
        }
        out
    }
}

/// The launch splash: the mark plays once per app launch over the whole window, holds a moment,
/// waits for the first project list, then fades out (artifact `wsplash`). A press or a key skips
/// it. A reconnect never brings it back (it is dropped once `Gone`). The view only draws the
/// phase. Time comes from the caller (gpui's executor clock, which tests drive).
pub struct Splash {
    started: Instant,
    launch: Duration,
    out: Duration,
    leaving: Option<Instant>,
    /// Held at this many seconds into the launch (the `splash` fixture's
    /// `CLERSE_SPLASH_AT`, for shots of one moment): it never leaves.
    frozen: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashPhase {
    /// The launch animation is playing (or the settled mark holds after it).
    Launch,
    /// Played, but the daemon has not sent the project list yet: the mark hovers, its eye turning.
    Waiting,
    /// Played and loaded, or skipped: fading out.
    Leaving,
    /// Faded out: drop it.
    Gone,
}

impl Splash {
    /// Starts at `now`, with the motion tokens' durations (zero with motion off).
    pub fn new(now: Instant) -> Self {
        let launch = (clerse_theme::mark::LAUNCH_SECS * 1000.) as u64 + motion::SPLASH_HOLD_MS;
        Self::with_durations(now, motion::dur(launch), motion::dur(motion::SPLASH_OUT_MS))
    }

    fn with_durations(started: Instant, launch: Duration, out: Duration) -> Self {
        Splash {
            started,
            launch,
            out,
            leaving: None,
            frozen: None,
        }
    }

    /// Hold the splash at `seconds` into the launch, whatever the clock or motion setting says.
    pub fn freeze(&mut self, seconds: f32) {
        self.frozen = Some(seconds);
    }

    /// The moment it is held at ([`Splash::freeze`]).
    pub fn frozen(&self) -> Option<f32> {
        self.frozen
    }

    /// Seconds since the splash started (the launch animation's clock).
    pub fn seconds(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.started).as_secs_f32()
    }

    /// The phase at `now`. Leaving starts the first time it is asked after the launch has played
    /// with the project list in (or at a skip), and then runs to `Gone` whatever the connection
    /// does.
    pub fn phase(&mut self, now: Instant, loaded: bool) -> SplashPhase {
        let leaving = match self.leaving {
            _ if self.frozen.is_some() => return SplashPhase::Launch,
            Some(t) => t,
            None if now < self.started + self.launch => return SplashPhase::Launch,
            None if !loaded => return SplashPhase::Waiting,
            None => *self.leaving.insert(now),
        };
        if now < leaving + self.out {
            SplashPhase::Leaving
        } else {
            SplashPhase::Gone
        }
    }

    /// A press or a key at `now`: the splash leaves from here, connected or not (the user
    /// chose to go on). Returns whether it took the input: not in its first moment (a press
    /// that launched the app must not skip it), nor once it is leaving.
    pub fn skip(&mut self, now: Instant) -> bool {
        let armed = now >= self.started + Duration::from_millis(motion::SPLASH_SKIP_AFTER_MS);
        if !armed || self.leaving.is_some() {
            return false;
        }
        self.leaving = Some(now);
        true
    }
}

/// Tokens in the context after a turn: everything the LAST API call read plus what it wrote.
/// `usage` itself sums every call of the turn (a tool call makes two), so it over-counts; its
/// `iterations` list has one entry per call. Header-only fallback for when the daemon has no
/// `context.usage` snapshot.
fn context_tokens(usage: &Value) -> Option<u64> {
    let usage = usage
        .get("iterations")
        .and_then(Value::as_array)
        .and_then(|a| a.last())
        .filter(|l| l.is_object())
        .unwrap_or(usage);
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

    /// A connected model with one project holding a prompt (1) and its reply (2), which
    /// started streaming at `started`.
    fn live_with_streaming_reply(started: i64) -> Live {
        use clerse_protocol::{Node, NodeContent, NodeStatus, Role};
        let node = |id, parent, role, status| Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status,
            content: NodeContent::default(),
            account_id: 1,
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

    fn turn_times(l: &Live, win: WinId) -> Vec<TurnTime> {
        l.turn_times().remove(&win).unwrap_or_default()
    }

    #[test]
    fn a_turn_shows_the_daemons_finished_at_not_this_uis_clock() {
        let mut l = live_with_streaming_reply(1_000);
        // Running, or ended with no recorded end (a daemon restart): no time.
        l.node_of_item = [((1, 0), 1), ((1, 1), 2), ((1, 2), 2), ((7, 0), 2)].into();
        assert!(turn_times(&l, 1).is_empty());
        // The daemon's node_updated carries `finished_at`; the Result event alone does not.
        l.model.apply(result(2));
        assert!(turn_times(&l, 1).is_empty());
        l.model.nodes[1].content.finished_at = Some(5_200);
        // Drawn under the reply's last item: its text is item 1, a tool line would be item 2.
        assert_eq!(
            turn_times(&l, 1),
            [TurnTime {
                item: 2,
                node: 2,
                text: "4s".into(),
                ended_ms: 5_200
            }]
        );
        assert!(turn_times(&l, 3).is_empty());
    }

    #[test]
    fn a_command_that_fails_opens_its_output_and_a_passing_one_does_not() {
        let mut l = live_with_streaming_reply(1_000);
        let run = |l: &mut Live, id: &str, name: &str, is_error: bool| {
            for ev in [
                Event::ToolUse {
                    node_id: 2,
                    id: id.into(),
                    name: name.into(),
                    kind: crate::fixtures::kind_of(name),
                    input: json!({"command": "false", "file_path": "/w/a"}),
                    started_at: None,
                    text_offset: None,
                },
                Event::ToolResult {
                    node_id: 2,
                    tool_use_id: id.into(),
                    content: "Exit code 1".into(),
                    is_error,
                    finished_at: None,
                    files: vec![],
                },
            ] {
                l.on_incoming(Incoming::Msg(Box::new(ServerMsg::Event(Box::new(ev)))));
            }
            std::mem::take(&mut l.outbox)
        };
        assert_eq!(run(&mut l, "ok", "Bash", false), []);
        assert_eq!(run(&mut l, "read", "Read", true), [], "only a command");
        let calls = run(&mut l, "bad", "Bash", true);
        assert!(
            matches!(
                calls[..],
                [Call::ViewCreate {
                    node_id: Some(2),
                    ..
                }]
            ),
            "{calls:?}"
        );
    }

    #[test]
    fn a_stopped_turn_shows_its_time_in_its_own_row_not_under_the_reply() {
        use clerse_protocol::EndReason;
        let mut l = live_with_streaming_reply(1_000);
        l.node_of_item = [((1, 1), 2)].into();
        l.model.apply(Event::Error {
            node_id: Some(2),
            message: "cancelled".into(),
            reason: Some(EndReason::Cancelled),
        });
        l.model.nodes[1].content.finished_at = Some(2_500);
        assert!(turn_times(&l, 1).is_empty());
    }

    #[test]
    fn context_tokens_use_the_last_api_call_when_the_result_lists_them() {
        // allow.ndjson shape: the totals sum two calls, the single iteration is the last one.
        let u = serde_json::json!({"input_tokens": 4, "cache_read_input_tokens": 52299,
            "cache_creation_input_tokens": 28759, "output_tokens": 198,
            "iterations": [{"input_tokens": 2, "output_tokens": 115,
                "cache_read_input_tokens": 38912, "cache_creation_input_tokens": 3234}]});
        assert_eq!(context_tokens(&u), Some(42_263));
        // Empty or missing iterations: the totals.
        let u = serde_json::json!({"input_tokens": 5, "iterations": []});
        assert_eq!(context_tokens(&u), Some(5));
    }

    #[test]
    fn context_tokens_sum_what_claude_read_and_wrote() {
        let u = json!({"input_tokens": 10, "cache_read_input_tokens": 11000,
            "cache_creation_input_tokens": 700, "output_tokens": 90});
        assert_eq!(context_tokens(&u), Some(11800));
        assert_eq!(context_tokens(&Value::Null), None);
    }

    #[test]
    fn splash_plays_waits_for_the_project_list_then_leaves_for_good() {
        use SplashPhase::*;
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut s = Splash::with_durations(t0, ms(1000), ms(200));
        assert_eq!(s.phase(t0 + ms(500), true), Launch, "plays even if loaded");
        assert_eq!(s.phase(t0 + ms(1500), false), Waiting);
        assert_eq!(
            s.phase(t0 + ms(3000), true),
            Leaving,
            "fade starts when the project list is in"
        );
        assert_eq!(
            s.phase(t0 + ms(3100), false),
            Leaving,
            "a drop does not stop the fade"
        );
        assert_eq!(s.phase(t0 + ms(3200), false), Gone);
    }

    /// C28 (artifact `wsplash`): the launch holds its settled mark 0.5 s before leaving, and a
    /// press or key skips the splash, loaded or not, once it has been up 50 ms.
    #[test]
    fn splash_holds_after_the_launch_and_a_press_skips_it() {
        use SplashPhase::*;
        if !motion::disabled() {
            let launch = Splash::new(Instant::now()).launch;
            assert_eq!(
                launch.as_millis() as u64,
                (clerse_theme::mark::LAUNCH_SECS * 1000.) as u64 + 500
            );
        }
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut s = Splash::with_durations(t0, ms(1000), ms(200));
        assert!(!s.skip(t0 + ms(30)), "too early: the launch's own press");
        assert_eq!(s.phase(t0 + ms(40), false), Launch);
        assert!(s.skip(t0 + ms(400)));
        assert!(!s.skip(t0 + ms(450)), "already leaving");
        assert_eq!(
            s.phase(t0 + ms(500), false),
            Leaving,
            "skipped while offline"
        );
        assert_eq!(s.phase(t0 + ms(600), false), Gone);
    }
}
