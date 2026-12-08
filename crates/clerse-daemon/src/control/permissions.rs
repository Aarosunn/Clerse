//! Pending tool approvals: `claude` asks (`can_use_tool`), a client answers or the deadline denies.
//!
//! The answer is written to the asking process's stdin through the `stdin` channel stored with
//! each pending entry, so whoever resolves it (client, timer, turn end) needs no other handle.

use crate::App;
use crate::data::store::now_ms;
use clerse_protocol::{
    DecidedPermission, Decision, ErrorCode, Event, Inbox, NodeId, PermissionOutcome,
    PermissionRequest, ProjectId, RpcError,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

/// What the bridge tells the turn that owns the node, so the turn writes it onto the `ToolCall`
/// itself (the turn rewrites all of `content_json` on every save; the bridge must not write it).
#[derive(Debug, PartialEq)]
pub struct PermUpdate {
    pub tool_use_id: String,
    pub outcome: PermissionOutcome,
    pub resolved_at: i64,
}

const DEFAULT_TIMEOUT_SECS: f64 = 60.0;

#[derive(Default)]
pub struct Permissions {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    pending: HashMap<String, Pending>,
    /// "Allow always" answers, per (project, tool), for this daemon's lifetime (ADR 0001 #8).
    always: HashSet<(ProjectId, String)>,
}

struct Pending {
    req: PermissionRequest,
    /// The CLI's own id for the request: the one its process expects back on stdin.
    /// `req.request_id` (what clients see and answer with) is namespaced per turn.
    cli_id: String,
    stdin: UnboundedSender<String>,
    /// The owning turn's channel for `PermUpdate`s.
    turn: UnboundedSender<PermUpdate>,
    /// Questions and other must-ask requests: "allow always" is never remembered for them.
    interactive: bool,
}

impl Permissions {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// All pending requests, any project (permission events are not project-filtered).
    pub fn pending(&self) -> Vec<PermissionRequest> {
        let mut out: Vec<_> = self
            .lock()
            .pending
            .values()
            .map(|p| p.req.clone())
            .collect();
        out.sort_by_key(|r| r.deadline_ms);
        out
    }
}

/// `inbox.list`: pending requests (memory) and decided ones (read back from the event log, which
/// already holds every control_request / permission_resolved; no table of its own).
pub fn inbox(app: &App, since: i64) -> Result<Inbox, RpcError> {
    let rows = app
        .store
        .resolved_permissions(since, 200)
        .map_err(crate::drivers::claude::internal)?;
    let decided = rows
        .into_iter()
        .filter_map(|(q, r)| {
            let Ok(Event::ControlRequest(request)) = serde_json::from_str(&q) else {
                return None;
            };
            let Ok(Event::PermissionResolved {
                reason,
                outcome: Some(outcome),
                resolved_at: Some(resolved_at),
                ..
            }) = serde_json::from_str(&r)
            else {
                return None; // rows from before `outcome` existed
            };
            // A turn that ended first is not a decision.
            (outcome != PermissionOutcome::Cancelled).then_some(DecidedPermission {
                request,
                outcome,
                reason,
                resolved_at,
            })
        })
        .collect();
    Ok(Inbox {
        pending: app.perms.pending(),
        decided,
    })
}

/// What the turn runner got from a `can_use_tool` control request.
pub struct Ask {
    pub request_id: String,
    pub tool_use_id: Option<String>,
    pub tool_name: String,
    pub input: Value,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    /// The CLI's `requires_user_interaction` flag on the raw request.
    pub requires_user_interaction: bool,
    /// The turn runs in plan mode: a remembered "allow always" is not applied (review-4 #6).
    pub plan_mode: bool,
}

/// An answer here is the user's input, not a policy: it must be asked every time. A plan is
/// approved plan by plan: "allow always" on one must not approve every later plan unseen.
fn is_interactive(ask: &Ask) -> bool {
    ask.requires_user_interaction
        || ask.tool_name == "AskUserQuestion"
        || ask.tool_name == "ExitPlanMode"
}

const MAX_TIMEOUT_SECS: f64 = 86_400.0;

/// The `permission_timeout_secs` setting clamped to [1, 86400]; missing or non-numeric → default.
fn timeout_secs(setting: Option<Value>) -> f64 {
    setting
        .and_then(|v| v.as_f64())
        .map_or(DEFAULT_TIMEOUT_SECS, |s| s.clamp(1.0, MAX_TIMEOUT_SECS))
}

/// Auto-allow if remembered, else park the request, tell clients, and arm the deadline.
pub fn on_request(
    app: &Arc<App>,
    project_id: ProjectId,
    node_id: NodeId,
    stdin: UnboundedSender<String>,
    turn: UnboundedSender<PermUpdate>,
    ask: Ask,
) {
    let interactive = is_interactive(&ask);
    // Each `claude` process numbers its requests on its own (the fake does; the real CLI uses
    // UUIDs), so two live turns could send the same id: clients see it prefixed with the node, and
    // `Pending` keeps the CLI's id (ADR 0008). Also on the auto-allowed path.
    let public_id = format!("{node_id}:{}", ask.request_id);
    let remembered = !interactive
        && !ask.plan_mode
        && app
            .perms
            .lock()
            .always
            .contains(&(project_id, ask.tool_name.clone()));
    if remembered {
        let now = now_ms();
        let _ = stdin.send(allow_line(&ask.request_id, ask.input));
        notify_turn(
            &turn,
            ask.tool_use_id.clone(),
            PermissionOutcome::Allowed,
            now,
        );
        app.emit(
            project_id,
            Event::PermissionResolved {
                request_id: public_id,
                allowed: true,
                reason: format!("{} is always allowed for this project", ask.tool_name),
                tool_use_id: ask.tool_use_id,
                outcome: Some(PermissionOutcome::Allowed),
                resolved_at: Some(now),
            },
        );
        return;
    }

    let secs = timeout_secs(
        app.store
            .get_setting("global", "permission_timeout_secs")
            .ok()
            .flatten(),
    );
    let asked = now_ms();
    let req = PermissionRequest {
        request_id: public_id.clone(),
        project_id,
        node_id,
        tool_name: ask.tool_name,
        input: ask.input,
        tool_use_id: ask.tool_use_id,
        description: ask.description,
        decision_reason: ask.decision_reason,
        requested_at: Some(asked),
        deadline_ms: asked + (secs * 1000.0) as i64,
    };
    app.perms.lock().pending.insert(
        req.request_id.clone(),
        Pending {
            req: req.clone(),
            cli_id: ask.request_id.clone(),
            stdin,
            turn,
            interactive,
        },
    );
    app.emit(project_id, Event::ControlRequest(req));

    let timer_app = app.clone();
    app.spawn(async move {
        tokio::time::sleep(Duration::from_secs_f64(secs)).await;
        // No-op if a client already answered.
        let msg = "Timed out waiting for approval in Clerse";
        resolve(
            &timer_app,
            &public_id,
            Decision::Deny,
            None,
            Some(msg.into()),
            PermissionOutcome::TimedOut,
        );
    });
}

/// A client's `permission.respond`.
pub fn respond(
    app: &Arc<App>,
    request_id: &str,
    decision: Decision,
    updated_input: Option<Value>,
    message: Option<String>,
) -> Result<(), RpcError> {
    let outcome = match decision {
        Decision::Allow | Decision::AllowAlways => PermissionOutcome::Allowed,
        Decision::Deny | Decision::Defer => PermissionOutcome::Denied,
    };
    if resolve(app, request_id, decision, updated_input, message, outcome) {
        Ok(())
    } else {
        Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no pending permission request {request_id}"),
        ))
    }
}

