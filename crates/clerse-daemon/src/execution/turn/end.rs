//! The end of a turn: done, stopped or failed, and the reply saved and sent out.

use super::{Then, Turn, per_turn_cost};
use crate::data::store::now_ms;
use crate::drivers::event::{End, TurnEnd};
use crate::execution::{pool, reply};
use crate::features::{accounts, context};
use clerse_protocol::{AgentStatus, EndReason, Event, NodeStatus, RpcError, TurnUsage};
use tokio::time::Instant;

impl Turn {
    pub(super) fn turn_end(&mut self, turn: TurnEnd) -> Then {
        let id = self.node.id;
        if turn.unsent {
            self.not_heard();
        }
        let (reason, api_status, error) = match turn.end {
            // Not this turn's end: `run` asks once more, in a new session.
            End::SessionGone if self.retry.is_some() => {
                self.resume_miss = true;
                return Then::Leave;
            }
            End::SessionGone => (EndReason::CliError, None, Some(turn.text.clone())),
            End::Failed {
                reason: EndReason::Auth,
                api_status,
                message,
            } => {
                let message = accounts::not_signed_in(&self.app, &self.setup.cli, message);
                (EndReason::Auth, api_status, Some(message))
            }
            End::Failed {
                reason,
                api_status,
                message,
            } => (reason, api_status, Some(message)),
            End::Interrupted => (EndReason::Cancelled, None, Some("cancelled".to_owned())),
            End::Completed => (EndReason::Completed, None, None),
        };
        self.stop_agents();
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
            // A CLI can say the error in a message first. It is no answer, and stands once.
            let said = |e: &String| c.tools.is_empty() && e.trim() == c.text.trim();
            if error.as_ref().is_some_and(said) {
                c.text.clear();
            }
            c.error = error;
        }
        if turn.session_id.is_some() {
            self.node.claude_session_id = turn.session_id.clone();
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
        match reason {
            EndReason::Completed => self.agents.turn_over(&self.app, AgentStatus::Done),
            EndReason::Cancelled => self.agents.turn_over(&self.app, AgentStatus::Stopped),
            _ => self.agents.turn_over(&self.app, AgentStatus::Failed),
        }
        if !is_error {
            // Before the slot is free: the next turn from this node reads it.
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
        // Nobody asks how full an agent's window is once it has answered.
        let settles = turn.context_follows && self.spawned.is_none();
        if settles {
            // Also before the slot is free: the next turn from this node waits for this process.
            self.settling = Some(pool::Pool::settling(&self.app, id));
            self.ctx_deadline =
                Some(Instant::now() + context::answer_wait(reason == EndReason::Completed));
        }
        if is_error {
            self.return_plan_note();
        }
        self.end_with(if reason == EndReason::Cancelled {
            // As [`Self::fail`] says it: to a client a Stop is a Stop, however it was done.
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
                session_id: turn.session_id,
                usage: turn.usage,
                is_error,
                reason: Some(reason),
            }
        });
        if settles {
            Then::Settle // The turn is saved: a missing answer costs only the snapshot.
        } else {
            Then::Leave
        }
    }

    /// `cost` with that of the CLI's own turns in this one, which counts once. The turn may have no cost of
    /// its own.
    fn with_own_cost(&mut self, cost: Option<f64>) -> Option<f64> {
        let own = Some(std::mem::take(&mut self.own_cost)).filter(|c| *c > 0.0);
        match (cost, own) {
            (Some(cost), Some(own)) => Some(cost + own),
            (cost, own) => cost.or(own),
        }
    }

    /// The CLI never got the message, though the reply can have the words of a turn of the CLI's own:
    /// without a session, the next message brings the chat along.
    pub(super) fn not_heard(&mut self) {
        self.node.claude_session_id = None;
    }

    /// A turn that ends before the CLI reported a session never told Claude anything: the plan
    /// note goes back to the plan for the next turn, and off the message, so a retry (which
    /// sends the message's own attachments again) carries it once.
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

    /// Ends the turn as failed if its last save did not work. The client has what was said; the
    /// store writes it once it can.
    fn fail_unsaved(&mut self) -> bool {
        let why = self.app.store.unsaved(self.node.id);
        let failed = why.is_some();
        if let Some(why) = why {
            self.fail(EndReason::NotSaved, why);
        }
        failed
    }

    pub(super) fn fail(&mut self, reason: EndReason, msg: String) {
        eprintln!(
            "clerse-daemon: turn for node {} failed: {msg}",
            self.node.id
        );
        self.stop_agents();
        self.node.status = NodeStatus::Error;
        self.node.content.cost_usd = self.with_own_cost(self.node.content.cost_usd);
        self.node.content.error = Some(msg.clone());
        self.node.content.end = Some(reason);
        self.stamp_finished();
        self.save();
        self.follow();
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

    /// The turn is over: free its slot and say so with `ended` and the final node.
    fn end_with(&mut self, ended: Event) {
        // A `node.delete` or `turn.restore` that waits for the slot goes on after these events:
        // an update sent after `node_deleted` would bring the node back in the clients.
        let app = self.app.clone();
        let _order = app.clear_changes();
        // Before the events: a client reacting to them must not be told `busy`.
        self.slot = None;
        self.emit(ended);
        self.emit(Event::NodeUpdated {
            node: self.node.clone(),
        });
    }

    /// Daemon clock, clamped so `finished_at >= created_at` even if the wall clock stepped back.
    fn stamp_finished(&mut self) {
        reply::thought_over(&mut self.node);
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
        self.app.emit(self.project_id, ev);
    }
}
