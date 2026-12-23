//! Pending tool approvals and questions: a CLI asks, a client answers or the deadline does.
//!
//! What was decided goes to the turn that asked, as a [`Decided`]: the turn writes the outcome on its
//! node and hands the [`Verdict`] to its session. Only this module can make a verdict, so nothing
//! else in the daemon can say yes to a CLI.
//!
//! "Allow always" answers are rules in the store (`allow_rules`, ADR 0012), kept across restarts
//! until removed (`allow_rule.delete`); a request a rule covers is allowed here without asking,
//! unless it takes no "always" ([`Allow`]): a question, or one that an `ask` rule of the CLI's settings
//! raises.
//! When the deadline passes the request is denied; with `global/permission_on_timeout = stop`
//! the turn that asked also stops, through the same path as `turn.cancel`.
//!
//! A question of the CLI has no deadline while `global/questions_wait` is on (ADR 0037). With one, the
//! CLI hears that the user is away, and the turn goes on.

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::event::AskId;
use crate::errors::{bad_request, internal};
use crate::in_time;
use clerse_protocol::{
    AgentId, Allow, AllowRule, AllowRuleId, DecidedPermission, Decision, Driver, ErrorCode, Event,
    FilePatch, Inbox, NodeId, PermissionMode, PermissionOutcome, PermissionRequest, ProjectId,
    RpcError, RuleSource, ToolKind,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::error::SendError;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

const CLOCK_CHECK: Duration = Duration::from_secs(1);

const MAX_OPEN: usize = 100;

/// The turn writes it onto the `ToolCall` itself: it rewrites all of `content_json` on every save.
#[derive(Debug, PartialEq)]
pub struct PermUpdate {
    pub tool_use_id: String,
    pub outcome: PermissionOutcome,
    pub resolved_at: i64,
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

#[derive(Debug, PartialEq)]
pub(crate) enum No {
    Plain,
    Unanswered,
    Because(String),
    PutOff,
    TimedOut,
    /// Nobody answered this question before the deadline: the CLI is to decide ([`AWAY`]).
    Away,
    TooMany,
    /// Not asked: how long the request may wait cannot be read.
    Unasked,
}

/// What a CLI reads when the user did not answer its question in time (ADR 0037).
pub(crate) const AWAY: &str = "The user is away. Decide yourself and say what you assumed. \
    This is not a yes to anything that needs their permission.";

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
    /// `None`: the CLI has taken the ask back.
    pub verdict: Option<Verdict>,
    /// "Deny and stop": whichever turn has the session now stops instead of saying this no, unless
    /// that ends an agent.
    pub stop: bool,
    pub outlives: bool,
}

/// The requests of one session, and the way back for their answers. It goes with the session;
/// dropped, nothing it asked is open any more.
pub(crate) struct Asks {
    app: Arc<App>,
    tx: UnboundedSender<Decided>,
    rx: UnboundedReceiver<Decided>,
    asked: HashMap<AskId, Asked>,
    dropped: Vec<AskId>,
}

#[derive(Clone)]
struct Asked {
    project_id: ProjectId,
    /// The reply it was asked in. Its answer can come when another one runs.
    node_id: NodeId,
    shown_at: NodeId,
    agent_id: Option<AgentId>,
    tool_use_id: Option<String>,
}

const ENDED: &str = "its process has ended";

impl Asks {
    pub(crate) fn new(app: &Arc<App>) -> Self {
        let (tx, rx) = unbounded_channel();
        Self {
            app: app.clone(),
            tx,
            rx,
            asked: HashMap::new(),
            dropped: vec![],
        }
    }

    pub(crate) fn ask(&mut self, project_id: ProjectId, node_id: NodeId, ask: Ask) {
        let asked = Asked {
            project_id,
            node_id,
            shown_at: ask.started_by.unwrap_or(node_id),
            agent_id: ask.agent_id,
            tool_use_id: ask.tool_use_id.clone(),
        };
        self.asked.insert(ask.id, asked);
        on_request(&self.app, project_id, node_id, self.tx.clone(), ask);
    }

    /// What was decided next. Cancel safe; never `None`.
    pub(crate) async fn decided(&mut self) -> Option<Decided> {
        self.rx.recv().await
    }

    /// What was decided for the turn's calls and not taken yet. Its open requests are dropped, and
    /// `why` says it to the clients; those of agents that work on stay, decided or not.
    pub(crate) fn turn_over(&mut self, why: &str) -> Vec<PermUpdate> {
        let dropped = self.drop_open(why, |p| !p.outlives);
        self.dropped.extend(dropped);
        let decided: Vec<_> = std::iter::from_fn(|| self.rx.try_recv().ok()).collect();
        let (stay, over): (Vec<_>, _) = decided.into_iter().partition(|d| d.outlives);
        for d in stay {
            let _ = self.tx.send(d);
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

    /// The CLI never heard the yes to `ask`: tells the clients what came of it instead. `told_no`: it
    /// heard a no, else nothing. Returns the same for the call the ask was about, with its reply;
    /// `None` if that call was asked about again since.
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

    /// The requests that went with their turn, once: no client can answer them any more, and a session
    /// that goes on has to be told no.
    pub(crate) fn dropped(&mut self) -> Vec<AskId> {
        std::mem::take(&mut self.dropped)
    }

    fn drop_open(&self, why: &str, which: impl Fn(&Pending) -> bool) -> Vec<AskId> {
        let dropped: Vec<_> = (self.app.perms.lock().pending)
            .extract_if(|_, p| p.turn.same_channel(&self.tx) && which(p))
            .collect();
        let ids = dropped.iter().map(|(_, p)| p.ask).collect();
        for (_, p) in dropped {
            tell_cancelled(&self.app, p.req, why);
        }
        ids
    }
}

impl Drop for Asks {
    fn drop(&mut self) {
        self.drop_open(ENDED, |_| true);
        self.rx.close();
        while let Ok(decided) = self.rx.try_recv() {
            if let Some(yes) = decided.verdict.filter(Verdict::is_yes) {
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
    /// Held from reading `global/questions_wait` until the deadlines that follow from it are set and
    /// told, so none is set by a value that has changed since. Taken before the store lock.
    deadline_changes: Mutex<()>,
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
    turn: UnboundedSender<Decided>,
    outlives: bool,
    /// Has no deadline while `global/questions_wait` is on.
    can_wait: bool,
}

impl Permissions {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn rule_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.rule_changes)
    }

    fn deadline_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.deadline_changes)
    }

    /// Takes the request `id` out if it is open and `which`.
    fn take(&self, id: &str, which: impl Fn(&Pending) -> bool) -> Option<Pending> {
        let mut inner = self.lock();
        inner.pending.get(id).filter(|p| which(p))?;
        inner.pending.remove(id)
    }

    pub fn pending(&self) -> Vec<PermissionRequest> {
        let mut out: Vec<_> = self
            .lock()
            .pending
            .values()
            .map(|p| p.req.clone())
            .collect();
        out.sort_by_key(|r| (r.deadline_ms.is_none(), r.deadline_ms, r.requested_at));
        out
    }
}

pub fn inbox(app: &App, since: i64) -> Result<Inbox, RpcError> {
    let rows = app
        .store
        .resolved_permissions(since, 200)
        .map_err(internal)?;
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
                return None;
            };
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

pub(crate) struct Ask {
    pub id: AskId,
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
    pub files: Vec<FilePatch>,
    pub details: Vec<String>,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    /// As in [`PermissionRequest`].
    pub ask_rule: Option<RuleSource>,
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
            ask_rule: a.ask_rule,
            allow: a.allow,
            mode,
            outlives: agent.is_some_and(|(_, works_on)| works_on),
        }
    }
}

