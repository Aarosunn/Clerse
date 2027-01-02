use crate::state::IdMap;
use std::collections::{BTreeSet, HashMap};
use std::io::ErrorKind;
use std::time::Instant;

use clerse_protocol::{
    Call, Event, Node, NodeId, NodeStatus, Outcome, Role, SectionLayout, ServerMsg, ViewId,
    ViewState,
};
use clerse_theme::components::EditMode;
use gpui::Keystroke;
use serde_json::Value;

use crate::app::client::{Conn, Incoming, updates};
use crate::app::stats::FrameStats;
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::section::{self, Drawn};
use crate::derive::{Lit, LitOn, Scope, UiState};
use crate::hub::live::AgentSetting;
use crate::hub::model::Section;
use crate::state::elsewhere::Elsewhere;
pub use crate::state::unix_ms;
use crate::state::{ModalGuard, Mode, Model, View};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnTime {
    pub item: usize,
    pub node: NodeId,
    pub ms: i64,
    pub ended_ms: i64,
}

pub struct Live {
    pub model: Model,
    pub ui: UiState,
    pub looks: crate::state::looks::Looks,
    pub conn: Option<Conn>,
    pub guard: ModalGuard,
    pub started: Instant,
    pub dirty: bool,
    touched: Option<BTreeSet<NodeId>>,
    pub node_of_item: IdMap<(crate::canvas::scene::WinId, usize), NodeId>,
    pub win_of_node: IdMap<NodeId, crate::canvas::scene::WinId>,
    pub request_of_item: std::collections::HashMap<(crate::canvas::scene::WinId, usize), String>,
    pub helper_cards: std::collections::HashSet<(crate::canvas::scene::WinId, usize)>,
    cards_since: HashMap<WinId, (Vec<(String, usize)>, u64)>,
    pub title_key: std::collections::HashMap<crate::canvas::scene::WinId, crate::derive::TitleKey>,
    pub daemon_window:
        std::collections::HashMap<crate::canvas::scene::WinId, crate::derive::DaemonWindow>,
    pub section_of_copy_card: HashMap<clerse_protocol::ViewId, NodeId>,
    pub docks: Vec<crate::derive::Dock>,
    pub counters_of: std::collections::HashMap<(crate::canvas::scene::WinId, usize), Vec<NodeId>>,
    pub folded: IdMap<NodeId, crate::canvas::scene::WinId>,
    pub sides: crate::derive::Sides,
    pub was_selected: Option<NodeId>,
    pub derives: u64,
    pub derive_ms: Option<f64>,
    pub stats: Option<FrameStats>,
    pub follow: crate::canvas::camera::Follow,
    pub sections: Vec<crate::canvas::section::Drawn>,
    pub closed_chats: std::collections::BTreeSet<NodeId>,
    pub canvas_shown: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub outbox: Vec<Call>,
}

impl Live {
    pub fn line_in(&self, win: crate::canvas::scene::WinId) -> crate::canvas::scene::WinId {
        self.daemon_window.get(&win).map_or(win, |w| w.line)
    }

    pub fn section_of(&self, win: NodeId) -> NodeId {
        let tiled =
            (self.sections.iter()).find(|d| d.layout.root == win || d.open.branches.contains(&win));
        tiled.map_or_else(
            || crate::state::root_of(&self.model, win),
            |d| d.layout.root,
        )
    }

