//! The calls of a turn that wait for the user: asking, and what came of it.

use super::Turn;
use crate::control::permissions;
use crate::control::permissions::PermUpdate;
use crate::data::store::{cancel_pending, now_ms};
use crate::drivers::event::{Ask, AskId};
use crate::execution::reply;
use crate::features::spawned::Spawned;
use crate::features::{agent_tools, spawned};
use clerse_protocol::{PermissionOutcome, ToolPermission};
use serde_json::Value;

impl Turn {
    /// The request (and its answer) that came before the call `tool_id`.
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

    /// The call `ask` was about does not say "allowed" any more.
    pub(super) fn yes_not_said(&mut self, ask: AskId, told_no: bool, why: &str) {
        match self.asks.yes_not_said(ask, told_no, why) {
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
            // Its chat runs on another CLI: what the user allowed this one is not for that chat to use.
            a.without_rules();
        }
        self.ask_of_start(&mut a);
        // Mark the tool pending before the bridge can answer, so updates arrive in order.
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
            ..permissions::Ask::new(a, self.setup.cli.driver, self.mode, agent)
        };
        self.asks.ask(self.project_id, self.node.id, ask);
    }

    /// If `a` is about the start of an agent, its card says all that starts, and nothing starts
    /// before the answer.
    fn ask_of_start(&self, a: &mut Ask) {
        let ours = agent_tools::ours(&a.tool) == Some(agent_tools::SPAWN);
        let shown = ours.then(|| a.input.clone());
        let mut start = shown.clone();
        let starts = |input: Option<&Value>| spawned::starts(&self.app, &self.setup, input?).ok();
        if let Some(calls) = &self.calls {
            match &a.tool_id {
                Some(call) => {
                    // Codex can ask about a call without a word of what that says.
                    let said = calls.said(call).filter(|_| !ours);
                    a.details
                        .extend(said.iter().map(|s| format!("it is about this call: {s}")));
                    start = start.or(said);
                    calls.asked(call, shown.unwrap_or_default(), starts(start.as_ref()));
                }
                None if a.agent.is_none() && a.tool == agent_tools::SERVER => calls.asked_of_one(),
                None => {}
            }
        }
        if let Some(input) = start {
            // A rule goes by the tool's name: it would cover every account.
            a.without_rules();
            (a.details).extend(spawned::start_says(&self.app, &self.setup, &input));
        }
    }

    /// The bridge answered a request for one of this turn's tools, or for one of its agents'.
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

    /// Turn over: answers already sent but not yet applied land first, then anything still
    /// pending was never answered and becomes `cancelled`.
    pub(super) fn settle_permissions(&mut self, why: &str) {
        for update in self.asks.turn_over(why) {
            self.apply_permission(update);
        }
        self.early.clear();
        cancel_pending(&mut self.node.content);
    }
}
