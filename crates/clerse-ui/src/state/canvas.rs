use super::*;
use clerse_protocol::{CanvasChat, CanvasChats};

#[derive(Default)]
pub(crate) struct Canvas {
    chats: Option<CanvasChats>,
    asked: bool,
    told: Option<NodeId>,
    opened: Option<(NodeId, Option<NodeId>)>,
    no_room: String,
}

impl Canvas {
    pub(super) fn forget_asked(&mut self) {
        (self.chats, self.asked, self.told) = (None, false, None);
    }
}

impl Model {
    pub(crate) fn canvas_requests(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project.filter(|_| self.listens()) else {
            return vec![];
        };
        let mut calls = vec![];
        if !std::mem::replace(&mut self.canvas.asked, true) {
            calls.push(Call::CanvasChats { project_id });
        }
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
        if Some(canvas.project_id) != self.project {
            return;
        }
        let before = self.canvas.chats.as_ref();
        if self.says_no_room() && before.is_some_and(|b| opened_closed_or_unpinned(b, &canvas)) {
            self.status.clear();
        }
        self.canvas.chats = Some(canvas);
    }

    pub(super) fn canvas_read(&mut self, canvas: CanvasChats) {
        if self.canvas.chats.is_none() {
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
        self.canvas.opened = Some((chat, from));
    }

    pub(super) fn canvas_full(&mut self, call: &Call, why: &str) {
        let opened = self.canvas.opened.take();
        if let (Call::ChatCanvas { node_id, .. }, Some((chat, from))) = (call, opened)
            && *node_id == chat
            && self
                .selected
                .is_some_and(|at| self.chat_of(at) == Some(chat))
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
        self.on_send_failed(call);
        self.canvas.no_room = sentence(why);
        self.status.clone_from(&self.canvas.no_room);
        if self.view == View::Menu {
            self.menu.say(self.status.clone());
        }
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
