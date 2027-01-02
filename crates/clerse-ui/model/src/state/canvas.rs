use super::away::AwayChat;
use super::*;
use crate::canvas::layout::{MIDDLE, PLACES};
use clerse_protocol::{CanvasChat, CanvasChats, ScheduleId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum SentBy {
    Turn(NodeId),
    Schedule(ScheduleId),
}

#[derive(Default)]
pub(crate) struct Canvas {
    chats: Option<CanvasChats>,
    stale: bool,
    told: Option<NodeId>,
    opened_from: HashMap<NodeId, Option<NodeId>>,
    no_room: String,
    left: String,
    cut_loose: Vec<NodeId>,
    looked_over: bool,
    sent_in: HashMap<SentBy, NodeId>,
    sent_to_middle: bool,
}

impl Canvas {
    pub(super) fn grows_old(&mut self) {
        (self.stale, self.told, self.looked_over) = (true, None, false);
        self.cut_loose.clear();
        self.sent_in.clear();
    }

    pub(super) fn renumber(&mut self, from: NodeId, to: NodeId) {
        let chats = self.chats.iter_mut().flat_map(|c| &mut c.chats);
        for c in chats.filter(|c| c.chat_id == from) {
            c.chat_id = to;
        }
        self.sent_in.retain(|_, chat| *chat != from);
    }

    pub(super) fn chats(&self) -> Option<&CanvasChats> {
        self.chats.as_ref()
    }

    fn now(&self) -> Option<&CanvasChats> {
        self.chats.as_ref().filter(|_| !self.stale)
    }
}

impl Model {
    pub fn canvas_requests(&mut self) -> Vec<Call> {
        self.look_over_opened_canvas();
        let Some(project_id) = self.project.filter(|_| self.listens()) else {
            return vec![];
        };
        let mut calls = vec![];
        let chat = self.live_selected().and_then(|at| self.chat_of(at));
        if let Some(node_id) = chat.filter(|_| chat != self.canvas.told) {
            self.canvas.told = chat;
            calls.push(Call::CanvasShow {
                project_id,
                node_id,
            });
        }
        calls
    }

    pub(crate) fn chat_of(&self, at: NodeId) -> Option<NodeId> {
        let node = |id| self.index_of(id).map(|i| &self.nodes[i]);
        let root = self.root_of(at)?;
        let is_chat = |id: &NodeId| node(*id).is_some_and(Node::is_chat);
        (Some(root).filter(is_chat))
            .or_else(|| Some(clerse_protocol::section_chat(node, root)).filter(is_chat))
    }

    pub(super) fn canvas_is(&mut self, canvas: CanvasChats) {
        if Some(canvas.project_id) != self.project {
            return;
        }
        let mut gone = std::mem::take(&mut self.canvas.cut_loose);
        if let Some(before) = self.canvas.now() {
            let comes = !missing(&canvas, before).is_empty();
            if comes {
                gone.extend(missing(before, &canvas));
            }
            let has_room = opened_closed_or_unpinned(before, &canvas);
            if has_room && self.says_no_room() || comes && self.says_who_left() {
                self.status.clear();
            }
            if comes {
                self.forget_who_left();
            }
            if !gone.is_empty() {
                self.say_who_left(&gone);
            }
        }
        let middle = canvas.chats.iter().find(|c| c.place == Some(MIDDLE));
        if let Some(middle) = middle.map(|c| c.chat_id) {
            let sent_in = &mut self.canvas.sent_in;
            self.canvas.sent_to_middle |= sent_in.values().any(|chat| *chat == middle);
            sent_in.retain(|_, chat| *chat != middle);
        }
        (self.canvas.chats, self.canvas.stale) = (Some(canvas), false);
    }

    pub(super) fn canvas_sent_in(&mut self, node: NodeId, by: SentBy) {
        let stands_outside = |chat: &NodeId| self.place_of(*chat).is_some_and(|p| p != MIDDLE);
        if let Some(chat) = self.chat_of(node).filter(stands_outside) {
            self.canvas.sent_in.insert(by, chat);
        }
    }

    pub(super) fn canvas_not_sent_in(&mut self, by: SentBy) {
        self.canvas.sent_in.remove(&by);
    }

    pub fn take_sent_to_middle(&mut self) -> bool {
        std::mem::take(&mut self.canvas.sent_to_middle)
    }

    pub(super) fn note_cut_loose(&mut self, now: &Node) {
        let had_a_window =
            |was: &Node| was.is_branch() && !was.content.docked && !self.is_off_canvas(was.id);
        let was = self.index_of(now.id).map(|i| &self.nodes[i]);
        if now.is_chat() && was.is_some_and(had_a_window) {
            self.canvas.cut_loose.push(now.id);
        }
    }

    fn say_who_left(&mut self, gone: &[NodeId]) {
        let mut left = self.closed_here();
        left.retain(|c| gone.contains(&c.chat));
        if left.is_empty() {
            return;
        }
        match self.status_is_error() {
            true => self.canvas.left = who_left(&left),
            false => self.say_closed(who_left(&left)),
        }
    }

    fn look_over_opened_canvas(&mut self) {
        let Some(project) = self.project.filter(|_| self.view == View::Canvas) else {
            return;
        };
        let Some(canvas) = self
            .canvas
            .now()
            .filter(|_| self.has_read_nodes_of(project))
        else {
            return;
        };
        if self.canvas.looked_over {
            return;
        }
        let is_full = canvas.chats.len() >= PLACES;
        self.canvas.looked_over = true;
        let is_due = self.prefs.as_ref().is_some_and(|(_, p)| !p.closed_said);
        if is_full && is_due && !self.status_is_error() && !self.says_no_room() {
            let closed = self.closed_here().len();
            if closed > 0 {
                self.say_closed(still_closed(closed));
            }
        }
    }

    fn say_closed(&mut self, line: String) {
        self.canvas.left = line;
        self.status.clone_from(&self.canvas.left);
        self.closed_is_said();
    }

    pub fn says_who_left(&self) -> bool {
        !self.status.is_empty() && self.status == self.canvas.left
    }

    pub(super) fn forget_who_left(&mut self) {
        self.canvas.left.clear();
    }

    pub fn status_lines(&self) -> String {
        match &self.canvas.left {
            left if self.says_wiped() && !left.is_empty() => format!("{}\n{left}", self.status),
            _ => self.status.clone(),
        }
    }

    pub(super) fn canvas_stands(&mut self) {
        if let Some(canvas) = self.canvas.chats.clone() {
            self.canvas_read(canvas);
        }
    }

    pub(super) fn canvas_read(&mut self, canvas: CanvasChats) {
        if self.canvas.now().is_none() {
            self.canvas_is(canvas);
        }
    }

    pub(crate) fn pinned(&self, chat: NodeId) -> Option<bool> {
        self.index_of(chat).filter(|i| self.nodes[*i].is_chat())?;
        let canvas = self.canvas.now()?;
        Some(canvas.chats.iter().any(|c| c.chat_id == chat && c.pinned))
    }

    fn placed_chats(&self) -> Option<&[CanvasChat]> {
        let canvas = self.canvas.chats.as_ref();
        Some(&canvas.filter(|c| Some(c.project_id) == self.project)?.chats)
    }

    pub fn numbered_chats(&self) -> Vec<(u8, NodeId)> {
        let stands = |id| self.index_of(id).is_some() && !self.is_off_canvas(id);
        let mut chats: Vec<(u8, NodeId)> = (self.placed_chats().unwrap_or_default().iter())
            .filter_map(|c| Some((c.number?, c.chat_id)))
            .filter(|(_, id)| stands(*id))
            .collect();
        chats.sort_unstable();
        chats
    }

    pub fn has_places(&self) -> bool {
        (self.placed_chats()).is_some_and(|c| c.is_empty() || c.iter().any(|c| c.place.is_some()))
    }

    pub fn place_of(&self, section: NodeId) -> Option<u8> {
        let chat = self.chat_of(section)?;
        self.placed_chats()?
            .iter()
            .find(|c| c.chat_id == chat)?
            .place
    }

    pub fn toggle_pin(&mut self, chat: NodeId) -> Vec<Call> {
        let Some(was) = self.pinned(chat) else {
            return vec![];
        };
        let pin = |pinned| Call::CanvasPin {
            node_id: chat,
            pinned,
        };
        let label = if was { "unpin chat" } else { "pin chat" };
        self.act(label, vec![pin(was)], vec![pin(!was)])
    }

    pub fn says_no_room(&self) -> bool {
        !self.status.is_empty() && self.status == self.canvas.no_room
    }

    pub(super) fn opens(&mut self, chat: NodeId, from: Option<NodeId>) {
        self.canvas.opened_from.insert(chat, from);
    }

    pub(super) fn canvas_full(&mut self, call: &Call, why: &str) {
        if let Call::ChatCanvas { node_id, .. } = call
            && let from = self.canvas.opened_from.remove(node_id).flatten()
            && (self.selected)
                .is_some_and(|at| self.chat_of(at) == Some(*node_id) && self.is_off_canvas(at))
        {
            let stands = |id: &NodeId| self.index_of(*id).is_some() && !self.is_off_canvas(*id);
            match from.filter(stands) {
                Some(from) => self.select(Some(from)),
                None => {
                    let left = self.project.and_then(|p| self.left_selection.get(&p));
                    self.select_shown(left.copied());
                }
            }
        }
        self.canvas.no_room = sentence(why);
        self.status.clone_from(&self.canvas.no_room);
        if self.view == View::Menu {
            self.menu.say(self.status.clone());
        }
    }
}

fn missing(of: &CanvasChats, from: &CanvasChats) -> Vec<NodeId> {
    let there = |id: &NodeId| from.chats.iter().any(|c| c.chat_id == *id);
    let ids = of.chats.iter().map(|c| c.chat_id);
    ids.filter(|id| !there(id)).collect()
}

const NAME_IN_LINE: usize = 28;

const WHERE_CLOSED: &str = "under Closed, behind the chat's name.";

fn still_closed(many: usize) -> String {
    match many {
        1 => format!("1 more chat is {WHERE_CLOSED}"),
        _ => format!("{many} more chats are {WHERE_CLOSED}"),
    }
}

fn who_left(left: &[AwayChat]) -> String {
    match left {
        [one] => {
            let name = short(&one.title, NAME_IN_LINE);
            format!("\"{name}\" left the canvas. It is {WHERE_CLOSED}")
        }
        many => format!(
            "{} chats left the canvas. They are {WHERE_CLOSED}",
            many.len()
        ),
    }
}

fn opened_closed_or_unpinned(before: &CanvasChats, now: &CanvasChats) -> bool {
    let stays = |was: &CanvasChat| {
        (now.chats.iter()).any(|c| c.chat_id == was.chat_id && (c.pinned || !was.pinned))
    };
    now.chats.len() != before.chats.len() || !before.chats.iter().all(stays)
}

#[cfg(test)]
#[path = "tests/canvas.rs"]
mod tests;
