//! Pending tool approvals: `claude` asks (`can_use_tool`), a client answers or the deadline denies.
//!
//! The answer is written to the asking process's stdin through the `stdin` channel stored with
//! each pending entry, so whoever resolves it (client, timer, turn end) needs no other handle.
//!
//! "Allow always" answers are rules in the store (`allow_rules`, ADR 0012), kept across restarts
//! until removed (`allow_rule.delete`); a request a rule covers is allowed here without asking.
//! When the deadline passes the request is denied; with `global/permission_on_timeout = stop`
//! the turn is also stopped, through the same path as `turn.cancel`.

use crate::App;
use crate::data::store::now_ms;
use clerse_protocol::{
    AgentId, Allow, AllowRule, AllowRuleId, DecidedPermission, Decision, Driver, ErrorCode, Event,
    Inbox, NodeId, PermissionMode, PermissionOutcome, PermissionRequest, ProjectId, RpcError,
    ToolKind,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

/// How often a pending request's timer reads the wall clock.
const CLOCK_CHECK: Duration = Duration::from_secs(1);

/// What the bridge tells the turn that owns the node, so the turn writes it onto the `ToolCall`
/// itself (the turn rewrites all of `content_json` on every save; the bridge must not write it).
#[derive(Debug, PartialEq)]
pub struct PermUpdate {
    pub tool_use_id: String,
    pub outcome: PermissionOutcome,
    pub resolved_at: i64,
    /// What the user wrote with a deny.
    pub message: Option<String>,
}

const DEFAULT_TIMEOUT_SECS: f64 = 60.0;

#[derive(Default)]
pub struct Permissions {
    inner: Mutex<Inner>,
    /// The last ask's number: ids are ours, since a CLI may number its requests per process.
    last_ask: AtomicU64,
    /// Held while a rule is changed and `allow_rules_updated` sent, so those events go out in
    /// the order the changes were stored. Taken before the store lock, never inside it.
    rule_changes: Mutex<()>,
}

#[derive(Default)]
struct Inner {
    pending: HashMap<String, Pending>,
}

struct Pending {
    req: PermissionRequest,
    /// The CLI's own id for the request: the one its process expects back on stdin.
    cli_id: String,
    stdin: UnboundedSender<String>,
    /// The owning turn's channel for `PermUpdate`s.
    turn: UnboundedSender<PermUpdate>,
}

impl Permissions {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn rule_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        self.rule_changes.lock().unwrap_or_else(|e| e.into_inner())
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
    /// The CLI that asks: a rule is for one CLI's tool.
    pub driver: Driver,
    /// The agent whose tool this is; `None`: the reply's own.
    pub agent_id: Option<AgentId>,
    /// The CLI's own id for the request.
    pub request_id: String,
    pub tool_use_id: Option<String>,
    pub tool_name: String,
    pub kind: ToolKind,
    pub input: Value,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    /// What the CLI takes for an answer. Less than `Always`: an answer here is the user's input,
    /// not a policy, so no rule answers it and none is made from it.
    pub allow: Allow,
    /// The permission mode of the turn that asks: shown, never a reason to answer for the user.
    pub mode: PermissionMode,
}

const MAX_TIMEOUT_SECS: f64 = 86_400.0;

/// The `permission_timeout_secs` setting clamped to [1, 86400]; missing or non-numeric → default.
fn timeout_secs(setting: Option<Value>) -> f64 {
    setting
        .and_then(|v| v.as_f64())
        .map_or(DEFAULT_TIMEOUT_SECS, |s| s.clamp(1.0, MAX_TIMEOUT_SECS))
}

/// What a timed-out request does besides being denied (`global/permission_on_timeout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnTimeout {
    /// "Deny and keep going": Claude is told no and carries on (the default).
    Continue,
    /// "Deny and stop": the turn stops too, until the user is back.
    Stop,
}

/// The setting key and its two values, checked by `settings.set`.
pub const ON_TIMEOUT_KEY: &str = "permission_on_timeout";
pub const ON_TIMEOUT_VALUES: [&str; 2] = ["continue", "stop"];

