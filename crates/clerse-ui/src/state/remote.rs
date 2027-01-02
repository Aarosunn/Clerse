use std::collections::{HashMap, HashSet};

use clerse_protocol::{
    Call, ChatRemoteControl, NodeId, NodeStatus, PermissionMode, RemoteControl, RpcError,
};
use serde_json::Value;

use super::{LeftPopup, Model, sentence};

#[derive(Default)]
pub(super) struct Remotes {
    stands: HashMap<NodeId, RemoteControl>,
    asked: HashSet<NodeId>,
    switching: HashSet<NodeId>,
    refused: HashMap<NodeId, Refused>,
}

struct Refused {
    why: String,
    enabled: bool,
    chat: Option<ChatState>,
    seen: bool,
}

#[derive(PartialEq)]
struct ChatState {
    mode: PermissionMode,
    last: NodeId,
    status: NodeStatus,
    cli_spoke: bool,
}

impl Remotes {
    pub(super) fn connection_lost(&mut self) {
        self.asked.clear();
        self.switching.clear();
        self.refused.clear();
        for stands in self.stands.values_mut().filter(|s| s.is_on()) {
            *stands = RemoteControl::Unknown;
        }
    }

    pub(super) fn forget(&mut self, gone: impl Fn(NodeId) -> bool) {
        self.stands.retain(|head, _| !gone(*head));
        self.refused.retain(|head, _| !gone(*head));
    }
}

impl Model {
    pub fn remote_popup(&self) -> Option<NodeId> {
        match self.left_popup {
            Some(LeftPopup::Remote(owner)) => Some(owner),
            _ => None,
        }
    }

    pub fn open_remote(&mut self, owner: NodeId) {
        self.left_popup = Some(LeftPopup::Remote(owner));
    }

    pub(super) fn remote_popup_goes_to(&mut self, chat: NodeId) {
        if self.remote_popup() == Some(crate::derive::EMPTY_WIN as NodeId) {
            self.open_remote(chat);
        }
    }

    pub fn remote_request(&mut self, head: NodeId) -> Option<Call> {
        if !self.listens() || !self.remotes.asked.insert(head) {
            return None;
        }
        Some(Call::ChatGetRemoteControl { node_id: head })
    }

    pub fn remote_control(&self, head: NodeId) -> Option<&RemoteControl> {
        self.remotes.stands.get(&head)
    }

    pub fn remote_switching(&self, head: NodeId) -> bool {
        self.remotes.switching.contains(&head)
    }

    pub fn remote_refused(&self, head: NodeId) -> Option<&str> {
        self.remotes.refused.get(&head).map(|r| r.why.as_str())
    }

    pub fn switch_remote(&mut self, head: NodeId, enabled: bool) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        if !self.remotes.switching.insert(head) {
            return vec![];
        }
        self.remotes.refused.remove(&head);
        vec![Call::ChatRemoteControl {
            node_id: head,
            enabled,
        }]
    }

    pub(super) fn remote_is(&mut self, chat: ChatRemoteControl) {
        let ChatRemoteControl {
            node_id: head,
            remote_control: now,
        } = chat;
        if self.remotes.stands.get(&head) != Some(&now) {
            self.remotes.refused.remove(&head);
            self.remotes.stands.insert(head, now);
        }
    }

    pub(super) fn remote_answered(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        let (node, switched) = match *call {
            Call::ChatGetRemoteControl { node_id } => (node_id, None),
            Call::ChatRemoteControl { node_id, enabled } => (node_id, Some(enabled)),
            _ => return None,
        };
        if switched.is_some() {
            self.remotes.switching.remove(&node);
        }
        let said = match (result, switched) {
            (Ok(_), Some(false)) => {
                return Some(vec![Call::ChatGetRemoteControl { node_id: node }]);
            }
            (Ok(said), _) => super::parse::<ChatRemoteControl>(said.clone()),
            (Err(e), switched) => {
                eprintln!("clerse: {}: {}", super::method_name(call), e.message);
                if let Some(enabled) = switched {
                    let refused = Refused {
                        why: sentence(&e.message),
                        enabled,
                        chat: self.chat_now(node),
                        seen: false,
                    };
                    self.remotes.refused.insert(node, refused);
                }
                return Some(vec![]);
            }
        };
        match said {
            Some(chat) => {
                self.remember_window(node, chat.node_id);
                self.remote_is(chat);
            }
            None => self.unread(call),
        }
        Some(vec![])
    }

    fn chat_now(&self, head: NodeId) -> Option<ChatState> {
        let tip = self.own_line(head)?.tip;
        let tip = &self.nodes[self.index_of(tip)?];
        Some(ChatState {
            mode: self.permission_mode(head),
            last: tip.id,
            status: tip.status,
            cli_spoke: tip.content.model.is_some(),
        })
    }

    pub(crate) fn drop_outdated_refusals(&mut self) {
        let mut refused = std::mem::take(&mut self.remotes.refused);
        refused.retain(|&head, r| !r.enabled || r.chat == self.chat_now(head));
        self.remotes.refused = refused;
    }

    pub fn tell_remote_refused(&mut self, open: Option<NodeId>) -> bool {
        let mut told = vec![];
        self.remotes.refused.retain(|&head, r| {
            if open == Some(head) {
                r.seen = true;
                return true;
            }
            if !r.seen {
                told.push((head, std::mem::take(&mut r.why)));
            }
            false
        });
        let tells = !told.is_empty();
        for (head, why) in told {
            self.notice(why);
            self.scope_status(Some(head).filter(|id| self.own_line(*id).is_some()));
        }
        tells
    }
}
