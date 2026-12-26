use super::*;
use clerse_protocol::CanvasChats;

#[derive(Default)]
pub(crate) struct Canvas {
    chats: Option<CanvasChats>,
    read: HashSet<ProjectId>,
    asked: bool,
    told: Option<NodeId>,
    opened: Option<(NodeId, NodeId)>,
    no_room: String,
}

impl Canvas {
    pub(super) fn forget_asked(&mut self) {
        (self.chats, self.asked, self.told) = (None, false, None);
        self.read.clear();
    }

    pub(super) fn stands_here(&self) -> impl Iterator<Item = &clerse_protocol::CanvasChat> {
        self.chats.iter().flat_map(|c| &c.chats)
    }
}

impl Model {
    pub(crate) fn canvas_requests(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project.filter(|_| self.listens()) else {
            return vec![];
        };
        let mut calls = vec![];
        if !std::mem::replace(&mut self.canvas.asked, true) {
            let others = self.projects.iter().filter(|p| p.state.is_active());
            let others = others.map(|p| p.id).filter(|id| *id != project_id);
            let ask = |project_id| Call::CanvasChats { project_id };
            calls.extend(std::iter::once(project_id).chain(others).map(ask));
        }
        calls.extend(self.guest_requests());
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

    fn chat_of(&self, at: NodeId) -> Option<NodeId> {
        let node = |id| self.index_of(id).map(|i| &self.nodes[i]);
        let root = self.root_of(at)?;
        let is_chat = |id: &NodeId| node(*id).is_some_and(Node::is_chat);
        (Some(root).filter(is_chat))
            .or_else(|| Some(clerse_protocol::section_chat(node, root)).filter(is_chat))
    }

    pub(super) fn canvas_is(&mut self, canvas: CanvasChats) {
        self.canvas.read.insert(canvas.project_id);
        self.chats_moved(&canvas);
        if Some(canvas.project_id) == self.project {
            self.canvas.chats = Some(canvas);
        }
        self.guests_left();
    }

    pub(super) fn canvas_read(&mut self, canvas: CanvasChats) {
        if !self.canvas.read.contains(&canvas.project_id) {
            self.canvas_is(canvas);
        }
    }

    pub(crate) fn pinned(&self, chat: NodeId) -> Option<bool> {
        self.index_of(chat).filter(|i| self.nodes[*i].is_chat())?;
        let canvas = self.canvas.chats.as_ref()?;
        Some(canvas.chats.iter().any(|c| c.chat_id == chat && c.pinned))
    }

    pub(crate) fn toggle_pin(&mut self, chat: NodeId) -> Vec<Call> {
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

    pub(super) fn says_no_room(&self) -> bool {
        !self.status.is_empty() && self.status == self.canvas.no_room
    }

    pub(super) fn opens(&mut self, chat: NodeId, from: Option<NodeId>) {
        self.canvas.opened = from.map(|from| (chat, from));
    }

    pub(super) fn is_opening(&self, call: &Call) -> bool {
        let opened = self.canvas.opened.map(|(chat, _)| chat);
        matches!(call, Call::CanvasShow { node_id, .. } if opened == Some(*node_id))
    }

    pub(super) fn has_opened(&mut self, call: &Call) {
        if self.is_opening(call) {
            self.canvas.opened = None;
        }
    }

    pub(super) fn canvas_full(&mut self, call: &Call, why: &str) {
        let opened = self.canvas.opened.take();
        if let Call::CanvasShow { node_id, .. } | Call::ChatCanvas { node_id, .. } = call {
            self.does_not_come(*node_id);
        }
        if let (
            Call::ChatCanvas { node_id, .. } | Call::CanvasShow { node_id, .. },
            Some((chat, from)),
        ) = (call, opened)
            && *node_id == chat
            && self
                .selected
                .is_some_and(|at| self.chat_of(at) == Some(chat))
        {
            self.select(Some(from));
        }
        self.on_send_failed(call);
        self.canvas.no_room = sentence(why);
        self.status.clone_from(&self.canvas.no_room);
        if self.view == View::Menu {
            self.menu.say(self.status.clone());
        }
    }
}

#[cfg(test)]
#[path = "tests/canvas.rs"]
mod tests;