/// The `permission_on_timeout` setting; missing or anything but `"stop"` → [`OnTimeout::Continue`].
fn on_timeout(setting: Option<Value>) -> OnTimeout {
    match setting.as_ref().and_then(Value::as_str) {
        Some("stop") => OnTimeout::Stop,
        _ => OnTimeout::Continue,
    }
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
    // Ours, not the CLI's: each process numbers its requests on its own, so two live turns could
    // send the same id (`Pending` keeps the CLI's). Also on the auto-allowed path.
    let ask_no = app.perms.last_ask.fetch_add(1, Ordering::Relaxed) + 1;
    let public_id = format!("{node_id}:{ask_no}");
    let remembered = ask.allow == Allow::Always
        && app
            .store
            .is_always_allowed(project_id, ask.driver, &ask.tool_name)
            // A rule that cannot be read is not applied: the request asks.
            .unwrap_or_else(|e| {
                eprintln!("clerse-daemon: could not read the always-allowed tools: {e}");
                false
            });
    if remembered {
        let now = now_ms();
        let _ = stdin.send(allow_line(&ask.request_id, ask.input));
        notify_turn(
            &turn,
            ask.tool_use_id.clone(),
            PermissionOutcome::Allowed,
            now,
            None,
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
                message: None,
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
    let deadline_ms = asked + (secs * 1000.0) as i64;
    let req = PermissionRequest {
        request_id: public_id.clone(),
        project_id,
        node_id,
        driver: ask.driver,
        agent_id: ask.agent_id,
        tool_name: ask.tool_name,
        kind: ask.kind,
        allow: ask.allow,
        input: ask.input,
        tool_use_id: ask.tool_use_id,
        description: ask.description,
        decision_reason: ask.decision_reason,
        files: vec![],
        details: vec![],
        requested_at: Some(asked),
        deadline_ms,
        mode: ask.mode,
    };
    app.perms.lock().pending.insert(
        req.request_id.clone(),
        Pending {
            req: req.clone(),
            cli_id: ask.request_id.clone(),
            stdin,
            turn,
        },
    );
    app.emit(project_id, Event::ControlRequest(req));

    let timer_app = app.clone();
    app.spawn(async move {
        let open = || timer_app.perms.lock().pending.contains_key(&public_id);
        if wait_for_deadline(deadline_ms, now_ms, open).await {
            on_timeout_expired(&timer_app, node_id, &public_id);
        }
    });
}

/// Waits until `now` (the wall clock the deadline was set and is shown by) reaches `deadline_ms`;
/// false when the request is no longer `open` first. One long sleep would be late: tokio's clock
/// stands still while the computer sleeps, so the wall clock is read every [`CLOCK_CHECK`].
async fn wait_for_deadline(
    deadline_ms: i64,
    now: impl Fn() -> i64,
    open: impl Fn() -> bool,
) -> bool {
    while open() {
        let left = deadline_ms - now();
        if left <= 0 {
            return true;
        }
        tokio::time::sleep(CLOCK_CHECK.min(Duration::from_millis(left as u64))).await;
    }
    false
}

fn on_timeout_expired(app: &Arc<App>, node_id: NodeId, public_id: &str) {
    let setting = app.store.get_setting("global", ON_TIMEOUT_KEY);
    let stop = match on_timeout(setting.ok().flatten()) {
        OnTimeout::Stop => window_of(app, node_id),
        OnTimeout::Continue => None,
    };
    // Keep going: the CLI is told no and carries on. Stop: it is told nothing yet, so it is still
    // waiting (it cannot act, or finish the turn) when its turn is stopped below; if the window
    // cannot be found or no turn slot is notified, we fall back to sending the deny line so the
    // CLI is never left waiting. A no-op if a client already answered: then the turn is left alone.
    let msg = "Timed out waiting for approval in Clerse";
    let res = resolve(
        app,
        public_id,
        Decision::Deny,
        None,
        Some(msg.into()),
        PermissionOutcome::TimedOut,
        stop.is_none(),
    );
    // "Deny and stop": stop the turn the way `turn.cancel` does (the process is killed, the
    // reply ends `cancelled`, its tool row says `timed_out`). If no slot was notified, send the
    // withheld deny line so the CLI is never left waiting on its control request.
    if let (Some(head), Resolved::Withheld { stdin, line }) = (stop, res)
        && !app.cancel_turns(Some(head))
    {
        let _ = stdin.send(line);
    }
}

/// The window (head node) a request's turn runs in, for "Deny and stop".
fn window_of(app: &App, node_id: NodeId) -> Option<NodeId> {
    crate::features::mode::window_head(&app.store, node_id)
        .map_err(|e| {
            eprintln!(
                "clerse-daemon: a timed-out request cannot stop its turn ({node_id}): {}",
                e.message
            )
        })
        .ok()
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
        Decision::Deny => PermissionOutcome::Denied,
        Decision::Defer => PermissionOutcome::Deferred,
    };
    if outcome == PermissionOutcome::Allowed {
        let inner = app.perms.lock();
        let asked = inner.pending.get(request_id);
        if asked.is_some_and(|p| p.req.allow == Allow::No) {
            return Err(crate::drivers::claude::bad_request(
                "this request can only be denied: the CLI did not say clearly what it wants",
            ));
        }
    }
    match resolve(
        app,
        request_id,
        decision,
        updated_input,
        message,
        outcome,
        true,
    ) {
        Resolved::NotPending => Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no pending permission request {request_id}"),
        )),
        Resolved::Sent | Resolved::Withheld { .. } => Ok(()),
    }
}

