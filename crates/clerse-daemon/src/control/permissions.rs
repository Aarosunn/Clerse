//! Pending tool approvals: a CLI asks, a client answers or the deadline denies.
//!
//! What was decided goes to the turn that asked, as a [`Decided`]: the turn writes the outcome on its
//! node and hands the [`Verdict`] to its session. Only this module can make a verdict, so nothing
//! else in the daemon can say yes to a CLI.
//!
//! "Allow always" answers are rules in the store (`allow_rules`, ADR 0012), kept across restarts
//! until removed (`allow_rule.delete`); a request a rule covers is allowed here without asking.
//! When the deadline passes the request is denied; with `global/permission_on_timeout = stop`
//! the turn is also stopped, through the same path as `turn.cancel`.

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::event::AskId;
use crate::errors::{bad_request, internal};
use clerse_protocol::{
    AgentId, Allow, AllowRule, AllowRuleId, DecidedPermission, Decision, Driver, ErrorCode, Event,
    FilePatch, Inbox, NodeId, PermissionMode, PermissionOutcome, PermissionRequest, ProjectId,
    RpcError, ToolKind,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::error::SendError;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// How often a pending request's timer reads the wall clock.
const CLOCK_CHECK: Duration = Duration::from_secs(1);

/// Requests of one session that may wait for the user at once: each is a card and a timer. More than
/// a user can read, and more than many agents at work have together.
const MAX_OPEN: usize = 100;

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

/// The answer to one ask. No `Clone`, private fields and no constructor: only this module makes one,
/// from what the user (or their rule, or the deadline) said.
#[derive(Debug)]
pub(crate) struct Verdict {
    ask: AskId,
    say: Say,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Say {
    /// This once. `input`: what the tool gets instead of its own (a question's answers).
    Allow {
        input: Option<Value>,
    },
    Deny(No),
}

/// How it was denied. Each driver has its own words for its CLI.
#[derive(Debug, PartialEq)]
pub(crate) enum No {
    /// Without a word.
    Plain,
    /// A question that the user did not answer.
    Unanswered,
    /// With the user's own words.
    Because(String),
    PutOff,
    /// Nobody answered before the deadline.
    TimedOut,
    /// Not asked: [`MAX_OPEN`] others wait.
    TooMany,
}

impl Verdict {
    pub(crate) fn ask(&self) -> AskId {
        self.ask
    }

    pub(crate) fn is_yes(&self) -> bool {
        matches!(self.say, Say::Allow { .. })
    }

    pub(crate) fn into_say(self) -> Say {
        self.say
    }

    #[cfg(test)]
    pub(crate) fn for_test(ask: AskId, say: Say) -> Self {
        Self { ask, say }
    }
}

/// What the bridge tells the turn that asked, in one message so that the order is fixed: first the
/// outcome goes on the node, then the verdict to the CLI, whose tool result comes after both.
#[derive(Debug)]
pub(crate) struct Decided {
    /// `None`: the ask was about no tool call, or its outcome was told before.
    pub update: Option<PermUpdate>,
    /// `None`: the turn is about to be stopped, and the CLI must not go on until then.
    pub verdict: Option<Verdict>,
    /// See [`Ask::outlives`].
    pub outlives: bool,
}

/// The requests of one session, and the way back for their answers. It goes with the session;
/// dropped, nothing it asked is open any more.
pub(crate) struct Asks {
    app: Arc<App>,
    tx: UnboundedSender<Decided>,
    rx: UnboundedReceiver<Decided>,
    /// All of them, answered or not: a yes can turn out later not to have been said.
    asked: HashMap<AskId, Asked>,
}

/// What a request was about.
#[derive(Clone)]
struct Asked {
    project_id: ProjectId,
    /// The reply it was asked in. Its answer can come when another one runs.
    node_id: NodeId,
    tool_use_id: Option<String>,
}

/// Why a request ends with its session.
const ENDED: &str = "its process has ended";

impl Asks {
    pub(crate) fn new(app: &Arc<App>) -> Self {
        let (tx, rx) = unbounded_channel();
        Self {
            app: app.clone(),
            tx,
            rx,
            asked: HashMap::new(),
        }
    }

    pub(crate) fn ask(&mut self, project_id: ProjectId, node_id: NodeId, ask: Ask) {
        let asked = Asked {
            project_id,
            node_id,
            tool_use_id: ask.tool_use_id.clone(),
        };
        self.asked.insert(ask.id, asked);
        on_request(&self.app, project_id, node_id, self.tx.clone(), ask);
    }

    /// What was decided next. Cancel safe; never `None`.
    pub(crate) async fn decided(&mut self) -> Option<Decided> {
        self.rx.recv().await
    }

    /// The turn is over: what was decided for its calls and not taken yet. There is no turn any more
    /// to say a yes in. Its open requests are dropped, `why` says it to the clients. Those of agents
    /// that work on stay, decided or not.
    pub(crate) fn turn_over(&mut self, why: &str) -> Vec<PermUpdate> {
        self.drop_open(why, |p| !p.outlives);
        let decided: Vec<_> = std::iter::from_fn(|| self.rx.try_recv().ok()).collect();
        let (stay, over): (Vec<_>, _) = decided.into_iter().partition(|d| d.outlives);
        for d in stay {
            let _ = self.tx.send(d); // to whoever has the session then
        }
        let mut updates = vec![];
        for d in over {
            updates.extend(d.update);
            if let Some(yes) = d.verdict.filter(Verdict::is_yes) {
                let late = self.yes_not_said(yes.ask, false, "the turn was over");
                updates.extend(late.map(|(_, update)| update));
            }
        }
        updates
    }

    /// The CLI never heard the yes to `ask`, which was told as allowed: says to the clients, and to
    /// the list of what was decided, what came of it instead. `told_no`: the CLI heard a no; else it
    /// heard nothing. Returns the same for the call the ask was about, with the reply it was asked
    /// in; not if that call was asked about again since: then it already says how that stands.
    pub(crate) fn yes_not_said(
        &self,
        ask: AskId,
        told_no: bool,
        why: &str,
    ) -> Option<(NodeId, PermUpdate)> {
        let asked = self.asked.get(&ask)?;
        eprintln!(
            "clerse-daemon: warn: node {}: a yes was not said: {why}",
            asked.node_id
        );
        let outcome = match told_no {
            true => PermissionOutcome::Denied,
            false => PermissionOutcome::Cancelled,
        };
        let update = not_said(&self.app, ask, asked, outcome, why)?;
        let again = (self.asked.iter())
            .any(|(other, a)| *other > ask && a.tool_use_id.as_ref() == Some(&update.tool_use_id));
        (!again).then_some((asked.node_id, update))
    }

    fn drop_open(&self, why: &str, which: impl Fn(&Pending) -> bool) {
        let dropped: Vec<_> = (self.app.perms.lock().pending)
            .extract_if(|_, p| p.turn.same_channel(&self.tx) && which(p))
            .collect();
        for (_, p) in dropped {
            tell_cancelled(&self.app, p.req, why);
        }
    }
}

impl Drop for Asks {
    fn drop(&mut self) {
        self.drop_open(ENDED, |_| true);
        self.rx.close(); // from here on `resolve` sees that nobody hears it
        while let Ok(decided) = self.rx.try_recv() {
            if let Some(yes) = decided.verdict.filter(Verdict::is_yes) {
                // The call was marked with the session's end.
                let _ = self.yes_not_said(yes.ask, false, ENDED);
            }
        }
    }
}

const DEFAULT_TIMEOUT_SECS: f64 = 60.0;

#[derive(Default)]
pub struct Permissions {
    inner: Mutex<Inner>,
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
    ask: AskId,
    /// The reply that asked; `req` names the one it shows at ([`Ask::started_by`]).
    node_id: NodeId,
    /// The session that asked.
    turn: UnboundedSender<Decided>,
    outlives: bool,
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
        .map_err(internal)?;
    // Newest first: of two answers to one request the later one holds ([`Asks::yes_not_said`]).
    let mut seen = HashSet::new();
    let decided = rows
        .into_iter()
        .filter_map(|(q, r)| {
            let Ok(Event::ControlRequest(request)) = serde_json::from_str(&q) else {
                return None;
            };
            if !seen.insert(request.request_id.clone()) {
                return None;
            }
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

/// What a CLI asks, with what the turn knows about it.
pub(crate) struct Ask {
    pub id: AskId,
    /// The CLI that asks: a rule is for one CLI's tool.
    pub driver: Driver,
    /// The agent whose tool this is; `None`: the reply's own.
    pub agent_id: Option<AgentId>,
    /// The reply that asks is an agent's own, which is in no window of a chat: clients show the request
    /// at this one, that started the agent.
    pub started_by: Option<NodeId>,
    pub tool_use_id: Option<String>,
    pub tool_name: String,
    pub kind: ToolKind,
    pub input: Value,
    /// As in [`PermissionRequest`].
    pub files: Vec<FilePatch>,
    pub details: Vec<String>,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    /// What the CLI takes for an answer. Less than `Always`: an answer here is the user's input,
    /// not a policy, so no rule answers it and none is made from it.
    pub allow: Allow,
    /// The permission mode of the turn that asks: shown, never a reason to answer for the user.
    pub mode: PermissionMode,
    /// It is an agent's in the background: the end of the turn changes nothing.
    pub outlives: bool,
}

impl Ask {
    /// `agent`: whose tool it is, and whether that one works on after the turn.
    pub(crate) fn new(
        a: crate::drivers::event::Ask,
        driver: Driver,
        mode: PermissionMode,
        agent: Option<(AgentId, bool)>,
    ) -> Self {
        Self {
            id: a.id,
            driver,
            agent_id: agent.map(|(id, _)| id),
            started_by: None,
            tool_use_id: a.tool_id,
            tool_name: a.tool,
            kind: a.kind,
            input: a.input,
            files: a.files,
            details: a.details,
            description: a.description,
            decision_reason: a.reason,
            allow: a.allow,
            mode,
            outlives: agent.is_some_and(|(_, works_on)| works_on),
        }
    }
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

/// The request's id for clients.
fn public_id(node_id: NodeId, ask: AskId) -> String {
    format!("{node_id}:{ask}")
}

/// Auto-allow if remembered, else park the request, tell clients, and arm the deadline.
pub(crate) fn on_request(
    app: &Arc<App>,
    project_id: ProjectId,
    node_id: NodeId,
    turn: UnboundedSender<Decided>,
    ask: Ask,
) {
    let public_id = public_id(node_id, ask.id);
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
        let verdict = Verdict {
            ask: ask.id,
            say: Say::Allow { input: None },
        };
        let update = (ask.tool_use_id.clone()).map(|tool_use_id| PermUpdate {
            tool_use_id,
            outcome: PermissionOutcome::Allowed,
            resolved_at: now,
            message: None,
        });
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
        let _ = turn.send(Decided {
            update,
            verdict: Some(verdict),
            outlives: ask.outlives,
        });
        return;
    }

    let of_this = |p: &&Pending| p.turn.same_channel(&turn);
    if app.perms.lock().pending.values().filter(of_this).count() >= MAX_OPEN {
        return refuse(app, project_id, public_id, &turn, ask);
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
        node_id: ask.started_by.unwrap_or(node_id),
        driver: ask.driver,
        agent_id: ask.agent_id,
        tool_name: ask.tool_name,
        kind: ask.kind,
        allow: ask.allow,
        input: ask.input,
        tool_use_id: ask.tool_use_id,
        description: ask.description,
        decision_reason: ask.decision_reason,
        files: ask.files,
        details: ask.details,
        requested_at: Some(asked),
        deadline_ms,
        mode: ask.mode,
    };
    app.perms.lock().pending.insert(
        req.request_id.clone(),
        Pending {
            req: req.clone(),
            ask: ask.id,
            node_id,
            turn,
            outlives: ask.outlives,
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

/// No to a request that gets no card: too many of its session wait.
fn refuse(
    app: &App,
    project_id: ProjectId,
    request_id: String,
    turn: &UnboundedSender<Decided>,
    ask: Ask,
) {
    let now = now_ms();
    let outcome = PermissionOutcome::Denied;
    let update = (ask.tool_use_id.clone()).map(|tool_use_id| PermUpdate {
        tool_use_id,
        outcome,
        resolved_at: now,
        message: None,
    });
    app.emit(
        project_id,
        Event::PermissionResolved {
            request_id,
            allowed: false,
            reason: format!("{MAX_OPEN} requests of this chat already wait"),
            tool_use_id: ask.tool_use_id,
            outcome: Some(outcome),
            resolved_at: Some(now),
            message: None,
        },
    );
    let verdict = Verdict {
        ask: ask.id,
        say: Say::Deny(No::TooMany),
    };
    let _ = turn.send(Decided {
        update,
        verdict: Some(verdict),
        outlives: ask.outlives,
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
    // cannot be found or no turn slot is notified, we fall back to telling it no, so the CLI is
    // never left waiting. A no-op if a client already answered: then the turn is left alone.
    let res = resolve(
        app,
        public_id,
        Decision::Deny,
        None,
        None,
        PermissionOutcome::TimedOut,
        stop.is_none(),
    );
    // "Deny and stop": stop the turn the way `turn.cancel` does (the process is killed, the
    // reply ends `cancelled`, its tool row says `timed_out`). If no slot was notified, pass on the
    // withheld no, so the CLI is never left waiting on its request.
    if let (Some(head), Resolved::Withheld { turn, verdict }) = (stop, res)
        && !app.cancel_turns(Some(head))
    {
        let _ = turn.send(Decided {
            update: None,
            verdict: Some(verdict),
            outlives: true, // no turn runs: whoever has the session says it
        });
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
            return Err(bad_request(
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
    /// Answered, and the turn has it.
    Sent,
    /// Answered, but the CLI is not told yet (`tell_cli = false`); the caller cancels the turn, or
    /// sends `verdict` to `turn` if no turn slot was notified.
    Withheld {
        turn: UnboundedSender<Decided>,
        verdict: Verdict,
    },
}

/// Answer one pending request.
/// `tell_cli`: the asking process gets the answer; false only when its turn is about to be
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
    let say = match decision {
        Decision::Allow | Decision::AllowAlways => {
            // Stored before the allow goes out, so the turn's next request already finds it.
            // A request that takes no "always" is allowed this once.
            if decision == Decision::AllowAlways && p.req.allow == Allow::Always {
                remember(app, &p.req);
            }
            Say::Allow {
                input: updated_input,
            }
        }
        Decision::Deny => Say::Deny(match (&custom_deny, p.req.kind) {
            _ if outcome == PermissionOutcome::TimedOut => No::TimedOut,
            (Some(words), _) => No::Because(words.clone()),
            (None, ToolKind::Question) => No::Unanswered,
            (None, _) => No::Plain,
        }),
        Decision::Defer => Say::Deny(No::PutOff),
    };
    let verdict = Verdict { ask: p.ask, say };
    let reason = match (outcome, decision) {
        (PermissionOutcome::TimedOut, _) => "timed out".to_owned(),
        (_, Decision::AllowAlways) if p.req.allow == Allow::Always => "allowed always".to_owned(),
        (_, Decision::Allow | Decision::AllowAlways) => "allowed".to_owned(),
        (_, Decision::Deny) => custom_deny.clone().unwrap_or_else(|| "denied".to_owned()),
        (_, Decision::Defer) => "deferred".to_owned(),
    };
    let now = now_ms();
    let message = custom_deny.filter(|_| outcome == PermissionOutcome::Denied);
    let update = (p.req.tool_use_id.clone()).map(|tool_use_id| PermUpdate {
        tool_use_id,
        outcome,
        resolved_at: now,
        message: message.clone(),
    });
    let (verdict, withheld) = if tell_cli {
        (Some(verdict), None)
    } else {
        (None, Some(verdict))
    };
    // Before the session hears it: if the CLI cannot be told, that is said after this
    // ([`Asks::yes_not_said`]), and the last one holds.
    app.emit(
        p.req.project_id,
        Event::PermissionResolved {
            request_id: request_id.into(),
            allowed,
            reason,
            tool_use_id: p.req.tool_use_id.clone(),
            outcome: Some(outcome),
            resolved_at: Some(now),
            message,
        },
    );
    let decided = Decided {
        update,
        verdict,
        outlives: p.outlives,
    };
    if let Err(SendError(lost)) = p.turn.send(decided)
        && lost.verdict.is_some_and(|v| v.is_yes())
    {
        // The session is over, and has marked the call itself.
        let asked = Asked {
            project_id: p.req.project_id,
            node_id: p.node_id,
            tool_use_id: p.req.tool_use_id,
        };
        let _ = not_said(app, p.ask, &asked, PermissionOutcome::Cancelled, ENDED);
    }
    match withheld {
        None => Resolved::Sent,
        Some(verdict) => Resolved::Withheld {
            turn: p.turn,
            verdict,
        },
    }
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
    app.store.allow_rules().map_err(internal)
}

/// `allow_rule.delete`: the tool asks again in that workspace.
pub fn delete_rule(app: &App, id: AllowRuleId) -> Result<(), RpcError> {
    let _order = app.perms.rule_changes();
    let removed = app
        .store
        .delete_allow_rule(id, now_ms())
        .map_err(internal)?;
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
    match app.store.restore_allow_rule(id).map_err(internal)? {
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

/// The CLI takes no answer to `ask` any more: drop the request and tell the turn and the clients.
/// Nothing happens if it was answered.
pub(crate) fn withdraw(app: &App, ask: AskId) {
    let mut open = app.perms.lock();
    let found = open.pending.extract_if(|_, p| p.ask == ask).next();
    drop(open);
    let Some((_, p)) = found else {
        return;
    };
    let update = (p.req.tool_use_id.clone()).map(|tool_use_id| PermUpdate {
        tool_use_id,
        outcome: PermissionOutcome::Cancelled,
        resolved_at: now_ms(),
        message: None,
    });
    // Err: the turn is over, and has marked the call itself.
    let _ = p.turn.send(Decided {
        update,
        verdict: None,
        outlives: p.outlives,
    });
    tell_cancelled(app, p.req, "no longer asked");
}

/// Says that the yes to `ask` came to `outcome` instead. Returns the same for the call it was about.
fn not_said(
    app: &App,
    ask: AskId,
    asked: &Asked,
    outcome: PermissionOutcome,
    why: &str,
) -> Option<PermUpdate> {
    let now = now_ms();
    app.emit(
        asked.project_id,
        Event::PermissionResolved {
            request_id: public_id(asked.node_id, ask),
            allowed: false,
            reason: why.into(),
            tool_use_id: asked.tool_use_id.clone(),
            outcome: Some(outcome),
            resolved_at: Some(now),
            message: None,
        },
    );
    (asked.tool_use_id.clone()).map(|tool_use_id| PermUpdate {
        tool_use_id,
        outcome,
        resolved_at: now,
        message: None,
    })
}

fn tell_cancelled(app: &App, req: PermissionRequest, reason: &str) {
    app.emit(
        req.project_id,
        Event::PermissionResolved {
            request_id: req.request_id,
            allowed: false,
            reason: reason.into(),
            tool_use_id: req.tool_use_id,
            outcome: Some(PermissionOutcome::Cancelled),
            resolved_at: Some(now_ms()),
            message: None,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    /// What the turn gets next: the outcome for its node, and the line Claude would read.
    fn next(turn: &mut UnboundedReceiver<Decided>) -> (Option<PermUpdate>, Option<String>) {
        let decided = turn.try_recv().expect("the turn is told");
        let line = |v| crate::drivers::claude::answer_line("r", json!({}), v);
        let line = decided.verdict.map(|v| line(v).as_str().to_owned());
        (decided.update, line)
    }

    fn bash_ask(request_id: &str, mode: PermissionMode) -> Ask {
        Ask {
            id: AskId::next(),
            driver: Driver::Claude,
            agent_id: None,
            started_by: None,
            tool_use_id: Some(format!("tu_{request_id}")),
            tool_name: "Bash".into(),
            kind: ToolKind::Command,
            input: json!({"command": "ls"}),
            files: vec![],
            details: vec![],
            description: None,
            decision_reason: None,
            allow: Allow::Always,
            mode,
            outlives: false,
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
        let (turn_tx, mut turn_rx) = unbounded_channel();
        on_request(
            &app,
            pid,
            asst,
            turn_tx,
            bash_ask("r1", PermissionMode::Auto),
        );
        let pub1 = app.perms.pending()[0].request_id.clone();
        on_timeout_expired(&app, asst, &pub1);
        tokio::time::timeout(Duration::from_millis(100), slot.cancel.notified())
            .await
            .expect("turn slot must be notified");
        let (update, line) = next(&mut turn_rx);
        assert!(
            line.is_none() && turn_rx.try_recv().is_err(),
            "CLI must not get an answer when its turn slot was notified"
        );
        assert_eq!(update.unwrap().outcome, PermissionOutcome::TimedOut);
        drop(slot);

        // Without a matching turn slot (e.g. slot already released or key mismatch), "Deny and
        // stop" must fall back to sending the deny line so the CLI is never left waiting.
        let (turn_tx, mut turn_rx) = unbounded_channel();
        on_request(
            &app,
            pid,
            asst,
            turn_tx,
            bash_ask("r2", PermissionMode::Auto),
        );
        let pub2 = app.perms.pending()[0].request_id.clone();
        on_timeout_expired(&app, asst, &pub2);
        let (update, line) = next(&mut turn_rx);
        assert!(line.is_none(), "the outcome comes first");
        assert_eq!(update.unwrap().outcome, PermissionOutcome::TimedOut);
        let (_, line) = next(&mut turn_rx);
        let line = line.expect("CLI must receive the fallback deny when no slot was notified");
        assert!(line.contains("\"behavior\":\"deny\""), "{line}");
        assert!(
            line.contains("Timed out waiting for approval in Clerse"),
            "{line}"
        );
    }

    #[tokio::test]
    async fn a_flood_of_requests_is_refused_past_a_limit() {
        let (_dir, app, pid, _root, asst) = test_app();
        let (tx, mut turn) = unbounded_channel();
        let ask = |n: usize| bash_ask(&n.to_string(), PermissionMode::Auto);
        for n in 0..10_000 {
            on_request(&app, pid, asst, tx.clone(), ask(n));
        }
        assert_eq!(app.perms.pending().len(), MAX_OPEN);
        let mut refused = 0;
        while let Ok(decided) = turn.try_recv() {
            assert_eq!(decided.update.unwrap().outcome, PermissionOutcome::Denied);
            let say = decided.verdict.unwrap().into_say();
            assert_eq!(say, Say::Deny(No::TooMany));
            refused += 1;
        }
        assert_eq!(refused, 10_000 - MAX_OPEN);

        // Another chat is not held up, and a place that is free again is used.
        let first = app.perms.pending()[0].request_id.clone();
        let (other, _turn) = unbounded_channel();
        on_request(&app, pid, asst, other, ask(10_000));
        assert_eq!(app.perms.pending().len(), MAX_OPEN + 1);
        respond(&app, &first, Decision::Deny, None, None).unwrap();
        on_request(&app, pid, asst, tx, ask(10_001));
        assert_eq!(app.perms.pending().len(), MAX_OPEN + 1);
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
            let (turn_tx, mut turn_rx) = unbounded_channel();
            on_request(&app, pid, asst, turn_tx, bash_ask(req_id, mode));

            assert!(
                turn_rx.try_recv().is_err(),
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
            let (update, line) = next(&mut turn_rx);
            let line = line.expect("user decision reaches the CLI");
            assert!(line.contains("\"behavior\":\"deny\""), "{line}");
            assert_eq!(update.unwrap().outcome, PermissionOutcome::Denied);
            assert!(app.perms.pending().is_empty());
        }
    }

    #[tokio::test]
    async fn an_ask_the_cli_takes_back_leaves_no_card_and_gets_no_answer() {
        let (_dir, app, pid, _root, asst) = test_app();
        let mut events = app.events.subscribe();
        let (turn_tx, mut turn_rx) = unbounded_channel();
        let ask = bash_ask("r", PermissionMode::Auto);
        let id = ask.id;
        on_request(&app, pid, asst, turn_tx, ask);
        withdraw(&app, AskId::next());
        assert_eq!(app.perms.pending().len(), 1, "another request");
        let public = app.perms.pending()[0].request_id.clone();
        withdraw(&app, id);
        assert!(app.perms.pending().is_empty());
        let (update, line) = next(&mut turn_rx);
        assert_eq!(update.unwrap().outcome, PermissionOutcome::Cancelled);
        assert_eq!(line, None);
        let told = std::iter::from_fn(|| events.try_recv().ok()).any(|(_, e)| {
            matches!(&*e, Event::PermissionResolved { allowed: false, outcome, .. }
                if *outcome == Some(PermissionOutcome::Cancelled))
        });
        assert!(told, "every client drops the card");
        // A late click, and saying it again, do nothing.
        let late = respond(&app, &public, Decision::Allow, None, None);
        assert_eq!(late.unwrap_err().code, ErrorCode::NotFound);
        withdraw(&app, id);
        assert!(turn_rx.try_recv().is_err());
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
            let (turn_tx, mut turn_rx) = unbounded_channel();
            let ask = Ask {
                allow,
                ..bash_ask("r", PermissionMode::Auto)
            };
            on_request(&app, pid, asst, turn_tx, ask);
            let id = app.perms.pending()[0].request_id.clone();
            let answer = respond(&app, &id, Decision::AllowAlways, None, None);
            if allow == Allow::No {
                assert_eq!(answer.unwrap_err().code, ErrorCode::BadRequest);
                assert!(turn_rx.try_recv().is_err(), "nothing went to the CLI");
                assert_eq!(app.perms.pending().len(), 1);
                respond(&app, &id, Decision::Deny, None, None).unwrap();
                assert!(next(&mut turn_rx).1.unwrap().contains("deny"));
            } else {
                answer.unwrap();
                assert!(next(&mut turn_rx).1.unwrap().contains("allow"));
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

    /// The whole way from a decision to what Claude reads: a yes is for this one call.
    #[test]
    fn a_verdict_is_one_line_for_one_request() {
        let read = |say| -> Value {
            let ask = AskId::next();
            let verdict = Verdict { ask, say };
            assert_eq!(verdict.ask(), ask);
            let line = crate::drivers::claude::answer_line("r7", json!({"command": "ls"}), verdict);
            assert!(line.as_str().ends_with('\n') && line.as_str().lines().count() == 1);
            serde_json::from_str(line.as_str()).unwrap()
        };
        let answer = |response: Value| {
            json!({"type": "control_response", "response": {
                "subtype": "success", "request_id": "r7", "response": response}})
        };
        assert_eq!(
            read(Say::Allow { input: None }),
            answer(json!({"behavior": "allow", "updatedInput": {"command": "ls"}}))
        );
        let input = json!({"answers": {"Which?": "Blue"}});
        assert_eq!(
            read(Say::Allow {
                input: Some(input.clone())
            }),
            answer(json!({"behavior": "allow", "updatedInput": input}))
        );
        for (no, message) in [
            (No::Plain, "User denied in Clerse"),
            (No::Unanswered, "The user declined to answer"),
            (No::Because("not\nnow".into()), "not\nnow"),
            (
                No::PutOff,
                "The user put this off: go on without it for now",
            ),
            (No::TimedOut, "Timed out waiting for approval in Clerse"),
        ] {
            assert_eq!(
                read(Say::Deny(no)),
                answer(json!({"behavior": "deny", "message": message}))
            );
        }
    }

    /// A background agent asks: the end of the turn closes the reply's own requests only, and an
    /// answer that crosses with it is not lost.
    #[tokio::test]
    async fn an_agents_request_outlives_the_turn_and_ends_with_the_session() {
        let (_dir, app, pid, _root, asst) = test_app();
        let mut asks = Asks::new(&app);
        let mut ask = |request: &str, outlives| {
            let ask = Ask {
                outlives,
                ..bash_ask(request, PermissionMode::Auto)
            };
            asks.ask(pid, asst, ask);
            app.perms.pending().len()
        };
        ask("own", false);
        ask("agent's", true);
        assert_eq!(ask("agent's second", true), 3);
        let of = |tool: &str| {
            let pending = app.perms.pending();
            let mut found = pending
                .iter()
                .filter(|r| r.tool_use_id.as_deref() == Some(tool));
            found.next().map(|r| r.request_id.clone())
        };
        let answered = of("tu_agent's").unwrap();
        respond(&app, &answered, Decision::Allow, None, None).unwrap();
        assert!(asks.turn_over("turn ended").is_empty());
        assert_eq!(of("tu_own"), None);
        assert!(of("tu_agent's second").is_some());
        let decided = asks.decided().await.unwrap();
        assert!(decided.verdict.is_some(), "still to be said to the CLI");
        // The session is over before anybody takes this one: it was never said.
        let second = of("tu_agent's second").unwrap();
        respond(&app, &second, Decision::Allow, None, None).unwrap();
        drop(asks);
        assert!(app.perms.pending().is_empty());
        let decided = inbox(&app, 0).unwrap().decided;
        let ids: Vec<_> = decided.iter().map(|d| &d.request.request_id).collect();
        assert_eq!(ids, [&answered]);
    }
}
