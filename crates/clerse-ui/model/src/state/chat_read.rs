use super::lost::Of;
use super::wipe::Renamed;
use super::*;
use clerse_protocol::{CanvasChats, ChatNodes};
use serde::Deserialize;

impl Model {
    pub fn has_read_nodes_of(&self, project_id: ProjectId) -> bool {
        self.nodes_of == Some(project_id) && self.listed.contains(&Call::NodeList { project_id })
    }

    pub(super) fn ask_for_unknown_chats(&mut self, canvas: &CanvasChats) {
        let project_id = canvas.project_id;
        if !self.has_read_nodes_of(project_id) {
            return;
        }
        for chat in canvas.chats.iter().filter(|c| c.folder_id == project_id) {
            let node_id = chat.chat_id;
            if self.index_of(node_id).is_none()
                && !self.wipe_reads(node_id)
                && self.chats_asked.insert(node_id)
            {
                self.view_calls.push(Call::ChatNodes { node_id });
            }
        }
    }

    pub(super) fn ask_for_unknown_chats_here(&mut self) {
        if let Some(canvas) = self.canvas.chats().cloned() {
            self.ask_for_unknown_chats(&canvas);
        }
    }

    pub(super) fn chat_answered(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        let Call::ChatNodes { node_id } = call else {
            return None;
        };
        self.wiped_text_looked_up(*node_id, result);
        let was_left = !self.chats_asked.remove(node_id);
        if was_left && self.tells_whether_it_stands(*node_id, result) {
            return Some(vec![]);
        }
        let for_wipe = (was_left.then(|| self.read_for_wipe(call))).flatten();
        match result {
            _ if was_left && for_wipe.is_none() => Some(vec![]),
            Ok(chat) => Some(match ChatNodes::deserialize(chat) {
                Ok(chat) => self.take_in(chat, for_wipe),
                Err(_) => {
                    self.unread(call);
                    vec![]
                }
            }),
            Err(e) if e.code == ErrorCode::NotFound => Some(vec![]),
            Err(_) => None,
        }
    }

    fn take_in(&mut self, chat: ChatNodes, for_wipe: Option<Renamed>) -> Vec<Call> {
        let ChatNodes { chat_id, nodes } = chat;
        let of_chat: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        let was: Vec<Node> = (self.nodes)
            .extract_if(.., |n| of_chat.contains(&n.id))
            .collect();
        let writes = |n: Node| match n.status {
            NodeStatus::Streaming if for_wipe.is_some() => {
                was.iter().find(|w| w.id == n.id).cloned().unwrap_or(n)
            }
            _ => n,
        };
        self.nodes.extend(nodes.into_iter().map(writes));
        if for_wipe.is_some() {
            self.replaced_for_wipe(of_chat.clone(), was);
        }
        self.reorder();
        self.heard_of(|of| matches!(of, Of::Chat(id, _) if of_chat.contains(id)));
        self.ask_for_new_list(chat_id);
        if let Some(wiped) = for_wipe {
            self.repos_as_of(wiped.from, chat_id);
        }
        self.ask_for_texts_that_had_no_chat();
        self.first_mode_moves();
        if let Some(project) = self.project {
            self.read_agents(project);
        }
        if self.selected.is_none() {
            self.select_shown(None);
        }
        let mut calls = self.context_of_windows(|head| of_chat.contains(&head));
        calls.extend(self.plan_calls(|id| of_chat.contains(&id)));
        calls
    }
}