const MAX_TIMEOUT_SECS: f64 = 86_400.0;

/// The `permission_timeout_secs` setting clamped to [1, 86400]; missing → default.
fn timeout_secs(setting: Option<f64>) -> f64 {
    setting.map_or(DEFAULT_TIMEOUT_SECS, |s| s.clamp(1.0, MAX_TIMEOUT_SECS))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnTimeout {
    Continue,
    Stop,
}

/// How long a request waits, in seconds; its type is checked by `settings.set`.
pub const TIMEOUT_KEY: &str = "permission_timeout_secs";

/// `global/questions_wait`: whether a question of the CLI waits until the user answers. A boolean,
/// checked by `settings.set`; missing: yes.
pub const QUESTIONS_WAIT_KEY: &str = "questions_wait";

fn questions_wait(app: &App) -> Result<bool, String> {
    Ok(app.store.global(QUESTIONS_WAIT_KEY)?.unwrap_or(true))
}

/// The time a request has, in ms.
fn timeout_ms(app: &App) -> Result<i64, String> {
    let setting = app.store.global(TIMEOUT_KEY)?;
    Ok((timeout_secs(setting) * 1000.0) as i64)
}

/// The deadline of a request that comes at `now`; `None`: it `can_wait`, and so it does.
fn deadline(app: &App, can_wait: bool, now: i64) -> Result<Option<i64>, String> {
    if can_wait && questions_wait(app)? {
        return Ok(None);
    }
    Ok(Some(now + timeout_ms(app)?))
}

pub const ON_TIMEOUT_KEY: &str = "permission_on_timeout";
pub const ON_TIMEOUT_VALUES: [&str; 2] = ["continue", "stop"];

fn on_timeout(setting: Option<Value>) -> OnTimeout {
    match setting.as_ref().and_then(Value::as_str) {
        Some("stop") => OnTimeout::Stop,
        _ => OnTimeout::Continue,
    }
}

fn public_id(node_id: NodeId, ask: AskId) -> String {
    format!("{node_id}:{ask}")
}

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
                node_id: Some(ask.started_by.unwrap_or(node_id)),
                agent_id: ask.agent_id,
                outcome: Some(PermissionOutcome::Allowed),
                resolved_at: Some(now),
                message: None,
            },
        );
        let _ = turn.send(Decided {
            update,
            verdict: Some(verdict),
            stop: false,
            outlives: ask.outlives,
        });
        return;
    }

    let of_this = |p: &&Pending| p.turn.same_channel(&turn);
    if app.perms.lock().pending.values().filter(of_this).count() >= MAX_OPEN {
        let why = format!("{MAX_OPEN} requests of this chat already wait");
        return refuse(app, project_id, node_id, &turn, ask, No::TooMany, why);
    }

    // Two sorts of questions always have a deadline. One that can only be declined asks for a permission
    // ([`PermissionRequest::is_choice`]). And the chat of an agent that the daemon runs is in no window,
    // while the reply that started it waits for it.
    let is_choice = ask.kind == ToolKind::Question && ask.allow != Allow::No;
    let can_wait = is_choice && ask.started_by.is_none();
    let _order = app.perms.deadline_changes();
    let asked = now_ms();
    let deadline_ms = match deadline(app, can_wait, asked) {
        Ok(at) => at,
        Err(why) => return refuse(app, project_id, node_id, &turn, ask, No::Unasked, why),
    };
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
        ask_rule: ask.ask_rule,
        files: ask.files,
        details: ask.details,
        requested_at: Some(asked),
        deadline_ms,
        counts_from: None,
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
            can_wait,
        },
    );
    app.emit(project_id, Event::ControlRequest(req));
    if let Some(deadline_ms) = deadline_ms {
        arm(app, public_id, deadline_ms);
    }
}