/// Answer one pending request. Returns false if it was not pending (already answered/expired).
fn resolve(
    app: &Arc<App>,
    request_id: &str,
    decision: Decision,
    updated_input: Option<Value>,
    message: Option<String>,
    outcome: PermissionOutcome,
) -> bool {
    let Some(p) = app.perms.lock().pending.remove(request_id) else {
        return false;
    };
    let allowed = matches!(decision, Decision::Allow | Decision::AllowAlways);
    let line = match decision {
        Decision::Allow | Decision::AllowAlways => {
            if decision == Decision::AllowAlways && !p.interactive {
                app.perms
                    .lock()
                    .always
                    .insert((p.req.project_id, p.req.tool_name.clone()));
            }
            allow_line(&p.cli_id, updated_input.unwrap_or(p.req.input.clone()))
        }
        Decision::Deny => deny_line(
            &p.cli_id,
            &message.unwrap_or("User denied in Clerse".into()),
        ),
        Decision::Defer => deny_line(&p.cli_id, "Deferred (not supported in v0)"),
    };
    let reason = match (outcome, decision) {
        (PermissionOutcome::TimedOut, _) => "timed out",
        (_, Decision::Allow) => "allowed",
        (_, Decision::AllowAlways) => "allowed always",
        (_, Decision::Deny) => "denied",
        (_, Decision::Defer) => "deferred",
    };
    let now = now_ms();
    // The turn hears first, so its node shows the outcome before the CLI's tool_result lands.
    notify_turn(&p.turn, p.req.tool_use_id.clone(), outcome, now);
    // Err means the process already exited; nothing left to tell it.
    let _ = p.stdin.send(line);
    app.emit(
        p.req.project_id,
        Event::PermissionResolved {
            request_id: request_id.into(),
            allowed,
            reason: reason.into(),
            tool_use_id: p.req.tool_use_id,
            outcome: Some(outcome),
            resolved_at: Some(now),
        },
    );
    true
}