    pub fn in_section(&self, chat: NodeId) -> impl Fn(NodeId) -> bool + '_ {
        let mut of: HashMap<NodeId, NodeId> = HashMap::new();
        for d in &self.sections {
            for win in [d.layout.root].iter().chain(&d.open.branches) {
                of.entry(*win).or_insert(d.layout.root);
            }
        }
        move |win| {
            let tiled = of.get(&win).copied();
            tiled.unwrap_or_else(|| crate::state::root_of(&self.model, win)) == chat
        }
    }

    pub fn selected_section(&self) -> Option<NodeId> {
        let node = self.model.live_selected()?;
        let win = self.win_of_node.get(&node).map_or(node, |&w| w as NodeId);
        Some(self.section_of(win))
    }

    pub fn win_of_line(&self, line: crate::canvas::scene::WinId) -> crate::canvas::scene::WinId {
        (self.win_of_node.get(&(line as NodeId))).map_or(line, |&w| w)
    }

    pub fn new(cwd: &str) -> Self {
        Live {
            model: Model::new(cwd),
            ui: UiState {
                minimap: true,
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
            helper_cards: Default::default(),
            cards_since: Default::default(),
            title_key: Default::default(),
            daemon_window: Default::default(),
            section_of_copy_card: Default::default(),
            docks: vec![],
            counters_of: Default::default(),
            folded: Default::default(),
            sides: Default::default(),
            was_selected: None,
            derives: 0,
            derive_ms: None,
            follow: Default::default(),
            sections: vec![],
            closed_chats: Default::default(),
            canvas_shown: false,
            stats: FrameStats::from_env(),
            #[cfg(any(test, feature = "test-support"))]
            outbox: vec![],
        }
    }

    pub fn look(&mut self, front: bool) {
        if !self.model.connected {
            self.looks = Default::default();
            return;
        }
        let line = self.ui.context_open;
        let context = line.and_then(|line| self.last_reply(line, |s| s != NodeStatus::Streaming));
        let usage = self.model.shows(Section::Usage);
        let now = self.now_ms();
        let mut calls = self.looks.due(usage, context, front, now);
        calls.extend(self.looks.links(self.model.links_shown(), now));
        calls.extend(self.looks.agents(self.model.shows(Section::Agents), now));
        let asks = (calls.iter()).any(|c| matches!(c, Call::ContextRefresh { .. }));
        let whole = line.filter(|_| asks);
        let whole = whole.and_then(|line| self.last_reply(line, |s| s == NodeStatus::Done));
        if let Some(node_id) = whole.filter(|n| Some(*n) != context)
            && !self.model.context.contains_key(&node_id)
        {
            calls.push(Call::ContextUsage { node_id });
        }
        if front && self.model.view == View::Canvas {
            calls.extend(self.model.elsewhere.ask_again(now));
        }
        self.ask(calls);
    }

    pub fn ask_elsewhere(&mut self, ask: impl FnOnce(&mut Elsewhere, u64) -> Option<Call>) {
        let now = self.now_ms();
        if let Some(call) = ask(&mut self.model.elsewhere, now) {
            self.ask(vec![call]);
        }
    }

    pub fn last_reply(
        &self,
        line: crate::canvas::scene::WinId,
        is: impl Fn(NodeStatus) -> bool,
    ) -> Option<NodeId> {
        use clerse_protocol::Role;
        let win = self.win_of_line(line);
        (self.model.nodes.iter())
            .filter(|n| n.role == Role::Assistant && is(n.status))
            .filter(|n| self.shows(win, n.id))
            .map(|n| n.id)
            .max()
    }

    pub fn shows(&self, win: WinId, node: NodeId) -> bool {
        self.win_of_node.get(&node) == Some(&win) && !self.model.hidden.contains(&node)
    }

    pub fn picked_or_newest(&self, win: WinId) -> Option<NodeId> {
        let shown = |id: &NodeId| self.shows(win, *id);
        let newest = || self.model.nodes.iter().map(|n| n.id).filter(shown).max();
        (self.model.selected.filter(shown))
            .or_else(|| self.last_reply(win, |_| true))
            .or_else(newest)
    }

    pub fn now_ms(&self) -> u64 {
        clerse_theme::motion::since(self.started).as_millis() as u64
    }

    pub fn sync_guard(&mut self) {
        self.see_replaced();
        let now = self.now_ms();
        let front = self.model.front_request();
        let front = front.map(|id| (id, self.model.given(id)));
        if !self.guard.is_for(front) {
            self.guard.look(now, clerse_theme::motion::now());
            self.guard.sync(front, now);
        }
    }

    pub fn guard_blocks(&self) -> bool {
        self.guard.blocks(self.now_ms())
    }

    pub fn watch_guard(&mut self) -> bool {
        self.guard.look(self.now_ms(), clerse_theme::motion::now());
        self.guard_blocks()
    }

    pub fn key_pressed(&mut self, keystroke: &Keystroke, at_the_card: bool) {
        if self.watch_guard() {
            self.restart_guard();
            let may_pass = |key: &str| matches!(key, "i" | "enter");
            if at_the_card && let Some(key) = key_name(keystroke).filter(|k| !may_pass(k)) {
                self.guard.swallowed(&key);
            }
        }
    }

    pub fn swallow(&mut self, key: &str) {
        self.restart_guard();
        self.guard.swallowed(key);
    }

    fn see_replaced(&mut self) {
        if std::mem::take(&mut self.model.card_replaced) {
            self.restart_guard();
            self.cards_since.clear();
        }
    }

    pub fn note_cards(&mut self) {
        self.see_replaced();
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

    pub fn cards_just_came(&self, win: WinId) -> bool {
        let Some((cards, since)) = self.cards_since.get(&win) else {
            return true;
        };
        cards.iter().any(|(id, n)| self.model.given(id) != *n)
            || self.now_ms().saturating_sub(*since) < crate::state::MODAL_GRACE_MS
    }

    pub fn restart_guard(&mut self) {
        let now = self.now_ms();
        self.guard.restart(now, clerse_theme::motion::now());
    }

    pub fn without_way(&self, card: WinId, chat: NodeId, r: Rect) -> Rect {
        let of = (self.sections.iter().find(|s| s.views.contains(&card)))
            .or_else(|| self.sections.iter().find(|s| s.layout.root == chat));
        let (dx, dy) = of.and_then(|s| s.way).unwrap_or_default();
        r.moved((-dx as f32, -dy as f32))
    }

    pub fn touch(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.touched.get_or_insert_default().extend(nodes);
    }

    pub fn take_change(&mut self) -> Option<Scope> {
        let touched = self.touched.take();
        match std::mem::take(&mut self.dirty) {
            true => Some(Scope::All),
            false => touched.map(Scope::Chats),
        }
    }

    pub fn connected(&mut self, conn: Conn) {
        let calls = self.model.connects(conn.told.clone());
        self.conn = Some(conn);
        self.send_all(calls);
    }

    pub fn send_all(&mut self, calls: Vec<Call>) {
        if calls.is_empty() {
            return;
        }
        self.ask(calls);
        self.dirty = true;
    }

    pub fn ask(&mut self, calls: Vec<Call>) -> Vec<u64> {
        let mut written = vec![];
        let calls = self.model.hold_for_docked_files(calls);
        let (mut of_files, calls): (Vec<_>, Vec<_>) =
            (calls.into_iter()).partition(|c| self.model.is_of_far_files(c));
        of_files.extend(self.model.updates.holds_back(calls));
        let calls = of_files;
        let outbox = cfg!(any(test, feature = "test-support"))
            && self.conn.is_none()
            && self.model.connected;
        let tokens = if outbox {
            vec![None; calls.len()]
        } else {
            self.model.batch_tokens(&calls)
        };
        for (call, token) in calls.into_iter().zip(tokens) {
            #[cfg(any(test, feature = "test-support"))]
            if outbox {
                self.outbox.push(call);
                continue;
            }
            let res = match self.conn.as_mut() {
                Some(conn) => {
                    let line = self.model.with_seen(&call);
                    conn.send_as(call.clone(), line)
                }
                None => Err(ErrorKind::NotConnected.into()),
            };
            match res {
                Ok(req) => {
                    written.push(req);
                    self.model.on_sent(req, token);
                    self.model.updates.sent(req, &call);
                    #[cfg(any(test, feature = "test-support"))]
                    self.outbox.push(call);
                }
                Err(e) => {
                    self.dirty = true;
                    let again = self.model.on_unwritten(&call, token);
                    match e.kind() {
                        ErrorKind::NotConnected => self.model.not_connected(&call, again),
                        ErrorKind::BrokenPipe if again => {}
                        ErrorKind::BrokenPipe => self.model.lost_click(&call, false),
                        _ => self.model.set_error(format!("send failed: {e}")),
                    }
                }
            }
        }
        written
    }

    pub fn on_incoming(&mut self, msg: Incoming) {
        let now_ms = self.model.unix_ms();
        self.on_incoming_at(msg, now_ms);
    }

    pub fn on_incoming_at(&mut self, msg: Incoming, now_ms: i64) {
        let mut touched = None;
        let told = match &msg {
            Incoming::Msg(m) => match &**m {
                ServerMsg::Event(event) => Some(event.n),
                ServerMsg::Response(_) => None,
            },
            _ => None,
        };
        match msg {
            Incoming::Msg(m) => match *m {
                ServerMsg::Event(msg) if !self.model.takes(&msg) => touched = Some(vec![]),
                ServerMsg::Event(msg) => {
                    touched = self.model.touches(&msg);
                    self.model.hear(&msg, now_ms);
                    let ev = msg.event;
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
                        let head = self
                            .win_of_node
                            .get(&node_id)
                            .map_or(node_id, |&w| self.line_in(w) as NodeId);
                        self.ui.context_tokens.insert(head, n);
                    }
                    let fetch = match &ev {
                        Event::ContextUsage { node_id, .. } => Some(*node_id),
                        _ => None,
                    };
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
                    let is_of_far_files = self.model.is_of_far_files(&call);
                    let read = result.is_ok();
                    let reads = (result.as_ref()).is_ok_and(|v| updates::reads(&call, v));
                    let next = self.model.on_answer(r.id, &call, result);
                    self.model.list_answered(r.id, &call, reads);
                    self.model.hear_running(now_ms);
                    if read && next.is_empty() {
                        touched = answer_touches(&call);
                    }
                    if is_of_far_files && !matches!(call, Call::ViewList { .. }) {
                        touched = Some(vec![]);
                    }
                    self.ask(next);
                }
            },
            Incoming::Nodes(id, nodes) => {
                let Some(call) = self.conn.as_mut().and_then(|c| c.take(id)) else {
                    return;
                };
                let next = self.model.on_nodes(id, &call, nodes);
                self.model.list_answered(id, &call, true);
                self.model.hear_running(now_ms);
                self.ask(next);
            }
            Incoming::Unread => self.model.updates.not_read(),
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
                self.looks = Default::default();
                self.model.on_closed(&why);
            }
        }
        if let Some(n) = told {
            self.model.updates.taken(n);
        }
        if let Some(next) = self.model.all_in() {
            self.ask(next);
            touched = None;
        }
        while let Some(call) = self.model.updates.next_large() {
            self.ask(vec![call]);
        }
        self.sync_guard();
        self.model.drop_outdated_refusals();
        match touched {
            Some(nodes) => self.touch(nodes),
            None => self.dirty = true,
        }
    }
}