/// Answers the request `public_id` at `deadline_ms`, if that is its deadline until then.
fn arm(app: &Arc<App>, public_id: String, deadline_ms: i64) {
    let timer_app = app.clone();
    app.spawn(async move {
        let open = || {
            let inner = timer_app.perms.lock();
            let asked = inner.pending.get(&public_id);
            asked.is_some_and(|p| p.req.deadline_ms == Some(deadline_ms))
        };
        if wait_for_deadline(deadline_ms, now_ms, open).await {
            on_timeout_expired(&timer_app, &public_id, deadline_ms);
        }
    });
}

/// Sets `global/questions_wait` to `value`, a boolean or null, and the questions that are open follow it.
/// One that waited gets its whole time from now on, one that counted loses its deadline. An error if that
/// time cannot be read: then nothing is set.
pub fn set_questions_wait(app: &Arc<App>, value: &Value) -> Result<(), RpcError> {
    let _order = app.perms.deadline_changes();
    let now = now_ms();
    let waits = value.as_bool().unwrap_or(true);
    let deadline_ms = match waits {
        true => None,
        false => Some(now + timeout_ms(app).map_err(internal)?),
    };
    (app.store.set_setting("global", QUESTIONS_WAIT_KEY, value)).map_err(internal)?;
    let counts_from = deadline_ms.map(|_| now);
    let mut changed = vec![];
    for p in app.perms.lock().pending.values_mut() {
        if p.can_wait && p.req.deadline_ms.is_some() == waits {
            (p.req.deadline_ms, p.req.counts_from) = (deadline_ms, counts_from);
            changed.push((p.req.project_id, p.req.request_id.clone()));
        }
    }
    for (project_id, request_id) in changed {
        app.emit(
            project_id,
            Event::PermissionDeadline {
                request_id: request_id.clone(),
                deadline_ms,
                counts_from,
            },
        );
        if let Some(deadline_ms) = deadline_ms {
            arm(app, request_id, deadline_ms);
        }
    }
    Ok(())
}