/// Outcome of [`resolve`].
enum Resolved {
    /// Request was not pending (already answered or expired).
    NotPending,
    /// Answered and written to the asking CLI process.
    Sent,
    /// Answered without writing to the CLI yet (`tell_cli = false`); the caller cancels the turn,
    /// or sends `line` to `stdin` if no turn slot was notified.
    Withheld {
        stdin: UnboundedSender<String>,
        line: String,
    },
}

/// Answer one pending request.
/// `tell_cli`: write the answer to the asking process; false only when its turn is about to be
/// stopped, so the process never gets an answer to act on (the caller receives [`Resolved::Withheld`]
/// to send as a fallback if stopping finds no turn slot).
fn resolve(
    app: &Arc<App>,
    request_id: &str,
    decision: Decision,
    updated_input: Option<Value>,
    message: Option<String>,
    outcome: PermissionOutcome,
    tell_cli: bool,
) -> Resolved {
    let Some(p) = app.perms.lock().pending.remove(request_id) else {
        return Resolved::NotPending;
    };
    let allowed = matches!(decision, Decision::Allow | Decision::AllowAlways);
    let custom_deny = (decision == Decision::Deny)
        .then(|| {
            message
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .flatten();
    let line = match decision {
        Decision::Allow | Decision::AllowAlways => {
            // Stored before the allow goes out, so the turn's next request already finds it.
            // A request that takes no "always" is allowed this once.
            if decision == Decision::AllowAlways && p.req.allow == Allow::Always {
                remember(app, &p.req);
            }
            allow_line(&p.cli_id, updated_input.unwrap_or(p.req.input.clone()))
        }
        Decision::Deny => deny_line(
            &p.cli_id,
            match (&custom_deny, p.req.kind) {
                (Some(m), _) => m,
                (None, ToolKind::Question) => "The user declined to answer",
                (None, _) => "User denied in Clerse",
            },
        ),
        Decision::Defer => deny_line(&p.cli_id, "The user put this off: go on without it for now"),
    };
    let reason = match (outcome, decision) {
        (PermissionOutcome::TimedOut, _) => "timed out".to_owned(),
        (_, Decision::AllowAlways) if p.req.allow == Allow::Always => "allowed always".to_owned(),
        (_, Decision::Allow | Decision::AllowAlways) => "allowed".to_owned(),
        (_, Decision::Deny) => custom_deny.clone().unwrap_or_else(|| "denied".to_owned()),
        (_, Decision::Defer) => "deferred".to_owned(),
    };
    let now = now_ms();
    // The turn hears first, so its node shows the outcome before the CLI's tool_result lands.
    let message = custom_deny.filter(|_| outcome == PermissionOutcome::Denied);
    let tool = p.req.tool_use_id.clone();
    notify_turn(&p.turn, tool, outcome, now, message.clone());
    let out = if tell_cli {
        // Err means the process already exited; nothing left to tell it.
        let _ = p.stdin.send(line);
        Resolved::Sent
    } else {
        Resolved::Withheld {
            stdin: p.stdin,
            line,
        }
    };
    app.emit(
        p.req.project_id,
        Event::PermissionResolved {
            request_id: request_id.into(),
            allowed,
            reason,
            tool_use_id: p.req.tool_use_id,
            outcome: Some(outcome),
            resolved_at: Some(now),
            message,
        },
    );
    out
}

/// Store "allow always" for what `req` asked and tell every client, unless a rule already
/// covers it. A store error is logged: the answer itself (allow) still goes out.
fn remember(app: &App, req: &PermissionRequest) {
    let _order = app.perms.rule_changes();
    let tool = &req.tool_name;
    match app
        .store
        .add_allow_rule(req.project_id, req.driver, tool, req.kind, now_ms())
    {
        Ok(true) => rules_changed(app),
        Ok(false) => {}
        Err(e) => eprintln!("clerse-daemon: could not remember {tool} as always allowed: {e}"),
    }
}

/// Send every client the whole rule list (`allow_rules_updated`). Called with
/// [`Permissions::rule_changes`] held.
fn rules_changed(app: &App) {
    match app.store.allow_rules() {
        Ok(rules) => app.emit_to_all(Event::AllowRulesUpdated { rules }),
        Err(e) => eprintln!("clerse-daemon: could not list the always-allowed tools: {e}"),
    }
}

/// `allow_rule.list`.
pub fn allow_rules(app: &App) -> Result<Vec<AllowRule>, RpcError> {
    app.store
        .allow_rules()
        .map_err(crate::drivers::claude::internal)
}

/// `allow_rule.delete`: the tool asks again in that workspace.
pub fn delete_rule(app: &App, id: AllowRuleId) -> Result<(), RpcError> {
    let _order = app.perms.rule_changes();
    let removed = app
        .store
        .delete_allow_rule(id, now_ms())
        .map_err(crate::drivers::claude::internal)?;
    if !removed {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no always-allowed tool {id}"),
        ));
    }
    rules_changed(app);
    Ok(())
}

