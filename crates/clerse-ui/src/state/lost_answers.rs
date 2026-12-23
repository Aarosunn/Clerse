//! Answers in the user's words that did not arrive as far as anybody knows. They stay with their
//! request while it can still wait. Once it is gone, the message that asked tells whether the
//! daemon had them.

use clerse_protocol::{
    AgentId, Call, Decision, Node, NodeStatus, PermissionOutcome, PermissionRequest,
};

use super::Model;

pub(super) struct LostAnswer {
    request: PermissionRequest,
    decision: Decision,
    reason: Option<String>,
    /// All the user wrote in it, also in answers to questions.
    words: String,
    /// It went out whole, so the daemon can have it.
    written: bool,
    /// On this connection.
    pub(super) agent_asked: bool,
}

enum Fate {
    Done,
    NotThere,
    /// The daemon tells that a request ended before its message says how.
    Open,
}

impl Model {
    pub(super) fn keep_lost_answer(&mut self, call: &Call) {
        let Call::PermissionRespond {
            request_id: id,
            decision,
            message,
            ..
        } = call
        else {
            return;
        };
        let words = self.sent_words.get(id).map(|(_, words)| words);
        let request = self.permissions.iter().find(|p| p.request_id == *id);
        if let (Some(words), Some(request)) = (words.filter(|w| !w.is_empty()), request) {
            let lost = LostAnswer {
                request: request.clone(),
                decision: *decision,
                reason: message.clone(),
                words: words.clone(),
                written: false,
                agent_asked: false,
            };
            self.lost_answers.insert(id.clone(), lost);
        }
    }

    pub(super) fn lost_answer_written(&mut self, call: &Call) {
        if let Call::PermissionRespond { request_id, .. } = call
            && let Some(lost) = self.lost_answers.get_mut(request_id)
        {
            lost.written = true;
        }
    }

    pub(super) fn may_have_arrived(&self, id: &str) -> bool {
        self.lost_answers.get(id).is_some_and(|lost| lost.written)
    }

    pub(super) fn settle_lost_answers(&mut self) {
        let subscribed = |c: &Call| matches!(c, Call::EventsSubscribe { .. });
        if self.lost_answers.is_empty() || !self.listed.iter().any(subscribed) {
            return;
        }
        for (id, mut lost) in std::mem::take(&mut self.lost_answers) {
            let project_id = lost.request.project_id;
            let open = self.waits(&id) || !self.listed.contains(&Call::NodeList { project_id });
            let others = self.menu_nodes.values().flatten();
            let fate = match lost.fate(self.messages().chain(others)) {
                _ if open => Fate::Open,
                Some(fate) => fate,
                None => match lost.request.agent_id {
                    Some(agent_id) => {
                        if !std::mem::replace(&mut lost.agent_asked, true) {
                            self.view_calls.push(Call::AgentNodes { agent_id });
                        }
                        Fate::Open
                    }
                    None => Fate::NotThere,
                },
            };
            self.settle_answer(id, lost, fate);
        }
    }

    /// `nodes` are of the own chat of agent `id`: `all` of it, or what changed.
    pub(super) fn settle_agent_answers(&mut self, id: AgentId, nodes: &[Node], all: bool) {
        for (request, lost) in std::mem::take(&mut self.lost_answers) {
            let about = lost.request.agent_id == Some(id) && !self.waits(&request);
            let fate = match lost.fate(nodes.iter()) {
                _ if !about => Fate::Open,
                None if all => Fate::NotThere,
                fate => fate.unwrap_or(Fate::Open),
            };
            self.settle_answer(request, lost, fate);
        }
    }

    fn waits(&self, request_id: &str) -> bool {
        (self.permissions.iter()).any(|p| p.request_id == request_id)
    }

    fn settle_answer(&mut self, id: String, lost: LostAnswer, fate: Fate) {
        if let Fate::Open = fate {
            self.lost_answers.insert(id, lost);
            return;
        }
        self.lost_reasons.remove(&id);
        self.answers_kept.remove(&id);
        if let Fate::NotThere = fate {
            (self.returned).push((lost.request.node_id, lost.words.into()));
        }
    }
}

impl LostAnswer {
    /// `None`: `nodes` do not have the call it is about.
    fn fate<'a>(&self, mut nodes: impl Iterator<Item = &'a Node>) -> Option<Fate> {
        if !self.written {
            return Some(Fate::NotThere);
        }
        let asked = &self.request;
        let (status, permission) = nodes.find_map(|n| {
            let its = match asked.agent_id {
                Some(_) => n.content.agent_id == asked.agent_id,
                None => n.id == asked.node_id,
            };
            let mut tools = n.content.tools.iter().filter(|_| its);
            let tool = tools.find(|t| Some(&t.id) == asked.tool_use_id.as_ref())?;
            Some((n.status, tool.permission.as_ref()?))
        })?;
        let there = match permission.outcome {
            PermissionOutcome::Pending if status == NodeStatus::Streaming => {
                return Some(Fate::Open);
            }
            PermissionOutcome::Allowed => self.decision != Decision::Deny,
            PermissionOutcome::Denied => {
                self.decision == Decision::Deny && permission.message == self.reason
            }
            _ => false,
        };
        Some(match there {
            true => Fate::Done,
            false => Fate::NotThere,
        })
    }
}