fn refuse(
    app: &App,
    project_id: ProjectId,
    node_id: NodeId,
    turn: &UnboundedSender<Decided>,
    ask: Ask,
    no: No,
    why: String,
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
            request_id: public_id(node_id, ask.id),
            allowed: false,
            reason: why,
            tool_use_id: ask.tool_use_id,
            node_id: Some(ask.started_by.unwrap_or(node_id)),
            agent_id: ask.agent_id,
            outcome: Some(outcome),
            resolved_at: Some(now),
            message: None,
        },
    );
    let verdict = Verdict {
        ask: ask.id,
        say: Say::Deny(no),
    };
    let _ = turn.send(Decided {
        update,
        verdict: Some(verdict),
        stop: false,
        outlives: ask.outlives,
    });
}

/// False when the request is no longer `open` first. Tokio's clock (CLOCK_MONOTONIC) stands still
/// while the computer sleeps, so the wall clock is read every [`CLOCK_CHECK`].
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

/// Denies the request `public_id` if its deadline is at or before `now`, and it is still open.
pub(crate) fn on_timeout_expired(app: &Arc<App>, public_id: &str, now: i64) {
    let is_late = |p: &Pending| p.req.deadline_ms.is_some_and(|at| at <= now);
    let Some(p) = app.perms.take(public_id, is_late) else {
        return;
    };
    let setting = app.store.get_setting("global", ON_TIMEOUT_KEY);
    // The user may have set that the turn stops.
    let set = setting.map_or_else(
        |e| {
            eprintln!("clerse-daemon: the turn of {public_id} stops: {ON_TIMEOUT_KEY}: {e}");
            OnTimeout::Stop
        },
        on_timeout,
    );
    let stop = !p.req.is_choice() && set == OnTimeout::Stop;
    let timed_out = PermissionOutcome::TimedOut;
    // Only an "always" can fail.
    let _ = resolve(app, p, Decision::Deny, None, None, timed_out, stop);
}

pub fn respond(
    app: &Arc<App>,
    request_id: &str,
    decision: Decision,
    updated_input: Option<Value>,
    message: Option<String>,
) -> Result<(), RpcError> {
    on_timeout_expired(app, request_id, now_ms());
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
    let Some(p) = app.perms.take(request_id, |_| true) else {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no pending permission request {request_id}"),
        ));
    };
    resolve(app, p, decision, updated_input, message, outcome, false)
}

