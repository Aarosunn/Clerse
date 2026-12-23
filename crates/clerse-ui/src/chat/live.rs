//! Live mode of the workbench: the `Model`, the daemon connection and the UI-only state the
//! scene is derived from (ADR 0004 "UI layers"). The view code lives in `app/workbench`; this file
//! sends calls and feeds responses and events into the model. The loops that do so over time are
//! in `connection`.

use crate::state::IdMap;
use std::collections::{BTreeSet, HashMap};
use std::io::ErrorKind;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use clerse_protocol::{Call, Event, NodeId, NodeStatus, Outcome, ServerMsg};
use gpui::Keystroke;
use serde_json::Value;

use crate::app::client::{Conn, Incoming};
use crate::app::stats::FrameStats;
use crate::canvas::scene::WinId;
use crate::derive::{Lit, LitOn, Scope, UiState};
use crate::state::{ModalGuard, Model};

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
    pub looks: crate::state::looks::Looks,
    pub conn: Option<Conn>,
    pub guard: ModalGuard,
    /// Origin of the guard's clock (tests move it to step time).
    pub started: Instant,
    /// Something changed since the last derive (one per frame follows): anything may have.
    pub dirty: bool,
    /// Only the chats of these messages did (none: time went by), unless `dirty`.
    touched: Option<BTreeSet<NodeId>>,
    /// Which node each thread item shows / which window shows a node (from the last derive).
    pub node_of_item: IdMap<(crate::canvas::scene::WinId, usize), NodeId>,
    pub win_of_node: IdMap<NodeId, crate::canvas::scene::WinId>,
    /// Which pending request each canvas card shows (from the last canvas derive).
    pub request_of_item: std::collections::HashMap<(crate::canvas::scene::WinId, usize), String>,
    /// The requests each window shows cards of, in order, and since when it is these.
    cards_since: HashMap<WinId, (Vec<(String, usize)>, u64)>,
    /// Which windows can be renamed, and the key their title is kept under (from the last derive).
    pub title_key: std::collections::HashMap<crate::canvas::scene::WinId, crate::derive::TitleKey>,
    /// The daemon window each thread window shows (`Derived::daemon_window`, from the last
    /// derive): its tip is what `chat.get_mode`, `chat.set_mode` and `chat.clear` name.
    pub daemon_window:
        std::collections::HashMap<crate::canvas::scene::WinId, crate::derive::DaemonWindow>,
    /// The docked branches, the messages whose counters each item carries, the docked branch a node
    /// is in, and the nodes drawn nowhere (from the last derive).
    pub docks: Vec<crate::derive::Dock>,
    pub counters_of: std::collections::HashMap<(crate::canvas::scene::WinId, usize), Vec<NodeId>>,
    pub folded: IdMap<NodeId, crate::canvas::scene::WinId>,
    /// Each chat's and branch's agents (and shells), as listed.
    pub sides: crate::derive::Sides,
    pub hidden: std::collections::HashSet<NodeId>,
    /// `Model::selected` at the last derive.
    pub was_selected: Option<NodeId>,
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
    /// The line window `win` goes on in (`DaemonWindow::line`): what its text box, model picks and
    /// held messages are kept under.
    pub fn line_in(&self, win: crate::canvas::scene::WinId) -> crate::canvas::scene::WinId {
        self.daemon_window.get(&win).map_or(win, |w| w.line)
    }

    /// The chat in whose section window `win` stands (its first message): its own chat, except for
    /// a branch `/clear` cut loose, which stays where it was. For anything but the place, ask
    /// `Model::root_of`.
    pub fn section_of(&self, win: NodeId) -> NodeId {
        let tiled =
            (self.sections.iter()).find(|d| d.layout.root == win || d.open.branches.contains(&win));
        tiled.map_or_else(|| crate::btw::root_of(&self.model, win), |d| d.layout.root)
    }

    /// Whether a window is one of those [`Live::section_of`] puts into the section of `chat`.
    pub fn in_section(&self, chat: NodeId) -> impl Fn(NodeId) -> bool + '_ {
        let mut of: HashMap<NodeId, NodeId> = HashMap::new();
        for d in &self.sections {
            for win in [d.layout.root].iter().chain(&d.open.branches) {
                of.entry(*win).or_insert(d.layout.root);
            }
        }
        move |win| {
            let tiled = of.get(&win).copied();
            tiled.unwrap_or_else(|| crate::btw::root_of(&self.model, win)) == chat
        }
    }

    /// The chat of the section the selection is in.
    pub fn selected_section(&self) -> Option<NodeId> {
        let node = self.model.live_selected()?;
        let win = self.win_of_node.get(&node).map_or(node, |&w| w as NodeId);
        Some(self.section_of(win))
    }

    /// The window that shows line `line`.
    pub fn win_of_line(&self, line: crate::canvas::scene::WinId) -> crate::canvas::scene::WinId {
        (self.win_of_node.get(&(line as NodeId))).map_or(line, |&w| w)
    }

    pub fn new(cwd: &str) -> Self {
        Live {
            model: Model::new(cwd),
            ui: UiState {
                minimap: true,
                // The camera scales the label (chrome::zoom_label): 100% = natural size (D3).
                zoom_percent: 100,
                ..UiState::default()
            },
            looks: Default::default(),
            conn: None,
            guard: ModalGuard::default(),
            started: clerse_theme::motion::now(),
            dirty: true,
            touched: None,
            node_of_item: Default::default(),
            win_of_node: Default::default(),
            request_of_item: Default::default(),
            cards_since: Default::default(),
            title_key: Default::default(),
            daemon_window: Default::default(),
            docks: vec![],
            counters_of: Default::default(),
            folded: Default::default(),
            sides: Default::default(),
            hidden: Default::default(),
            was_selected: None,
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

    /// Has what is on screen of the accounts' usage and, with a context panel open, of that chat's
    /// context asked for again when that is due. `front`: the window is in front.
    pub fn look(&mut self, front: bool) {
        if !self.model.connected {
            self.looks = Default::default(); // asked again once there is a daemon
            return;
        }
        let line = self.ui.context_open;
        let context = line.and_then(|line| self.last_reply(line, |s| s != NodeStatus::Streaming));
        let usage = self.model.shows_usage();
        let mut calls = self.looks.due(usage, context, front, self.now_ms());
        // A reply that failed may have no numbers: those of the last whole one are shown then.
        let asks = (calls.iter()).any(|c| matches!(c, Call::ContextRefresh { .. }));
        let whole = line.filter(|_| asks);
        let whole = whole.and_then(|line| self.last_reply(line, |s| s == NodeStatus::Done));
        if let Some(node_id) = whole.filter(|n| Some(*n) != context)
            && !self.model.context.contains_key(&node_id)
        {
            calls.push(Call::ContextUsage { node_id });
        }
        self.ask(calls);
    }

    /// The newest reply in the window of `line` whose status `is` the one meant.
    fn last_reply(
        &self,
        line: crate::canvas::scene::WinId,
        is: impl Fn(NodeStatus) -> bool,
    ) -> Option<NodeId> {
        use clerse_protocol::Role;
        let win = self.win_of_line(line);
        (self.model.nodes.iter())
            .filter(|n| n.role == Role::Assistant && is(n.status))
            .filter(|n| self.win_of_node.get(&n.id) == Some(&win) && !self.hidden.contains(&n.id))
            .map(|n| n.id)
            .max()
    }

    /// Monotonic clock for the modal guard.
    pub fn now_ms(&self) -> u64 {
        clerse_theme::motion::since(self.started).as_millis() as u64
    }

    /// Tell the guard what is in front, so its grace period starts when the request appears.
    pub fn sync_guard(&mut self) {
        let now = self.now_ms();
        let front = self.model.front_request();
        let front = front.map(|id| (id, self.model.given(id)));
        self.guard.sync(front, now);
    }

    /// The cards were drawn anew: since when each window has the ones it has, each at the question
    /// it shows.
    pub fn note_cards(&mut self) {
        let now = self.now_ms();
        let mut cards: HashMap<WinId, Vec<(usize, String)>> = HashMap::new();
        for ((win, item), id) in &self.request_of_item {
            (cards.entry(*win).or_default()).push((*item, id.clone()));
        }
        let was = std::mem::take(&mut self.cards_since);
        for (win, mut ids) in cards {
            ids.sort_unstable();
            let ids: Vec<_> = (ids.into_iter())
                .map(|(_, id)| {
                    let given = self.model.given(&id);
                    (id, given)
                })
                .collect();
            let since = match was.get(&win) {
                Some((same, since)) if *same == ids => *since,
                _ => now,
            };
            self.cards_since.insert(win, (ids, since));
        }
    }

    /// The cards of window `win`, or the question one of them shows, are not the ones that stood
    /// there a moment ago: a click there may have been meant for what was under the pointer before.
    pub fn cards_just_came(&self, win: WinId) -> bool {
        let Some((cards, since)) = self.cards_since.get(&win) else {
            return true;
        };
        // The next question may be due and not drawn yet.
        cards.iter().any(|(id, n)| self.model.given(id) != *n)
            || self.now_ms().saturating_sub(*since) < crate::state::MODAL_GRACE_MS
    }

    /// The grace period starts again from now.
    pub fn restart_guard(&mut self) {
        let now = self.now_ms();
        self.guard.restart(now);
    }

    /// Something changed in the chats of `nodes` alone (none: what they say of the time may have).
    pub fn touch(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.touched.get_or_insert_default().extend(nodes);
    }

    /// What changed since the last call; `None`: nothing.
    pub fn take_change(&mut self) -> Option<Scope> {
        let touched = self.touched.take();
        match std::mem::take(&mut self.dirty) {
            true => Some(Scope::All),
            false => touched.map(Scope::Chats),
        }
    }

    pub fn send_all(&mut self, calls: Vec<Call>) {
        self.ask(calls);
        self.dirty = true;
    }

    /// Sends calls that only read: nothing shown changes by asking, unless they do not get out.
    pub fn ask(&mut self, calls: Vec<Call>) {
        // Undo tokens, given back as each call is written or fails. A test's outbox is answered
        // by call (`Model::on_response`), so its handed-out calls stay unsent. With the daemon away
        // it is as in the app: they are not written.
        let outbox = cfg!(test) && self.conn.is_none() && self.model.connected;
        let tokens = if outbox {
            vec![None; calls.len()]
        } else {
            self.model.batch_tokens(&calls)
        };
        for (call, token) in calls.into_iter().zip(tokens) {
            #[cfg(test)]
            if outbox {
                self.outbox.push(call);
                continue;
            }
            let res = match self.conn.as_mut() {
                Some(conn) => conn.send(call.clone()),
                None => Err(ErrorKind::NotConnected.into()),
            };
            match res {
                Ok(req) => self.model.on_sent(req, token),
                Err(e) => {
                    self.dirty = true;
                    let again = self.model.on_unwritten(&call, token); // prompts come back
                    match e.kind() {
                        ErrorKind::NotConnected => self.model.not_connected(&call, again),
                        // As if it had been on its way: `Incoming::Closed` is among what waits.
                        ErrorKind::BrokenPipe if again => {}
                        ErrorKind::BrokenPipe => self.model.lost_click(&call, false),
                        _ => self.model.set_error(format!("send failed: {e}")),
                    }
                }
            }
        }
    }

    pub fn on_incoming(&mut self, msg: Incoming) {
        self.on_incoming_at(msg, unix_ms());
    }

    /// `msg` came at `now_ms`.
    pub(crate) fn on_incoming_at(&mut self, msg: Incoming, now_ms: i64) {
        // Whatever is not known to be of one chat may have changed any of them.
        let mut touched = None;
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
                        // Keyed by the head of the line (WinId = head NodeId).
                        let head = self
                            .win_of_node
                            .get(&node_id)
                            .map_or(node_id, |&w| self.line_in(w) as NodeId);
                        self.ui.context_tokens.insert(head, n);
                    }
                    let fetch = match &ev {
                        // The breakdown behind a stored snapshot: one small call.
                        Event::ContextUsage { node_id, .. } => Some(*node_id),
                        _ => None,
                    };
                    // A reply used some of its account's limits.
                    let used = match &ev {
                        Event::Result { node_id, .. }
                        | Event::Error {
                            node_id: Some(node_id),
                            ..
                        } => {
                            (self.model.index_of(*node_id)).map(|i| self.model.nodes[i].account_id)
                        }
                        _ => None,
                    };
                    touched = self.model.touches(&ev);
                    self.model.hear(&ev, now_ms);
                    if let Event::FolderAnswered(a) = ev {
                        let waited = self.model.folder_answered(a);
                        self.send_all(waited);
                    } else {
                        self.model.apply(ev);
                        let calls = std::mem::take(&mut self.model.view_calls);
                        self.ask(calls);
                    }
                    if let Some(node_id) = fetch {
                        self.ask(vec![Call::ContextUsage { node_id }]);
                    }
                    if used.is_some() {
                        self.ask(vec![Call::UsageRefresh { account_id: used }]);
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
                    let read = result.is_ok();
                    let next = self.model.on_answer(r.id, &call, result);
                    self.model.hear_running(now_ms);
                    if read && next.is_empty() {
                        touched = answer_touches(&call);
                    }
                    self.ask(next);
                }
            },
            Incoming::Nodes(id, nodes) => {
                let Some(call) = self.conn.as_mut().and_then(|c| c.take(id)) else {
                    return;
                };
                let next = self.model.on_nodes(id, &call, nodes);
                self.model.hear_running(now_ms);
                self.ask(next);
            }
            Incoming::Stuck(on) => self.model.on_stuck(on),
            Incoming::Closed(why) => {
                if let Some(mut conn) = self.conn.take() {
                    for open in conn.drain() {
                        match open.written {
                            true => self.model.on_lost(open.id, &open.call),
                            false => self.model.on_never_written(open.id, &open.call),
                        }
                    }
                }
                self.looks = Default::default(); // asked again on the next connection
                self.model.on_closed(&why);
            }
        }
        self.sync_guard();
        match touched {
            Some(nodes) => self.touch(nodes),
            None => self.dirty = true,
        }
    }
}

