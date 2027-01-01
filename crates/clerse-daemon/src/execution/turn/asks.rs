use super::Turn;
use crate::control::permissions;
use crate::control::permissions::PermUpdate;
use crate::data::store::{cancel_pending, now_ms};
use crate::drivers::event::{Ask, AskId};
use crate::execution::reply;
use crate::features::spawned::Spawned;
use crate::features::{agent_tools, new_chats, send_message, spawned};
use clerse_protocol::{ChatOpening, NodeId, PermissionOutcome, ToolPermission};
use serde_json::Value;

const NOT_BY_A_SUBAGENT: &str = "nothing will be opened, sent or started: only the \
     chat itself can do that, not an agent it started";

impl Turn {
    pub(super) fn early_permission(&mut self, tool_id: &str) -> Option<ToolPermission> {
        let (requested_at, answer) = self.early.remove(tool_id)?;
        Some(ToolPermission {
            outcome: answer
                .as_ref()
                .map_or(PermissionOutcome::Pending, |u| u.outcome),
            requested_at,
            resolved_at: answer.as_ref().map(|u| u.resolved_at.max(requested_at)),
            message: answer.and_then(|u| u.message),
        })
    }

    pub(super) fn yes_not_said(&mut self, ask: AskId, told_no: bool, why: &str) {
        let settled = self.asks.yes_not_said(ask, told_no, why);
        self.settled_again(settled);
    }

    pub(super) fn phone_answered(&mut self, ask: AskId) {
        let settled = self.asks.phone_answered(ask);
        self.settled_again(settled);
    }

    fn settled_again(&mut self, settled: Option<(NodeId, PermUpdate)>) {
        match settled {
            Some((node, update)) if node == self.node.id => self.apply_permission(update),
            Some((node, update)) if !self.agents.answer_tool(&self.app, &update) => {
                reply::answer_late(&self.app, node, &update);
            }
            _ => {}
        }
    }

    pub(super) fn ask(&mut self, mut a: Ask) {
        let spawned = self.spawned.as_ref();
        if spawned.is_some_and(|agent| agent.other_cli) {
            a.without_rules();
        }
        let opens = self.ask_of_ours(&mut a);
        if let Some(tid) = &a.tool_id
            && !reply::ask_tool(&self.app, &mut self.node, tid)
            && !self.agents.ask_tool(&self.app, tid)
        {
            self.early.insert(tid.clone(), (now_ms(), None));
        }
        let agent = (self.agents)
            .asking(a.tool_id.as_deref(), a.agent.as_deref())
            .or_else(|| Some((spawned?.id(), false)));
        let ask = permissions::Ask {
            started_by: spawned.map(Spawned::started_by),
            opens,
            ..permissions::Ask::new(a, self.setup.cli.driver, self.mode, agent)
        };
        self.asks.ask(self.project_id, self.node.id, ask);
    }

    fn ask_of_ours(&self, a: &mut Ask) -> Option<ChatOpening> {
        let shown = agent_tools::acting(&a.tool).map(|tool| (tool, a.input.clone()));
        let mut about = shown.clone();
        let starts = |about: Option<&(&str, Value)>| match about {
            Some((agent_tools::SPAWN, input)) => {
                spawned::starts(&self.app, &self.setup, input).ok()
            }
            _ => None,
        };
        if let Some(calls) = &self.calls {
            match &a.tool_id {
                Some(call) => {
                    if about.is_none() {
                        // Codex can ask about a call without its input (approvals: dev/fixtures/codex).
                        about = calls.said(call);
                        let said = about
                            .iter()
                            .filter(|(tool, _)| !agent_tools::opens_a_chat(tool));
                        (a.details)
                            .extend(said.map(|(_, s)| format!("it is about this call: {s}")));
                    }
                    let shown = shown.map_or_default(|(_, input)| input);
                    calls.asked(call, shown, starts(about.as_ref()));
                }
                None if a.agent.is_none() && a.tool == agent_tools::SERVER => calls.asked_of_one(),
                None => {}
            }
        }
        match about {
            Some((
                tool @ (agent_tools::SPAWN
                | agent_tools::SEND
                | agent_tools::OPEN
                | agent_tools::BRANCH),
                _,
            )) if a.agent.is_some() => {
                if tool != agent_tools::SEND {
                    a.without_rules();
                }
                a.details.push(NOT_BY_A_SUBAGENT.into());
                None
            }
            Some((agent_tools::SPAWN, input)) => {
                a.without_rules();
                (a.details).extend(spawned::start_says(&self.app, &self.setup, &input));
                None
            }
            Some((agent_tools::SEND, input)) => {
                (a.details).push(send_message::goes_to(&self.app, self.node.id, &input));
                None
            }
            Some((agent_tools::OPEN, input)) => {
                a.without_rules();
                let place = new_chats::place(&self.app, self.node.id, &input);
                let (opening, asks) =
                    new_chats::opens(&self.app, self.node.id, &self.setup, &input, &place);
                a.details.extend(asks);
                if let (Some(calls), Some(call)) = (&self.calls, &a.tool_id) {
                    calls.asked_to_open(call, place.ok());
                }
                Some(opening)
            }
            Some((agent_tools::BRANCH, input)) => {
                a.without_rules();
                let (opening, asks) =
                    new_chats::branches(&self.app, self.node.id, &self.setup, &input);
                a.details.extend(asks);
                Some(opening)
            }
            _ => None,
        }
    }

    pub(super) fn apply_permission(&mut self, u: PermUpdate) {
        if let Some(calls) = &self.calls {
            calls.answered(&u.tool_use_id, u.outcome == PermissionOutcome::Allowed);
        }
        if !reply::answer_tool(&self.app, &mut self.node, &u)
            && !self.agents.answer_tool(&self.app, &u)
            && let Some(e) = self.early.get_mut(&u.tool_use_id)
        {
            e.1 = Some(u);
        }
    }

    pub(super) fn settle_permissions(&mut self, why: &str) {
        for update in self.asks.turn_over(why) {
            self.apply_permission(update);
        }
        self.early.clear();
        cancel_pending(&mut self.node.content);
    }
}