/// Answers `p`, which waits no more. `stop`: see [`Decided::stop`]. Err: the answer went out, but not
/// all that was wanted with it is done.
fn resolve(
    app: &Arc<App>,
    p: Pending,
    decision: Decision,
    updated_input: Option<Value>,
    message: Option<String>,
    outcome: PermissionOutcome,
    stop: bool,
) -> Result<(), RpcError> {
    let allowed = matches!(decision, Decision::Allow | Decision::AllowAlways);
    let always = decision == Decision::AllowAlways && p.req.allow == Allow::Always;
    // Stored before the allow goes out, so the turn's next request already finds it. A request that
    // takes no "always" is allowed this once.
    let remembered = match always {
        true => remember(app, &p.req),
        false => Ok(()),
    };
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
        Decision::Allow | Decision::AllowAlways => Say::Allow {
            input: updated_input,
        },
        Decision::Deny => Say::Deny(match (&custom_deny, p.req.kind) {
            _ if outcome == PermissionOutcome::TimedOut && p.req.is_choice() => No::Away,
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
        _ if always && remembered.is_ok() => "allowed always".to_owned(),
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
    app.emit(
        p.req.project_id,
        Event::PermissionResolved {
            request_id: p.req.request_id.clone(),
            allowed,
            reason,
            tool_use_id: p.req.tool_use_id.clone(),
            node_id: Some(p.req.node_id),
            agent_id: p.req.agent_id,
            outcome: Some(outcome),
            resolved_at: Some(now),
            message,
        },
    );
    let decided = Decided {
        update,
        verdict: Some(verdict),
        stop,
        outlives: p.outlives,
    };
    if let Err(SendError(lost)) = p.turn.send(decided)
        && lost.verdict.is_some_and(|v| v.is_yes())
    {
        let asked = Asked {
            project_id: p.req.project_id,
            node_id: p.node_id,
            shown_at: p.req.node_id,
            agent_id: p.req.agent_id,
            tool_use_id: p.req.tool_use_id,
        };
        let _ = not_said(app, p.ask, &asked, PermissionOutcome::Cancelled, ENDED);
    }
    remembered
}

/// Store "allow always" for what `req` asked and tell every client, unless a rule already
/// covers it.
fn remember(app: &App, req: &PermissionRequest) -> Result<(), RpcError> {
    let _order = app.perms.rule_changes();
    let tool = &req.tool_name;
    match app
        .store
        .add_allow_rule(req.project_id, req.driver, tool, req.kind, now_ms())
    {
        Ok(true) => rules_changed(app),
        Ok(false) => {}
        Err(e) => {
            return Err(internal(format!(
                "{tool} was allowed this once: that it always is could not be saved ({e})"
            )));
        }
    }
    Ok(())
}

/// Called with [`Permissions::rule_changes`] held.
fn rules_changed(app: &App) {
    match app.store.allow_rules() {
        Ok(rules) => app.emit_to_all(Event::AllowRulesUpdated { rules }),
        Err(e) => eprintln!("clerse-daemon: could not list the always-allowed tools: {e}"),
    }
}

pub fn allow_rules(app: &App) -> Result<Vec<AllowRule>, RpcError> {
    app.store.allow_rules().map_err(internal)
}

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
    let _ = p.turn.send(Decided {
        update,
        verdict: None,
        stop: false,
        outlives: p.outlives,
    });
    tell_cancelled(app, p.req, "no longer asked");
}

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
            node_id: Some(asked.shown_at),
            agent_id: asked.agent_id,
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
            node_id: Some(req.node_id),
            agent_id: req.agent_id,
            outcome: Some(PermissionOutcome::Cancelled),
            resolved_at: Some(now_ms()),
            message: None,
        },
    );
}

#[cfg(test)]
mod tests;
