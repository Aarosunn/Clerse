use super::lost::Of;
use super::*;
use clerse_protocol::{CanvasChats, ChatNodes};
use serde::Deserialize;

impl Model {
    pub(super) fn ask_for_unknown_chats(&mut self, canvas: &CanvasChats) {
        let project_id = canvas.project_id;
        if self.nodes_of != Some(project_id)
            || !self.listed.contains(&Call::NodeList { project_id })
        {
            return;
        }
        for chat in canvas.chats.iter().filter(|c| c.folder_id == project_id) {
            let node_id = chat.chat_id;
            if self.index_of(node_id).is_none() && self.chats_asked.insert(node_id) {
                self.view_calls.push(Call::ChatNodes { node_id });
            }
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
        let was_left = !self.chats_asked.remove(node_id);
        match result {
            _ if was_left => Some(vec![]),
            Ok(chat) => Some(match ChatNodes::deserialize(chat) {
                Ok(chat) => self.take_in(chat),
                Err(_) => {
                    self.unread(call);
                    vec![]
                }
            }),
            Err(e) if e.code == ErrorCode::NotFound => Some(vec![]),
            Err(_) => None,
        }
    }

    fn take_in(&mut self, chat: ChatNodes) -> Vec<Call> {
        let ChatNodes { chat_id, nodes } = chat;
        let of_chat: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        self.nodes.retain(|n| !of_chat.contains(&n.id));
        self.nodes.extend(nodes);
        self.reorder();
        self.heard_of(|of| matches!(of, Of::Chat(id, _) if of_chat.contains(id)));
        self.ask_for_new_list(chat_id);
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
