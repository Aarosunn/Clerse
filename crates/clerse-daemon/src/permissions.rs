//! Pending tool approvals: `claude` asks (`can_use_tool`), a client answers or the deadline denies.
//!
//! The answer is written to the asking process's stdin through the `stdin` channel stored with
//! each pending entry, so whoever resolves it (client, timer, turn end) needs no other handle.

use crate::App;
use crate::store::now_ms;
use clerse_protocol::{Decision, Event, NodeId, PermissionRequest, ProjectId, RpcError};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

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
    stdin: UnboundedSender<String>,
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

/// What the turn runner got from a `can_use_tool` control request.
pub struct Ask {
    pub request_id: String,
    pub tool_name: String,
    pub input: Value,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    /// The CLI's `requires_user_interaction` flag on the raw request.
    pub requires_user_interaction: bool,
}

/// An answer here is the user's input, not a policy: it must be asked every time.
fn is_interactive(ask: &Ask) -> bool {
    ask.requires_user_interaction || ask.tool_name == "AskUserQuestion"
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
    ask: Ask,
) {
    let interactive = is_interactive(&ask);
    let remembered = !interactive
        && app
            .perms
            .lock()
            .always
            .contains(&(project_id, ask.tool_name.clone()));
    if remembered {
        let _ = stdin.send(allow_line(&ask.request_id, ask.input));
        app.emit(
            project_id,
            Event::PermissionResolved {
                request_id: ask.request_id,
                allowed: true,
                reason: format!("{} is always allowed for this project", ask.tool_name),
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
    let req = PermissionRequest {
        request_id: ask.request_id.clone(),
        project_id,
        node_id,
        tool_name: ask.tool_name,
        input: ask.input,
        description: ask.description,
        decision_reason: ask.decision_reason,
        deadline_ms: now_ms() + (secs * 1000.0) as i64,
    };
    app.perms.lock().pending.insert(
        req.request_id.clone(),
        Pending {
            req: req.clone(),
            stdin,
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
            &ask.request_id,
            Decision::Deny,
            None,
            Some(msg.into()),
            "timed out",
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
    let reason = match decision {
        Decision::Allow => "allowed",
        Decision::AllowAlways => "allowed always",
        Decision::Deny => "denied",
        Decision::Defer => "deferred",
    };
    if resolve(app, request_id, decision, updated_input, message, reason) {
        Ok(())
    } else {
        Err(RpcError {
            code: "not_found".into(),
            message: format!("no pending permission request {request_id}"),
        })
    }
}

/// Answer one pending request. Returns false if it was not pending (already answered/expired).
fn resolve(
    app: &Arc<App>,
    request_id: &str,
    decision: Decision,
    updated_input: Option<Value>,
    message: Option<String>,
    reason: &str,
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
            allow_line(request_id, updated_input.unwrap_or(p.req.input.clone()))
        }
        Decision::Deny => deny_line(
            request_id,
            &message.unwrap_or("User denied in Clerse".into()),
        ),
        Decision::Defer => deny_line(request_id, "Deferred (not supported in v0)"),
    };
    // Err means the process already exited; nothing left to tell it.
    let _ = p.stdin.send(line);
    app.emit(
        p.req.project_id,
        Event::PermissionResolved {
            request_id: request_id.into(),
            allowed,
            reason: reason.into(),
        },
    );
    true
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

fn deny_line(request_id: &str, message: &str) -> String {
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