pub fn answer_touches(call: &Call) -> Option<Vec<NodeId>> {
    match call {
        Call::ChatGetMode { node_id }
        | Call::ChatGetRemoteControl { node_id }
        | Call::ContextUsage { node_id } => Some(vec![*node_id]),
        Call::UsageRefresh { .. } | Call::SessionElsewhere { .. } => Some(vec![]),
        Call::SettingsGet { key, .. } if AgentSetting::is_key(key) => Some(vec![]),
        _ => None,
    }
}

impl Live {
    pub fn light(&mut self, on: LitOn) {
        let over = (self.model.selected).and_then(|n| self.win_of_node.get(&n).copied());
        self.ui.lit = Some(Lit { on, over });
        self.dirty = true;
    }

    pub fn turn_times(&self) -> HashMap<WinId, Vec<TurnTime>> {
        let mut last: IdMap<(WinId, NodeId), (usize, bool)> = IdMap::default();
        let rows = self.node_of_item.iter();
        for (at, &node) in rows.filter(|(at, _)| !self.helper_cards.contains(at)) {
            let (item, only_cards) = last.entry((at.0, node)).or_insert((at.1, true));
            *item = (*item).max(at.1);
            *only_cards &= self.request_of_item.contains_key(at);
        }
        let mut out: HashMap<WinId, Vec<TurnTime>> = HashMap::new();
        for ((w, node), (item, only_cards)) in last {
            if only_cards {
                continue;
            }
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
                ms,
                ended_ms: self.model.by_our_clock(ended_ms),
            });
        }
        for v in out.values_mut() {
            v.sort_by_key(|t| t.item);
        }
        out
    }
}