/// `allow_rule.restore`: undo [`delete_rule`].
pub fn restore_rule(app: &App, id: AllowRuleId) -> Result<(), RpcError> {
    let _order = app.perms.rule_changes();
    match app
        .store
        .restore_allow_rule(id)
        .map_err(crate::drivers::claude::internal)?
    {
        None => Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no always-allowed tool {id}"),
        )),
        Some(back) => {
            if back {
                rules_changed(app);
            }
            Ok(())
        }
    }
}

fn notify_turn(
    turn: &UnboundedSender<PermUpdate>,
    tool_use_id: Option<String>,
    outcome: PermissionOutcome,
    resolved_at: i64,
    message: Option<String>,
) {
    if let Some(tool_use_id) = tool_use_id {
        // Err: the turn is over; its end-of-turn sweep already marked the tool cancelled.
        let _ = turn.send(PermUpdate {
            tool_use_id,
            outcome,
            resolved_at,
            message,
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
                message: None,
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

    #[test]
    fn only_stop_stops_the_turn_on_a_timeout() {
        assert_eq!(on_timeout(None), OnTimeout::Continue);
        assert_eq!(on_timeout(Some(json!("continue"))), OnTimeout::Continue);
        assert_eq!(on_timeout(Some(json!("stop"))), OnTimeout::Stop);
        // Anything else (a value written around `settings.set`) keeps going: never a guess
        // that stops work.
        assert_eq!(on_timeout(Some(json!("STOP"))), OnTimeout::Continue);
        assert_eq!(on_timeout(Some(json!(true))), OnTimeout::Continue);
    }

    fn test_app() -> (tempfile::TempDir, Arc<App>, ProjectId, NodeId, NodeId) {
        use clerse_protocol::{NodeContent, NodeStatus, Role};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("perms.db")).unwrap();
        let proj = store.add_project("/p/demo", "demo").unwrap();
        let root = store
            .insert_node(
                proj.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent {
                    text: "hi".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let asst = store
            .insert_node(
                proj.id,
                Some(root.id),
                Role::Assistant,
                NodeStatus::Streaming,
                NodeContent::default(),
            )
            .unwrap();
        (dir, App::for_test(store), proj.id, root.id, asst.id)
    }

    /// The computer slept through the deadline: the wall clock is past it, tokio's is not.
    #[tokio::test]
    async fn a_deadline_passed_while_the_computer_slept_ends_the_wait() {
        use std::sync::atomic::{AtomicI64, Ordering};
        const HOUR: i64 = 3_600_000;
        let reads = AtomicI64::new(0);
        let clock = || reads.fetch_add(1, Ordering::Relaxed) * HOUR; // asleep after the first read
        let wait = wait_for_deadline(HOUR, clock, || true);
        assert!(tokio::time::timeout(CLOCK_CHECK * 5, wait).await.unwrap());
        assert!(!wait_for_deadline(HOUR, || 0, || false).await, "answered");
    }

    fn bash_ask(request_id: &str, mode: PermissionMode) -> Ask {
        Ask {
            driver: Driver::Claude,
            agent_id: None,
            request_id: request_id.into(),
            tool_use_id: Some(format!("tu_{request_id}")),
            tool_name: "Bash".into(),
            kind: ToolKind::Command,
            input: json!({"command": "ls"}),
            description: None,
            decision_reason: None,
            allow: Allow::Always,
            mode,
        }
    }

    #[tokio::test]
    async fn deny_and_stop_sends_deny_line_when_no_turn_slot_is_notified() {
        let (_dir, app, pid, root, asst) = test_app();
        app.store
            .set_setting("global", ON_TIMEOUT_KEY, &json!("stop"))
            .unwrap();
        app.store
            .set_setting("global", "permission_timeout_secs", &json!(60))
            .unwrap();

        // With an active turn slot for `root`, "Deny and stop" wakes the slot and sends nothing
        // to the CLI stdin (the turn task cancels and kills the CLI).
        let slot = app.claim_turn(Some(root), 2).unwrap();
        let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::unbounded_channel();
        let (turn_tx, mut turn_rx) = tokio::sync::mpsc::unbounded_channel();
        on_request(
            &app,
            pid,
            asst,
            stdin_tx,
            turn_tx,
            bash_ask("r1", PermissionMode::Auto),
        );
        let pub1 = app.perms.pending()[0].request_id.clone();
        on_timeout_expired(&app, asst, &pub1);
        tokio::time::timeout(Duration::from_millis(100), slot.cancel.notified())
            .await
            .expect("turn slot must be notified");
        assert!(
            stdin_rx.try_recv().is_err(),
            "CLI must not get an answer when its turn slot was notified"
        );
        assert_eq!(
            turn_rx.try_recv().unwrap().outcome,
            PermissionOutcome::TimedOut
        );
        drop(slot);

        // Without a matching turn slot (e.g. slot already released or key mismatch), "Deny and
        // stop" must fall back to sending the deny line so the CLI is never left waiting.
        let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::unbounded_channel();
        let (turn_tx, mut turn_rx) = tokio::sync::mpsc::unbounded_channel();
        on_request(
            &app,
            pid,
            asst,
            stdin_tx,
            turn_tx,
            bash_ask("r2", PermissionMode::Auto),
        );
        let pub2 = app.perms.pending()[0].request_id.clone();
        on_timeout_expired(&app, asst, &pub2);
        let line = stdin_rx
            .try_recv()
            .expect("CLI must receive fallback deny line when no turn slot was notified");
        assert!(line.contains("\"behavior\":\"deny\""), "{line}");
        assert!(
            line.contains("Timed out waiting for approval in Clerse"),
            "{line}"
        );
        assert_eq!(
            turn_rx.try_recv().unwrap().outcome,
            PermissionOutcome::TimedOut
        );
    }

    /// In either mode a `control_request` the CLI sends goes through the permission bridge, never
    /// answered by the daemon for the user.
    #[tokio::test]
    async fn auto_and_bypass_control_requests_go_through_the_bridge() {
        let (_dir, app, pid, _root, asst) = test_app();
        for (req_id, mode) in [
            ("auto1", PermissionMode::Auto),
            ("byp1", PermissionMode::Bypass),
        ] {
            let mut rx = app.events.subscribe();
            let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::unbounded_channel();
            let (turn_tx, mut turn_rx) = tokio::sync::mpsc::unbounded_channel();
            on_request(&app, pid, asst, stdin_tx, turn_tx, bash_ask(req_id, mode));

            assert!(
                stdin_rx.try_recv().is_err(),
                "{mode:?}: daemon must never auto-answer a control_request"
            );
            let pending = app.perms.pending();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].mode, mode);

            let (_, ev) = rx.try_recv().expect("ControlRequest event emitted");
            match &*ev {
                Event::ControlRequest(req) => {
                    assert_eq!(req.mode, mode);
                    assert_eq!(req.tool_name, "Bash");
                }
                other => panic!("expected ControlRequest, got {other:?}"),
            }

            let pub_id = pending[0].request_id.clone();
            respond(&app, &pub_id, Decision::Deny, None, None).unwrap();
            let line = stdin_rx
                .try_recv()
                .expect("user decision reaches CLI stdin");
            assert!(line.contains("\"behavior\":\"deny\""), "{line}");
            assert_eq!(
                turn_rx.try_recv().unwrap().outcome,
                PermissionOutcome::Denied
            );
            assert!(app.perms.pending().is_empty());
        }
    }

    /// The daemon holds the line itself: a client that offers more than the request takes is
    /// refused, and the request keeps waiting.
    #[tokio::test]
    async fn an_answer_is_never_more_than_the_request_takes() {
        let (_dir, app, pid, _root, asst) = test_app();
        for (allow, always, said) in [
            (Allow::No, false, "denied"),
            (Allow::Once, false, "allowed"),
            (Allow::Always, true, "allowed always"),
        ] {
            let mut events = app.events.subscribe();
            let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::unbounded_channel();
            let (turn_tx, _turn_rx) = tokio::sync::mpsc::unbounded_channel();
            let ask = Ask {
                allow,
                ..bash_ask("r", PermissionMode::Auto)
            };
            on_request(&app, pid, asst, stdin_tx, turn_tx, ask);
            let id = app.perms.pending()[0].request_id.clone();
            let answer = respond(&app, &id, Decision::AllowAlways, None, None);
            if allow == Allow::No {
                assert_eq!(answer.unwrap_err().code, ErrorCode::BadRequest);
                assert!(stdin_rx.try_recv().is_err(), "nothing went to the CLI");
                assert_eq!(app.perms.pending().len(), 1);
                respond(&app, &id, Decision::Deny, None, None).unwrap();
                assert!(stdin_rx.try_recv().unwrap().contains("deny"));
            } else {
                answer.unwrap();
                assert!(stdin_rx.try_recv().unwrap().contains("allow"));
            }
            let rule = (app.store.is_always_allowed(pid, Driver::Claude, "Bash")).unwrap();
            assert_eq!(rule, always, "{allow:?}");
            let reason = loop {
                if let Event::PermissionResolved { reason, .. } = &*events.try_recv().unwrap().1 {
                    break reason.clone();
                }
            };
            assert_eq!(reason, said, "{allow:?}");
        }
    }
}
