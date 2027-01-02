use super::{Then, Turn, per_turn_cost};
use crate::data::store::now_ms;
use crate::drivers::Gone;
use crate::drivers::event::{End, TurnEnd};
use crate::execution::{pool, reply};
use crate::features::{accounts, changed, context, copies, same_folder};
use clerse_protocol::{AgentStatus, EndReason, Event, NodeStatus, RpcError, TurnUsage};
use std::path::PathBuf;
use tokio::time::Instant;

impl Turn {
    pub(super) fn turn_end(&mut self, turn: TurnEnd) -> Then {
        let id = self.node.id;
        if turn.unsent {
            self.not_heard();
        }
        if let End::Failed {
            reason, api_status, ..
        } = &turn.end
        {
            let status = api_status.map_or_default(|s| format!(" (api_status {s})"));
            eprintln!("clerse-daemon: turn for node {id} failed: {reason:?}{status}");
        }
        let (reason, api_status, error) = match turn.end {
            End::SessionGone if self.retry.is_some() => {
                self.resume_miss = true;
                return Then::Leave;
            }
            End::SessionGone => {
                let reason = EndReason::CliError;
                eprintln!(
                    "clerse-daemon: turn for node {id} failed: {reason:?}: its session is gone"
                );
                (reason, None, Some(turn.text.clone()))
            }
            End::Failed {
                reason: EndReason::Auth,
                api_status,
                message,
                ..
            } => {
                let message = accounts::not_signed_in(&self.app, &self.setup.cli, message);
                (EndReason::Auth, api_status, Some(message))
            }
            End::Failed {
                reason,
                api_status,
                message,
                ..
            } => (reason, api_status, Some(message)),
            End::Interrupted => (EndReason::Cancelled, None, Some("cancelled".to_owned())),
            End::Completed => (EndReason::Completed, None, None),
        };
        self.start_no_more();
        let is_error = error.is_some();
        let cost_usd = per_turn_cost(turn.cost_turn, turn.cost_session, self.cost_base);
        let cost_usd = self.with_own_cost(cost_usd);
        let c = &mut self.node.content;
        c.end = Some(reason);
        c.api_status = api_status;
        if c.text.is_empty() && !is_error {
            c.text = turn.text.clone();
        }
        c.session_cost_usd = turn.cost_session;
        c.cost_usd = cost_usd;
        c.usage = TurnUsage::from_cli_usage(&turn.usage);
        if is_error {
            // Recorded: `api_error.ndjson`, `not_logged_in.ndjson` say the error in a message
            // first.
            let said = |e: &String| c.tools.is_empty() && e.trim() == c.text.trim();
            if error.as_ref().is_some_and(said) {
                c.text.clear();
            }
            c.error = error;
        }
        if turn.session_id.is_some() {
            self.node.claude_session_id = turn.session_id;
        }
        self.node.status = if is_error {
            NodeStatus::Error
        } else {
            NodeStatus::Done
        };
        self.stamp_finished();
        self.save();
        if !is_error && self.fail_unsaved() {
            return Then::Leave;
        }
        self.follow();
        self.keep_where_it_worked();
        match reason {
            EndReason::Completed => self.agents.turn_over(&self.app, AgentStatus::Done),
            EndReason::Cancelled => self.agents.turn_over(&self.app, AgentStatus::Stopped),
            _ => self.agents.turn_over(&self.app, AgentStatus::Failed),
        }
        if !is_error {
            if let Some(at) = &self.resume_at
                && let Err(e) = self.app.store.set_resume_point(id, at)
            {
                eprintln!("clerse-daemon: could not save resume point for node {id}: {e}");
            }
            if self.spawned.is_none()
                && let Some(head) = self.window_head()
            {
                crate::features::describe::on_turn_completed(&self.app, head);
            }
        }
        let settles = turn.context_follows && self.spawned.is_none();
        if settles {
            self.settling = Some(pool::Pool::settling(&self.app, id));
            self.ctx_deadline =
                Some(Instant::now() + context::answer_wait(reason == EndReason::Completed));
        }
        if is_error {
            self.return_plan_note();
        }
        self.end_with(if reason == EndReason::Cancelled {
            Event::Error {
                node_id: Some(id),
                message: "cancelled".into(),
                reason: Some(reason),
            }
        } else {
            Event::Result {
                node_id: id,
                text: turn.text,
                cost_usd,
                usage: turn.usage,
                is_error,
                reason: Some(reason),
            }
        });
        if settles { Then::Settle } else { Then::Leave }
    }