pub struct CardToShow {
    pub view: ViewId,
    pub is_here: bool,
    pub is_open: bool,
    pub is_loose: bool,
}

impl Live {
    pub fn editable(&self, node: NodeId, mode: EditMode) -> Option<String> {
        match mode {
            EditMode::Ask => self.model.message(node).map(|n| n.content.text.clone()),
            EditMode::ReplyEdit => self.reply_text(node),
        }
    }

    pub fn reply_text(&self, node: NodeId) -> Option<String> {
        let n = (self.model.message(node))
            .filter(|n| n.role == Role::Assistant)
            .filter(|n| n.status != NodeStatus::Streaming)?;
        Some(reply_text(n, &self.ui.reply_show_orig))
    }

    pub fn unfold_asked(&mut self) {
        if self.ui.folded_chats.is_empty() {
            return;
        }
        let m = &self.model;
        let chat = match (
            (m.side_list().map(|key| key.owner)).or_else(|| m.remote_popup()),
            m.left_popup.is_some() || m.mode == Mode::Insert,
        ) {
            (Some(owner), _) => Some(owner),
            (None, true) => (m.selected)
                .and_then(|n| self.win_of_node.get(&n))
                .map(|w| *w as NodeId),
            (None, false) => None,
        };
        if let Some(chat) = chat {
            self.ui.folded_chats.remove(&chat);
        }
    }