/// [`Model::touches`] of the answer to `call`.
pub(crate) fn answer_touches(call: &Call) -> Option<Vec<NodeId>> {
    match call {
        Call::ChatGetMode { node_id } | Call::ContextUsage { node_id } => Some(vec![*node_id]),
        Call::UsageRefresh { .. } => Some(vec![]),
        _ => None,
    }
}

impl Live {
    /// `on` takes the colour from the selected window.
    pub(crate) fn light(&mut self, on: LitOn) {
        let over = (self.model.selected).and_then(|n| self.win_of_node.get(&n).copied());
        self.ui.lit = Some(Lit { on, over });
        self.dirty = true;
    }

    /// The finished turns shown in each window, each under the last item of its reply (after
    /// its tool lines). The time is the daemon's (`finished_at - created_at`), so it exists for
    /// every turn whose end the daemon recorded, not only the ones this UI watched. Uses the
    /// item map of the last derive. One pass over the items for all windows.
    pub fn turn_times(&self) -> HashMap<WinId, Vec<TurnTime>> {
        let mut last: IdMap<(WinId, NodeId), usize> = IdMap::default();
        for (&(w, item), &node) in &self.node_of_item {
            let e = last.entry((w, node)).or_insert(item);
            *e = (*e).max(item);
        }
        let mut out: HashMap<WinId, Vec<TurnTime>> = HashMap::new();
        for ((w, node), item) in last {
            // A stopped reply shows its time in its own "stopped" line.
            let n = (self.model.message(node)).filter(|n| !crate::derive::was_cancelled(n));
            let Some(n) = n else {
                continue;
            };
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
        l.node_of_item
            .extend([((1, 0), 1), ((1, 1), 2), ((1, 2), 2), ((7, 0), 2)]);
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

    /// No View opens by itself: a failed command keeps its red cross, a click opens its output.
    #[test]
    fn a_command_that_fails_opens_nothing_until_it_is_clicked() {
        let mut l = live_with_streaming_reply(1_000);
        for ev in [
            Event::ToolUse {
                node_id: 2,
                id: "bad".into(),
                name: "Bash".into(),
                kind: crate::fixtures::kind_of("Bash"),
                input: json!({"command": "false"}),
                started_at: None,
                text_offset: None,
            },
            Event::ToolResult {
                node_id: 2,
                tool_use_id: "bad".into(),
                content: "Exit code 1".into(),
                is_error: true,
                stopped: None,
                finished_at: None,
                files: vec![],
            },
        ] {
            l.on_incoming(Incoming::Msg(Box::new(ServerMsg::Event(Box::new(ev)))));
        }
        assert_eq!(l.outbox, []);
        let tools = &l.model.nodes[1].content.tools;
        let bad = tools.iter().position(|t| t.id == "bad").unwrap();
        assert!(tools[bad].is_error);
        let calls = crate::viewer::open_tool(&l.model, 2, bad);
        assert!(matches!(calls[..], [Call::ViewCreate { .. }]), "{calls:?}");
    }

    #[test]
    fn a_stopped_turn_shows_its_time_in_its_own_row_not_under_the_reply() {
        use clerse_protocol::EndReason;
        let mut l = live_with_streaming_reply(1_000);
        l.node_of_item = [((1, 1), 2)].into_iter().collect();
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
}