fn notify_turn(
    turn: &UnboundedSender<PermUpdate>,
    tool_use_id: Option<String>,
    outcome: PermissionOutcome,
    resolved_at: i64,
) {
    if let Some(tool_use_id) = tool_use_id {
        // Err: the turn is over; its end-of-turn sweep already marked the tool cancelled.
        let _ = turn.send(PermUpdate {
            tool_use_id,
            outcome,
            resolved_at,
        });
    }
}

/// Turn over or cancelled: drop its pending requests (their stdin is closing) and tell clients.
pub fn cancel_node(app: &Arc<App>, node_id: NodeId, reason: &str) {
    let dropped: Vec<Pending> = {
        let mut inner = app.perms.lock();
        let ids: Vec<String> = inner
            .pending
            .iter()
            .filter(|(_, p)| p.req.node_id == node_id)
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter()
            .filter_map(|id| inner.pending.remove(id))
            .collect()
    };
    for p in dropped {
        app.emit(
            p.req.project_id,
            Event::PermissionResolved {
                request_id: p.req.request_id,
                allowed: false,
                reason: reason.into(),
                tool_use_id: p.req.tool_use_id,
                outcome: Some(PermissionOutcome::Cancelled),
                resolved_at: Some(now_ms()),
            },
        );
    }
}

pub fn allow_line(request_id: &str, updated_input: Value) -> String {
    control_response(json!({
        "subtype": "success",
        "request_id": request_id,
        "response": {"behavior": "allow", "updatedInput": updated_input},
    }))
}

pub(crate) fn deny_line(request_id: &str, message: &str) -> String {
    control_response(json!({
        "subtype": "success",
        "request_id": request_id,
        "response": {"behavior": "deny", "message": message},
    }))
}

/// Reply for control requests other than `can_use_tool`.
pub fn unsupported_line(request_id: &str) -> String {
    control_response(json!({
        "subtype": "error",
        "request_id": request_id,
        "error": "unsupported in clerse v0",
    }))
}

fn control_response(response: Value) -> String {
    let mut s = json!({"type": "control_response", "response": response}).to_string();
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_is_clamped_and_defaults() {
        assert_eq!(timeout_secs(None), 60.0);
        assert_eq!(timeout_secs(Some(json!("soon"))), 60.0);
        assert_eq!(timeout_secs(Some(json!(0))), 1.0);
        assert_eq!(timeout_secs(Some(json!(-5))), 1.0);
        assert_eq!(timeout_secs(Some(json!(30))), 30.0);
        assert_eq!(timeout_secs(Some(json!(1e12))), 86_400.0);
    }
}