    pub fn hand_over_new_chat_box(&mut self) {
        let (Some(project), Some(saved)) = (self.model.project, self.model.saved_layout()) else {
            return;
        };
        if !self.ui.new_chat_boxes.contains_key(&project) {
            return;
        }
        let Some(root) = (self.model.nodes.iter())
            .find(|n| n.is_chat() && !n.content.off_canvas)
            .map(|n| n.id)
        else {
            return;
        };
        let placed = saved.sections.iter().any(|s| s.root == root);
        if let Some(mine) = self.ui.new_chat_boxes.remove(&project)
            && !placed
        {
            let mine = SectionLayout { root, ..mine };
            let calls = self.model.arrange(&[], &[mine], None);
            self.send_all(calls);
        }
    }

    pub fn place_new_chat(&mut self, new: &Drawn, all: &[Drawn]) -> Option<Rect> {
        let saved = &self.model.layout.as_ref()?.sections;
        if new.way.is_some() || saved.iter().any(|s| s.root == new.layout.root) {
            return None;
        }
        let others: Vec<_> = (saved.iter().cloned())
            .chain(all.iter().map(|s| s.layout.clone()))
            .collect();
        let at = section::below(&new.layout, &others)?;
        let frame = section::frame(&at);
        let calls = self.model.arrange(&[], &[at], None);
        self.send_all(calls);
        self.dirty = true;
        Some(frame)
    }

    pub fn card_to_show(&self, from: WinId, path: &str) -> Option<CardToShow> {
        let here = self.section_of(from as NodeId);
        let cards = self.model.cards_of_copies().filter(|(of, _)| *of == path);
        let on_canvas = cards.filter_map(|(_, v)| {
            Some(CardToShow {
                view: v.id,
                is_here: *self.section_of_copy_card.get(&v.id)? == here,
                is_open: v.state == ViewState::Open,
                is_loose: v.place.is_some(),
            })
        });
        on_canvas.max_by_key(|card| (card.is_here, card.is_open))
    }

