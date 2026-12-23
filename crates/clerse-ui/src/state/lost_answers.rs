//! Answers in the user's words that did not arrive as far as anybody knows. They stay with their
//! request while it can still wait. Once it is gone, the message that asked tells whether the
//! daemon had them.

use clerse_protocol::{
    AgentId, Call, Decision, Node, NodeId, NodeStatus, PermissionOutcome, PermissionRequest,
    ProjectId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::unsent::{Made, Unsent, What};
use super::{HalfGiven, Model, Ticks};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LostAnswer {
    project_id: ProjectId,
    node_id: NodeId,
    agent_id: Option<AgentId>,
    tool_use_id: Option<String>,
    #[serde(default)]
    requested_at: Option<i64>,
    /// Its project and its message.
    #[serde(default)]
    made: Option<(Made, Made)>,
    decision: Decision,
    reason: Option<String>,
    /// To questions, by their text.
    #[serde(default)]
    answers: Option<Map<String, Value>>,
    /// All the user wrote in it, also in answers to questions.
    words: String,
    /// It went out whole, so the daemon can have it.
    written: bool,
    /// On this connection.
    #[serde(skip)]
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
            updated_input,
        } = call
        else {
            return;
        };
        let answers = updated_input.as_ref().and_then(|i| i.get("answers"));
        let words = self.sent_words.get(id).map(|(_, words)| words);
        let request = self.permissions.iter().find(|p| p.request_id == *id);
        if let (Some(words), Some(request)) = (words.filter(|w| !w.is_empty()), request) {
            let lost = LostAnswer {
                project_id: request.project_id,
                node_id: request.node_id,
                agent_id: request.agent_id,
                tool_use_id: request.tool_use_id.clone(),
                requested_at: request.requested_at,
                made: self.made(request.node_id),
                decision: *decision,
                reason: message.clone(),
                answers: answers.and_then(Value::as_object).cloned(),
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
            if self.of_another_database(&lost) {
                self.set_aside(id, lost);
                continue;
            }
            let project_id = lost.project_id;
            let open = self.waits(&id) || !self.listed.contains(&Call::NodeList { project_id });
            let others = self.menu_nodes.values().flatten();
            let fate = match lost.fate(self.messages().chain(others)) {
                _ if open => Fate::Open,
                Some(fate) => fate,
                None => match lost.agent_id {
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
            let about = lost.agent_id == Some(id) && !self.waits(&request);
            let fate = match lost.fate(nodes.iter()) {
                _ if !about => Fate::Open,
                None if all => Fate::NotThere,
                fate => fate.unwrap_or(Fate::Open),
            };
            self.settle_answer(request, lost, fate);
        }
    }

    pub(crate) fn answers_unsaved(&self) -> impl Iterator<Item = (NodeId, What)> {
        (self.lost_answers.iter()).map(|(id, lost)| (lost.node_id, self.unsaved(id, lost)))
    }

    fn unsaved(&self, id: &str, lost: &LostAnswer) -> What {
        let (cursor, answers, ticked) = self.half_given(id);
        What::Answer {
            request: id.into(),
            lost: lost.clone(),
            field: self.lost_reasons.get(id).map(|w| w.1.clone()),
            so_far: (cursor, answers.clone(), ticked.clone()),
        }
    }

    fn of_another_database(&self, lost: &LostAnswer) -> bool {
        lost.made.is_some_and(|(project, node)| {
            let other = |now: Made, was: Made| now.id == was.id && now.at != was.at;
            (self.projects.iter()).any(|p| other(p.into(), project))
                || self
                    .any_node(node.id)
                    .is_some_and(|n| other(n.into(), node))
        })
    }

    /// Until the database it is of is there again, in this app or a later one.
    fn set_aside(&mut self, id: String, lost: LostAnswer) {
        let what = self.unsaved(&id, &lost);
        self.lost_reasons.remove(&id);
        self.answers_kept.remove(&id);
        match lost.made {
            Some((project, node)) => self.set_aside.push(Unsent {
                project: Some(project),
                node: Some(node),
                what,
            }),
            None => (self.returned).push((lost.node_id, lost.words.into())),
        }
    }

    /// `req` waits. A new database counts from 1 again, so what is here under its id can be another
    /// request's: that one is gone.
    pub(super) fn drop_namesake(&mut self, req: &PermissionRequest) {
        let id = &req.request_id;
        if let Some((id, lost)) = self.lost_answers.remove_entry(id) {
            if lost.is_to(req) {
                self.lost_answers.insert(id, lost);
            } else {
                let at_hand = self.answers_of.as_ref() == Some(&id);
                self.set_aside(id, lost);
                if at_hand {
                    self.reset_question();
                }
            }
        }
        let shown = self.permissions.iter().find(|p| p.request_id == *id);
        if shown.is_some_and(|p| !same_request(p, req)) {
            self.drop_permission(id);
            self.card_replaced = true;
        }
    }

    /// The app that gave the answer to request `id` ended before anybody knew whether it arrived.
    pub(crate) fn answer_before(
        &mut self,
        id: String,
        lost: LostAnswer,
        field: Option<String>,
        so_far: HalfGiven,
    ) {
        let mut waiting = self.permissions.iter().filter(|p| p.request_id == id);
        if self.sent_words.contains_key(&id)
            || self.lost_answers.contains_key(&id)
            || waiting.any(|p| !lost.is_to(p))
        {
            (self.returned).push((lost.node_id, lost.words.into()));
            return;
        }
        if let Some(words) = field {
            self.lost_reasons.insert(id.clone(), (lost.node_id, words));
        }
        if self.answers_of.as_ref() != Some(&id) {
            self.answers_kept.insert(id.clone(), so_far);
        } else if self.answers.is_empty() && self.ticked == Ticks::default() {
            (self.option_cursor, self.answers, self.ticked) = so_far;
        }
        self.lost_answers.insert(id, lost);
        self.settle_lost_answers();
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
            (self.returned).push((lost.node_id, lost.words.into()));
        }
    }
}

fn same_request(a: &PermissionRequest, b: &PermissionRequest) -> bool {
    let of = |r: &PermissionRequest| (r.project_id, r.node_id, r.agent_id, r.requested_at);
    of(a) == of(b) && a.tool_use_id == b.tool_use_id
}

impl LostAnswer {
    fn is_to(&self, r: &PermissionRequest) -> bool {
        (self.project_id, self.node_id, self.agent_id) == (r.project_id, r.node_id, r.agent_id)
            && (self.requested_at, &self.tool_use_id) == (r.requested_at, &r.tool_use_id)
    }

    /// `None`: `nodes` do not have the call it is about.
    fn fate<'a>(&self, mut nodes: impl Iterator<Item = &'a Node>) -> Option<Fate> {
        if !self.written {
            return Some(Fate::NotThere);
        }
        let (status, tool, permission) = nodes.find_map(|n| {
            let its = match self.agent_id {
                Some(_) => n.content.agent_id == self.agent_id,
                None => n.id == self.node_id,
            };
            let mut tools = n.content.tools.iter().filter(|_| its);
            let tool = tools.find(|t| Some(&t.id) == self.tool_use_id.as_ref())?;
            Some((n.status, tool, tool.permission.as_ref()?))
        })?;
        let there = match permission.outcome {
            PermissionOutcome::Pending if status == NodeStatus::Streaming => {
                return Some(Fate::Open);
            }
            // Another window's answer can have won.
            PermissionOutcome::Allowed => {
                let ours = self.answers.as_ref();
                match ours.map(|ours| super::answer::answered_so(tool, ours)) {
                    Some(None) if status == NodeStatus::Streaming => return Some(Fate::Open),
                    same => same.flatten() == Some(true),
                }
            }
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
