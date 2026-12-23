//! Answers with the user's words in them that the daemon has not said it has, because the
//! connection broke or it refused them. While the request may still wait, the words stay with it:
//! its card has them when the daemon lists it again. If the request is gone, the message that asked
//! tells how it ended: words that arrived are done with, and the others go to the chat's text box.

use clerse_protocol::{Call, Decision, NodeStatus, PermissionOutcome, PermissionRequest};

use super::Model;

pub(super) struct LostAnswer {
    request: PermissionRequest,
    decision: Decision,
    /// The reason of a no, as it was sent.
    reason: Option<String>,
    /// All the user wrote in it.
    words: String,
    /// It went out whole: the daemon can have it.
    written: bool,
}

/// What became of a lost answer whose request waits no more.
enum Fate {
    /// The daemon had it, or nothing tells.
    Done,
    NotThere,
    /// The request ended, and its message does not say how yet.
    Open,
}

impl Model {
    /// `call` answers a request that is here, and did not arrive as far as anybody knows.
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
            };
            self.lost_answers.insert(id.clone(), lost);
        }
    }

    /// `call` was written before the connection broke.
    pub(super) fn lost_answer_written(&mut self, call: &Call) {
        if let Call::PermissionRespond { request_id, .. } = call
            && let Some(lost) = self.lost_answers.get_mut(request_id)
        {
            lost.written = true;
        }
    }

    /// Whether the daemon can have the lost answer to request `id`.
    pub(super) fn may_have_arrived(&self, id: &str) -> bool {
        self.lost_answers.get(id).is_some_and(|lost| lost.written)
    }

    /// Lost answers whose requests are gone, once the daemon has listed on this connection what waits
    /// and the messages that asked.
    pub(super) fn settle_lost_answers(&mut self) {
        let subscribed = |c: &Call| matches!(c, Call::EventsSubscribe { .. });
        if self.lost_answers.is_empty() || !self.listed.iter().any(subscribed) {
            return;
        }
        for (id, lost) in std::mem::take(&mut self.lost_answers) {
            let project_id = lost.request.project_id;
            let waits = self.permissions.iter().any(|p| p.request_id == id);
            let fate = match waits || !self.listed.contains(&Call::NodeList { project_id }) {
                true => Fate::Open,
                false => self.fate(&lost),
            };
            if let Fate::Open = fate {
                self.lost_answers.insert(id, lost);
                continue;
            }
            self.lost_reasons.remove(&id);
            self.answers_kept.remove(&id);
            if let Fate::NotThere = fate {
                (self.returned).push((lost.request.node_id, lost.words.into()));
            }
        }
    }

    fn fate(&self, lost: &LostAnswer) -> Fate {
        if !lost.written {
            return Fate::NotThere;
        }
        let asked = &lost.request;
        let others = self.menu_nodes.values().flatten();
        let told = (self.messages().chain(others))
            .filter(|n| match asked.agent_id {
                Some(_) => n.content.agent_id == asked.agent_id,
                None => n.id == asked.node_id,
            })
            .find_map(|n| {
                let mut tools = n.content.tools.iter();
                let tool = tools.find(|t| Some(&t.id) == asked.tool_use_id.as_ref())?;
                Some((n.status, tool.permission.as_ref()?))
            });
        let Some((status, permission)) = told else {
            return Fate::Done;
        };
        let there = match permission.outcome {
            PermissionOutcome::Pending if status == NodeStatus::Streaming => return Fate::Open,
            PermissionOutcome::Allowed => lost.decision != Decision::Deny,
            PermissionOutcome::Denied => {
                lost.decision == Decision::Deny && permission.message == lost.reason
            }
            _ => false,
        };
        match there {
            true => Fate::Done,
            false => Fate::NotThere,
        }
    }
}