    pub fn ask_for_copies(&mut self) {
        if !self.model.open_copy_cards().is_empty() {
            self.model.look_at_copies_again();
            let mut calls = self.model.copies_to_read();
            calls.extend(self.model.copies_request());
            self.send_all(calls);
            self.dirty = true;
        }
    }
}

pub fn reply_text(n: &Node, show_orig: &BTreeSet<NodeId>) -> String {
    match n.content.display_text.as_deref() {
        Some(e) if !e.is_empty() && !show_orig.contains(&n.id) => e.to_string(),
        _ => n.content.text.clone(),
    }
}

/// What the last API call read and wrote. `usage` sums every call of the turn; the last of its
/// `iterations` is the last call (`dev/fixtures/claude/allow.ndjson`).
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

pub fn key_name(ks: &Keystroke) -> Option<String> {
    let m = &ks.modifiers;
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

    #[test]
    fn nothing_to_send_asks_for_no_new_derive() {
        let mut l = Live::new("/w");
        l.dirty = false;
        l.send_all(vec![]);
        assert!(!l.dirty);
        l.send_all(vec![Call::ProjectList {}]);
        assert!(l.dirty);
    }

    #[test]
    fn a_call_that_could_not_be_written_is_not_listed_as_sent() {
        let ((conn, _said), _daemon) = crate::app::client::pair();
        let mut l = Live::new("/w");
        l.conn = Some(conn);
        let written = Call::ProjectList {};
        assert_eq!(l.ask(vec![written.clone()]).len(), 1);
        l.conn.as_ref().unwrap().finish(std::time::Duration::ZERO);
        assert!(l.ask(vec![Call::AccountList {}]).is_empty());
        assert_eq!(l.outbox, [written]);
    }

    fn result(node_id: NodeId) -> Event {
        Event::Result {
            node_id,
            text: "done".into(),
            cost_usd: None,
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
        l.node_of_item
            .extend([((1, 0), 1), ((1, 1), 2), ((1, 2), 2), ((7, 0), 2)]);
        assert!(turn_times(&l, 1).is_empty());
        l.model.apply(result(2));
        assert!(turn_times(&l, 1).is_empty());
        l.model.nodes[1].content.finished_at = Some(5_200);
        assert_eq!(
            turn_times(&l, 1),
            [TurnTime {
                item: 2,
                node: 2,
                ms: 4_200,
                ended_ms: 5_200
            }]
        );
        assert!(turn_times(&l, 3).is_empty());
    }

    #[test]
    fn a_reply_that_shows_only_the_card_of_its_request_has_no_time() {
        let mut l = live_with_streaming_reply(1_000);
        l.model.apply(result(2));
        l.model.nodes[1].content.finished_at = Some(5_200);
        l.node_of_item = [((1, 1), 2)].into_iter().collect();
        l.request_of_item = [((1, 1), "r".to_string())].into_iter().collect();
        assert!(turn_times(&l, 1).is_empty());
        l.node_of_item.insert((1, 0), 2);
        assert_eq!(turn_times(&l, 1)[0].item, 1, "under the card, as ever");
    }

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
                has_more: false,
                is_error: true,
                stopped: None,
                finished_at: None,
                files: vec![],
            },
        ] {
            l.on_incoming(Incoming::msg(ServerMsg::event(ev)));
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
        let u = serde_json::json!({"input_tokens": 4, "cache_read_input_tokens": 52299,
            "cache_creation_input_tokens": 28759, "output_tokens": 198,
            "iterations": [{"input_tokens": 2, "output_tokens": 115,
                "cache_read_input_tokens": 38912, "cache_creation_input_tokens": 3234}]});
        assert_eq!(context_tokens(&u), Some(42_263));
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