    fn with_own_cost(&mut self, cost: Option<f64>) -> Option<f64> {
        let own = Some(std::mem::take(&mut self.own_cost)).filter(|c| *c > 0.0);
        match (cost, own) {
            (Some(cost), Some(own)) => Some(cost + own),
            (cost, own) => cost.or(own),
        }
    }

    pub(super) fn not_heard(&mut self) {
        self.node.claude_session_id = None;
    }

    fn return_plan_note(&mut self) {
        if self.node.claude_session_id.is_some() {
            return;
        }
        let (Some((attachment, note)), Some(user)) = (self.plan_note.take(), self.node.parent_id)
        else {
            return;
        };
        crate::features::plan::return_note(&self.app, &note);
        let patched = self.app.store.patch_node(user, |n| {
            n.content.attachments.retain(|a| a.id != attachment);
            Ok::<(), RpcError>(())
        });
        match patched {
            Ok(Some(Ok(node))) => self.emit(Event::NodeUpdated { node }),
            Ok(_) => {}
            Err(e) => eprintln!("clerse-daemon: could not save node {user}: {e}"),
        }
    }

    fn fail_unsaved(&mut self) -> bool {
        let why = self.app.store.unsaved(self.node.id);
        let failed = why.is_some();
        if let Some(why) = why {
            self.fail(EndReason::NotSaved, why);
        }
        failed
    }

    pub(super) fn fail(&mut self, reason: EndReason, message: String) {
        self.fail_gone(Gone {
            reason,
            message,
            log: None,
        });
    }

    pub(super) fn end_stopped(&mut self, may_run: Option<&'static str>) {
        match may_run {
            Some(why) => self.fail_gone(Gone {
                reason: EndReason::CliError,
                message: why.into(),
                log: Some(why.into()),
            }),
            None => self.fail(EndReason::Cancelled, "cancelled".into()),
        }
    }

    pub(super) fn fail_gone(&mut self, gone: Gone) {
        eprintln!(
            "clerse-daemon: turn for node {} failed: {}",
            self.node.id,
            gone.for_log()
        );
        let (reason, msg) = (gone.reason, gone.message);
        self.start_no_more();
        self.node.status = NodeStatus::Error;
        let held = self.spawned.as_mut().and_then(|a| a.held.take_cost());
        self.own_cost += held.unwrap_or(0.0);
        self.node.content.cost_usd = self.with_own_cost(self.node.content.cost_usd);
        self.node.content.error = Some(msg.clone());
        self.node.content.end = Some(reason);
        self.stamp_finished();
        self.save();
        self.follow();
        self.keep_where_it_worked();
        let agents = match reason {
            EndReason::Cancelled => AgentStatus::Stopped,
            _ => AgentStatus::Failed,
        };
        self.agents.settle(&self.app, agents);
        self.return_plan_note();
        self.end_with(Event::Error {
            node_id: Some(self.node.id),
            message: msg,
            reason: Some(reason),
        });
    }

    fn keep_where_it_worked(&mut self) {
        let tools = self.node.content.tools.iter().chain(self.agents.tools());
        self.worked_in = copies::worked_in(tools, self.setup.cwd());
    }

    fn end_with(&mut self, ended: Event) {
        let tools = || self.node.content.tools.iter().chain(self.agents.tools());
        let edited = changed::edited(tools(), self.setup.cwd());
        let paths = edited.iter().map(PathBuf::as_path);
        same_folder::edited(&self.app, self.chats_reply(), self.setup.cwd(), paths);
        if let Some(watch) = self.changes.take()
            && tools().any(changed::may_write_unnamed)
        {
            self.found = Some(watch.end(edited));
        }
        self.app.store.to_disk().notify_one();
        let app = self.app.clone();
        let _order = app.clear_changes();
        self.slot = None;
        self.emit(ended);
        self.emit(Event::NodeUpdated {
            node: self.node.clone(),
        });
        crate::features::views::agent_over(&app, &self.node);
    }

    fn stamp_finished(&mut self) {
        reply::thought_over(&mut self.node);
        reply::none_comes(&self.app, &mut self.node);
        self.settle_permissions(match self.node.content.end {
            Some(EndReason::Cancelled) => "turn cancelled",
            _ => "turn ended",
        });
        self.node.content.finished_at = Some(now_ms().max(self.node.created_at));
    }

    pub(super) fn save(&self) {
        reply::save(&self.app, &self.node);
    }

    pub(super) fn emit(&self, ev: Event) {
        reply::tell(&self.app, &self.node, ev);
    }
}
