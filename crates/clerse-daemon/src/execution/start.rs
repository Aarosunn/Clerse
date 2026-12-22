//! Starting a turn (`turn.send`, `turn.resend`, `turn.restore`): check the request, claim the
//! window's slot, plan what the CLI is told, store the nodes, and launch the [`Turn`].

use crate::control::permissions::Asks;
use crate::data::store::{Step, cancel_pending, end_thinking, now_ms};
use crate::drivers::event::Woke;
use crate::drivers::process::AbortOnDrop;
use crate::drivers::{self, Origin, Prompt, Purpose, Setup};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::history::{Replay, Retry, Told, other_agents_last};
use crate::execution::pool::{Live, Parked};
use crate::execution::reply;
use crate::execution::turn::{Reuse, Turn, has_begun};
use crate::features::agents::{self, TurnAgents};
use crate::features::attachments::{base64_len, check_attachments};
use crate::features::plan::PlanNote;
use crate::features::shells::Running;
use crate::features::spawned::{self, Spawned};
use crate::features::{accounts, agent_tools, clear, folder, mode};
use crate::{App, STOP_WAIT, TurnSlot};
use clerse_protocol::{
    AccountId, Agent, AgentStatus, AttachmentId, AttachmentInput, AttachmentKind, AttachmentRef,
    Driver, EndReason, ErrorCode, Event, Node, NodeContent, NodeId, NodeStatus, PermissionMode,
    Project, ProjectId, Role, RpcError, ShellId, TurnOptions, TurnStarted, ViewId,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_PROMPT_CHARS: usize = 1_000_000;
/// The note the first turn on a btw branch gets when the btw had tool calls denied (one-time, like
/// the plan note: `Store::take_deny_note`).
const DENY_NOTE: &str =
    "Earlier tool denials came from side-question mode; tools now go through normal approval.";

/// One task list per chat (retries of the first message share it), for its turns and its btws, and
/// a new one each time another account goes on: that agent never made the tasks of the one before,
/// and its first would take the number of one of them (`other_agents_last`). `created_at` keeps two data dirs (dev, tests) from sharing a list under one id.
/// ponytail: per chat, not per branch: a fork then still finds the tasks it was created with;
/// each branch's plan is our own (built from its stream). Ceiling: `TaskList` in one branch
/// also shows tasks a sibling branch created or changed.
///
/// It is named by the window the epoch began in: the chat's, or one with a `/clear` of its own. So
/// a branch that a `/clear` cuts loose keeps its list, and with it the process started with it.
///
/// `account` runs what comes after `node`.
pub(crate) fn task_list_id(
    app: &App,
    node: NodeId,
    epoch: u32,
    account: AccountId,
) -> Result<String, RpcError> {
    let context = app.store.context(node).map_err(internal)?;
    let context = clear::epoch_suffix(&context, epoch);
    let start = context.first().map_or(node, |s| s.id);
    let mut root = mode::window_head(&app.store, start)?;
    // A branch made at the epoch's first message has nothing before it: it goes by that message.
    while let Some(head) = app.store.get_node(root).map_err(internal)?
        && head.content.session_epoch == epoch
        && let Some(beside) = head.content.branch_of
        && app.store.get_node(beside).map_err(internal)?.is_some()
    {
        root = mode::window_head(&app.store, epoch_start(app, beside, epoch)?)?;
    }
    let created = app
        .store
        .get_node(root)
        .map_err(internal)?
        .map_or(0, |n| n.created_at);
    let list = task_list_of(root, created, epoch);
    Ok(match other_agents_last(context, account) {
        Some(reply) => format!("{list}-m{reply}"),
        None => list,
    })
}

/// The first message that `node`'s context has in `epoch`; `node` when there is none yet.
fn epoch_start(app: &App, node: NodeId, epoch: u32) -> Result<NodeId, RpcError> {
    let context = app.store.context(node).map_err(internal)?;
    let first = clear::epoch_suffix(&context, epoch).first();
    Ok(first.map_or(node, |s| s.id))
}

/// The list of the chat whose first message is `root`.
fn task_list_of(root: NodeId, created_at: i64, epoch: u32) -> String {
    if epoch == 0 {
        format!("clerse-{root}-{created_at}")
    } else {
        format!("clerse-{root}-{created_at}-e{epoch}")
    }
}

/// The chat a node belongs to, by its first message's first attempt: what the task list, the slash
/// commands and the subagents go by, all windows of the chat together ([`Node::toward_chat`]).
pub(crate) fn root_of(app: &App, id: NodeId) -> Result<NodeId, RpcError> {
    (app.store.chat_head(id).map_err(internal)?).ok_or_else(|| not_found(format!("no node {id}")))
}

/// `not_found` for a node in a deleted branch: nothing grows there until it is restored.
pub(crate) fn not_hidden(app: &App, id: NodeId) -> Result<(), RpcError> {
    if app.store.is_hidden(id).map_err(internal)? {
        return Err(not_found(format!("node {id} is in a deleted branch")));
    }
    Ok(())
}

/// The most `global/max_concurrent_turns` can be set to.
pub(crate) const MAX_TURNS: u64 = 12;

/// The most agents that chats start themselves can run at once, and how many may unless
/// `global/max_agents` says less (ADR 0031).
pub(crate) const MAX_AGENTS: u64 = 3;

/// The mode of every agent that a chat starts, whatever that chat's own is, and never read from
/// anywhere else (ADR 0031). An agent must not have more rights than its chat, and there is no mode
/// below this one: if one comes, an agent gets the lower of the two.
pub(crate) const AGENT_MODE: PermissionMode = PermissionMode::Auto;

/// What an agent is told before its task. Not stored: the user sees the task.
const AGENT_NOTE: &str = "You were started by another chat. Your last message is returned to it.";

/// `global/max_agents`: 0 (no chat can start one) to [`MAX_AGENTS`], the default.
pub(crate) fn max_agents(app: &App) -> usize {
    let set = app.store.get_setting("global", "max_agents").ok().flatten();
    let n = set.and_then(|v| v.as_u64()).unwrap_or(MAX_AGENTS);
    n.min(MAX_AGENTS) as usize
}

/// `global/max_concurrent_turns`: 1 to [`MAX_TURNS`], default 2 (the quota guard, ADR 0008).
fn max_turns(app: &App) -> usize {
    app.store
        .get_setting("global", "max_concurrent_turns")
        .ok()
        .flatten()
        .and_then(|v| v.as_u64())
        .map_or(2, |n| n.clamp(1, MAX_TURNS) as usize)
}

pub(crate) fn check_prompt(prompt: &str) -> Result<(), RpcError> {
    if prompt.trim().is_empty() {
        return Err(bad_request("prompt is empty or whitespace-only"));
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(bad_request(format!(
            "prompt exceeds {MAX_PROMPT_CHARS} characters; reference large files with @path instead"
        )));
    }
    Ok(())
}

/// A model name is its own argv element (no shell), but it still comes from the socket: keep it to
/// one plain token, and never something `claude` could read as a flag.
pub fn check_model(m: &str) -> Result<(), RpcError> {
    if m.is_empty() || m.chars().count() > 100 {
        return Err(bad_request("model must be 1-100 characters"));
    }
    if m.starts_with('-') || m.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad_request(
            "model must not start with '-' or contain whitespace or control characters",
        ));
    }
    Ok(())
}

/// `turn.send`: validate, create the user + assistant nodes, start the turn in the background.
pub fn start_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: String,
    options: TurnOptions,
    attachments: Vec<AttachmentInput>,
) -> Result<TurnStarted, RpcError> {
    check_prompt(&prompt)?;
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    let sizes = check_attachments(&attachments)?;
    let asked = Request {
        node_id,
        prompt: Some(prompt),
        resend: false,
        new_window: None,
        shell: None,
        options,
        attachments: attachments.into_iter().zip(sizes).collect(),
    };
    begin_turn(app, asked)
}

/// Start a turn as a brand-new branch window in `mode` under `parent_id` (used by `aside.branch`'s
/// re-ask fallback).
pub(crate) fn start_branch_turn(
    app: &Arc<App>,
    parent_id: NodeId,
    prompt: String,
    options: TurnOptions,
    mode: PermissionMode,
) -> Result<TurnStarted, RpcError> {
    check_prompt(&prompt)?;
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    let asked = Request {
        node_id: parent_id,
        prompt: Some(prompt),
        resend: false,
        new_window: Some(mode),
        shell: None,
        options,
        attachments: vec![],
    };
    begin_turn(app, asked)
}

/// A turn from `node_id` that says how shell `shell` ended: `report` is ours, nobody wrote it.
pub(crate) fn start_shell_turn(
    app: &Arc<App>,
    node_id: NodeId,
    report: String,
    options: TurnOptions,
    shell: ShellId,
) -> Result<TurnStarted, RpcError> {
    let asked = Request {
        node_id,
        prompt: Some(report),
        resend: false,
        new_window: None,
        shell: Some(shell),
        options,
        attachments: vec![],
    };
    begin_turn(app, asked)
}

/// `effort` as `--effort` takes it: one word (the CLI itself knows which ones a model has).
fn check_effort(effort: &str) -> Result<(), RpcError> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if effort.is_empty()
        || effort.len() > 32
        || effort.starts_with('-')
        || !effort.chars().all(word)
    {
        return Err(bad_request(format!("not an effort level: {effort:?}")));
    }
    Ok(())
}

/// A CLI is never started in a mode it does not have: what it would do instead is not known.
fn check_mode(driver: Driver, mode: PermissionMode) -> Result<(), RpcError> {
    if drivers::capabilities(driver).modes.contains(&mode) {
        return Ok(());
    }
    Err(bad_request(format!(
        "this account's CLI has no {mode:?} mode: pick another mode for the chat"
    )))
}

/// Options a client gives ahead of a turn: what `turn.send` would refuse is refused here.
pub(crate) fn check_options(app: &App, o: &TurnOptions) -> Result<(), RpcError> {
    if let Some(m) = &o.model {
        check_model(m)?;
    }
    if let Some(e) = &o.effort {
        check_effort(e)?;
    }
    if let Some(a) = o.account_id {
        accounts::cli(app, a)?;
    }
    Ok(())
}

/// `turn.resend`: ask the sent user node `node_id` again as a new sibling turn, which stands in
/// its place in its window (ADR 0024).
pub fn resend_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: Option<String>,
) -> Result<TurnStarted, RpcError> {
    if let Some(p) = &prompt {
        check_prompt(p)?;
    }
    // A retry or edit asks again with what the original asked with (`plan` reads it there).
    let asked = Request {
        node_id,
        prompt,
        resend: true,
        new_window: None,
        shell: None,
        options: TurnOptions::default(),
        attachments: vec![],
    };
    begin_turn(app, asked)
}

/// `turn.restore`: put attempt `node_id` back in its message's place (ADR 0024), once the turn
/// that runs in its window is stopped. Nothing runs after it.
pub async fn restore_attempt(app: &Arc<App>, node_id: NodeId) -> Result<Node, RpcError> {
    let _in_turn = app.undo_order.lock().await;
    let node = (app.store.get_node(node_id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    agents::refuse_agents_chat(&node)?;
    if node.role != Role::User || node.status == NodeStatus::Draft {
        return Err(bad_request(
            "only a message that was sent can be brought back",
        ));
    }
    let by = tokio::time::Instant::now() + STOP_WAIT;
    loop {
        let head = {
            // No turn starts in the window, and nothing clears it or deletes the message, between
            // the checks and the change.
            let _order = app.clear_changes();
            not_hidden(app, node_id)?;
            let head = mode::window_head(&app.store, node_id)?;
            if node.content.session_epoch != app.store.window_epoch(head).map_err(internal)? {
                return Err(bad_request(BEFORE_CLEAR));
            }
            let stands = app.store.standing(node_id).map_err(internal)? == node_id;
            if stands || !app.is_window_busy(head) {
                for n in app.store.stand(node_id).map_err(internal)? {
                    app.emit(n.project_id, Event::NodeUpdated { node: n });
                }
                return (app.store.get_node(node_id).map_err(internal)?)
                    .ok_or_else(|| internal("node vanished"));
            }
            head
        };
        app.stop_turns(&[head], by).await?;
    }
}

/// Why a cleared message is neither re-asked nor restored: Claude's session no longer has it, and
/// the window's line starts after it.
const BEFORE_CLEAR: &str = "that message is from before /clear: make a branch from it instead";

/// Why `target` is not a node to send (or, `resend`, re-send) from; None when it is.
fn wrong_target(target: &Node, resend: bool) -> Option<RpcError> {
    if resend && target.content.woken {
        return Some(bad_request(
            "nobody sent that message: the CLI started the turn by itself",
        ));
    }
    let sent_user = target.role == Role::User && target.status != NodeStatus::Draft;
    match (resend, sent_user) {
        (true, false) => Some(bad_request("resend a sent user message")),
        (false, true) => Some(bad_request("send from the assistant reply or a draft")),
        _ => None,
    }
}

/// What a client asked for, checked as far as that goes without looking at the chat.
struct Request {
    /// The assistant reply to go on from, or a draft; `resend`: the sent message to ask again.
    node_id: NodeId,
    /// Missing only in a resend: then it is the original's text.
    prompt: Option<String>,
    resend: bool,
    /// The turn starts a branch of its own in this mode, whatever follows `node_id`.
    new_window: Option<PermissionMode>,
    /// Nobody wrote the message: it says how this shell ended.
    shell: Option<ShellId>,
    options: TurnOptions,
    /// New ones, with their decoded sizes. A resend has the original's.
    attachments: Vec<(AttachmentInput, u64)>,
}

/// Every turn starts here. No node exists before all that can be refused has been: an error after
/// that would leave one `streaming`.
fn begin_turn(app: &Arc<App>, asked: Request) -> Result<TurnStarted, RpcError> {
    let (mut place, wrong) = find(app, &asked)?;
    let (slot, epoch) = claim(app, &mut place, wrong)?; // any early return frees it
    let mut plan = plan(app, &place, epoch, &asked)?;
    if let (Origin::Fork { .. }, Some(last)) = (&plan.origin, plan.last)
        && !drivers::copies_sessions(plan.setup.cli.driver)
        && !app.store.take_resume_point(last).map_err(internal)?
    {
        // Another branch from the same reply was faster and has the session: the history as text.
        plan = self::plan(app, &place, epoch, &asked)?;
    }
    if let Some(head) = place.head {
        mode::moves_to(app, place.project.id, head, plan.setup.cli.driver)?;
    }
    let stored = store(app, &place, &mut plan, asked.attachments, &slot)?;
    Ok(launch(app, place, plan, stored, slot))
}

/// Where in the tree a turn goes.
struct Place {
    /// The node the client named.
    target: Node,
    project: Project,
    /// Root of its chat.
    root: NodeId,
    /// The messages before the new one ([`crate::data::store::Store::context`]).
    chain: Vec<Step>,
    /// The window it goes on in, by its head; `None`: it starts one.
    head: Option<NodeId>,
    /// The new message takes `target`'s place.
    resend: bool,
    /// `target` is the message itself, not sent until now.
    is_draft: bool,
}

impl Place {
    /// The node the new message comes after (a draft is there already).
    fn after(&self) -> Option<NodeId> {
        if self.resend {
            self.target.parent_id
        } else {
            Some(self.target.id)
        }
    }
}

/// Also says why nothing can be sent there: [`claim`] refuses it, since "busy" is the answer that
/// wins.
fn find(app: &Arc<App>, asked: &Request) -> Result<(Place, Option<RpcError>), RpcError> {
    let (node_id, resend) = (asked.node_id, asked.resend);
    let target = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;
    agents::refuse_agents_chat(&target)?;
    let project = app
        .store
        .get_project(target.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("node's project is missing"))?;
    // A send in an archived canvas restores it, even one refused as busy; one from a node nothing
    // can be sent from does not.
    let wrong = wrong_target(&target, resend);
    if wrong.is_none() {
        crate::features::chat::restore_on_send(app, &project)?;
    }
    let is_draft = !resend && target.role == Role::User && target.status == NodeStatus::Draft;
    let mut chain = app.store.context(target.id).map_err(internal)?;
    if resend || is_draft {
        chain.pop();
    }
    let root = root_of(app, target.id)?;
    let starts_window = asked.new_window.is_some()
        || (wrong.is_none()
            && !resend
            && !is_draft
            && mode::has_continuation(&app.store, target.id)?);
    let head = if starts_window {
        None
    } else {
        Some(mode::window_head(&app.store, target.id)?)
    };
    let place = Place {
        target,
        project,
        root,
        chain,
        head,
        resend,
        is_draft,
    };
    Ok((place, wrong))
}

/// One turn per window, a few windows at once (ADR 0008). Also the window's epoch, and what can
/// only be refused once nothing else can change the window.
fn claim(
    app: &Arc<App>,
    place: &mut Place,
    wrong: Option<RpcError>,
) -> Result<(TurnSlot, u32), RpcError> {
    let (slot, epoch) = {
        // With `chat.clear`: a clear either finishes before the epoch is read, or finds this window
        // busy and refuses.
        let _clear_order = app.clear_changes();
        let slot = app.claim_turn(place.head, max_turns(app))?;
        not_hidden(app, place.target.id)?; // `node.delete` finds the slot, or was first
        if place.target.status == NodeStatus::Streaming {
            // Its turn may have ended since `find` read it, and will not say so again.
            let now = app.store.get_node(place.target.id).map_err(internal)?;
            place.target = now.ok_or_else(|| not_found("that reply is gone"))?;
        }
        let target = &place.target;
        let epoch = match place.head {
            Some(head) => app.store.window_epoch(head).map_err(internal)?,
            None => target.content.session_epoch,
        };
        (slot, epoch)
    };
    if let Some(e) = wrong {
        return Err(e);
    }
    let target = &place.target;
    if place.head.is_some() {
        // The turn goes on its window's line. (Read after the claim: `turn.restore` cannot move
        // the line now.) A replaced attempt itself can be asked again.
        let path = (place.after())
            .map(|id| app.store.window_path(id))
            .transpose();
        let path = path.map_err(internal)?.flatten();
        if path.is_some_and(|p| Some(p.head) == place.head && !p.stands) {
            return Err(bad_request(
                "a retry or an edit replaced that part of the chat: turn.restore it first",
            ));
        }
    }
    if place.resend && target.content.session_epoch != epoch {
        return Err(bad_request(BEFORE_CLEAR));
    }
    Ok((slot, epoch))
}

/// What the CLI is told, and by which settings.
struct Plan {
    epoch: u32,
    /// The window's, for the CLI that runs it; a branch made by this turn keeps the mode of the
    /// window it leaves.
    mode: PermissionMode,
    /// What the user wrote and chose, as their message keeps it.
    prompt: String,
    options: TurnOptions,
    /// See [`Request`]; a resend has the original's.
    shell: Option<ShellId>,
    /// Who runs it: this turn's choice, else the account the chat last used.
    account: AccountId,
    /// The message before this one since the last `/clear`.
    last: Option<NodeId>,
    /// Linked Views the CLI does not know as they are now.
    linked: Vec<(ViewId, AttachmentInput)>,
    setup: Setup,
    origin: Origin,
    /// `prompt`, with the history as text when there is no session to go on from.
    told: Told,
    /// For when that session is gone.
    retry: Option<Retry>,
    /// The resumed session's total so far.
    cost_base: Option<f64>,
    /// See [`Turn`].
    reuse: Option<Reuse>,
}

fn plan(app: &App, place: &Place, epoch: u32, asked: &Request) -> Result<Plan, RpcError> {
    let Place {
        target, project, ..
    } = place;
    let (prompt, options) = if place.resend {
        let prompt = (asked.prompt.clone()).unwrap_or_else(|| target.content.text.clone());
        check_prompt(&prompt)?;
        let options = TurnOptions {
            account_id: Some(target.account_id),
            model: target.content.model.clone(),
            effort: target.content.effort.clone(),
        };
        (prompt, options)
    } else {
        // A reply still being written has nothing to continue from (and its chat is busy).
        if target.status == NodeStatus::Streaming {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "that reply is still being written",
            ));
        }
        let prompt = asked.prompt.clone().expect("send always has a prompt");
        (prompt, asked.options.clone())
    };
    if let Some(e) = &options.effort {
        check_effort(e)?;
    }
    let account = options.account_id.unwrap_or(target.account_id);
    let mode = match asked.new_window {
        Some(mode) => mode,
        None => mode::for_account(&app.store, target.id, account)?,
    };
    let task_list = task_list_id(app, target.id, epoch, account)?;
    let cli = accounts::cli(app, account)?;
    check_mode(cli.driver, mode)?;
    if let Some(why) = drivers::no_command(cli.driver, &prompt) {
        return Err(bad_request(why));
    }
    // Nothing is stored yet: a turn that must wait for the answer leaves no trace.
    let own_settings = folder::for_turn(app, project, cli.driver)?;
    // Precedence: this turn's choice, then the account's default (for Claude the `global/model`
    // setting), then the CLI's own.
    // The setting is checked here too: it was stored before `settings.set` validated it.
    let model = match &options.model {
        Some(m) => Some(m.clone()),
        None => accounts::default_model(app, account)?,
    };
    if let Some(m) = &model {
        // Name the setting when that is where it came from (an old row can hold a bad value).
        let from = if options.model.is_some() {
            ""
        } else {
            "the global/model setting: "
        };
        check_model(m).map_err(|e| bad_request(format!("{from}{}", e.message)))?;
    }

    // Restrict session/history context to the current `/clear` epoch (ADR 0015): after `chat.clear`,
    // `epoch_chain` is empty so the next turn starts fresh with no `--resume` and no replayed
    // pre-clear messages.
    let epoch_chain = clear::epoch_suffix(&place.chain, epoch);
    let last = epoch_chain.last().map(|n| n.id);
    let history = Replay::load(app, Path::new(&project.path), epoch_chain, account)?;
    let tip = (last.map(|id| app.store.get_node(id)).transpose())
        .map_err(internal)?
        .flatten();
    let resume = match (history.session(tip.as_ref()), last) {
        (Some(sid), Some(last)) if !drivers::copies_sessions(cli.driver) => {
            // Used up by the first message that went on from there, also one that failed
            // (`begin_turn`): the session may hold that one.
            let point = app.store.resume_point(last).map_err(internal)?;
            (!place.resend && point.is_some()).then_some(sid)
        }
        (resume, _) => resume,
    };
    let retry = resume.is_some().then(|| history.again(&prompt)).flatten();
    // Where in that session the parent's turn ended (None for rows from before ADR 0009).
    let resume_at = match (&resume, last) {
        (Some(_), Some(id)) => app.store.resume_point(id).map_err(internal)?,
        _ => None,
    };
    let cost_base = match resume.as_deref() {
        Some(sid) => app.store.session_cost_base(sid).map_err(internal)?,
        None => Some(0.0),
    };
    // The process that produced the parent, if still idle with the same settings, is written to
    // instead of spawning (ADR 0009; the turn task looks, so it can wait out a finishing turn).
    // Never for a resend (always a fork), never across a `/clear` boundary (`last` is None), nor
    // without a resume point (a later fork from this node could not cut the session there).
    // After a reply that was stopped, that process has it, but no session to fork from is known to:
    // without the process, the history goes as text. A reply that said nothing yet may never have
    // reached the CLI.
    let stopped = tip.as_ref().filter(|n| {
        n.account_id == account && n.content.end == Some(EndReason::Cancelled) && has_begun(n)
    });
    let reuse = match (last, stopped) {
        _ if place.resend => None,
        (Some(tip), None) => resume_at.is_some().then_some(Reuse { tip, stopped: None }),
        (Some(tip), Some(n)) => {
            let base = match n.claude_session_id.as_deref() {
                Some(sid) => app.store.session_cost_base(sid).map_err(internal)?,
                None => None,
            };
            let stopped = Some((prompt.clone(), base));
            Some(Reuse { tip, stopped })
        }
        (None, _) => None,
    };

    // Linked Views missing from this epoch's context or changed since it last got them: with the
    // client's own attachments they must fit one message's limits. `windows` goes up to the chat's
    // root so a View linked to that stays linked after `/clear`, while `epoch_chain` makes the
    // fresh session receive it.
    let linked = if place.resend {
        vec![]
    } else {
        // By first attempts: what is linked to a message stays linked to its retry.
        let path = app.store.path(target.id).map_err(internal)?;
        let windows: Vec<NodeId> = path.iter().map(|s| s.first).collect();
        // A session that is not resumed has none of them.
        let known = if resume.is_some() { epoch_chain } else { &[] };
        crate::features::views::linked_context(app, project.id, &windows, known)?
    };
    if !linked.is_empty() {
        let own = asked.attachments.iter().map(|(a, _)| a);
        check_attachments(own.chain(linked.iter().map(|(_, a)| a))).map_err(|e| {
            bad_request(format!(
                "with the linked Views added: {} (unlink or trim a linked View)",
                e.message
            ))
        })?;
    }

    let can = drivers::capabilities(cli.driver);
    let kinds = (asked.attachments.iter().map(|(a, _)| a.kind))
        .chain(linked.iter().map(|(_, a)| a.kind))
        .chain((target.content.attachments.iter().filter(|_| place.resend)).map(|a| a.kind));
    if !can.images && kinds.into_iter().any(|k| k == AttachmentKind::Image) {
        return Err(bad_request(
            "this account's CLI takes no images: remove them, or pick another account",
        ));
    }

    let told = if resume.is_some() {
        Told::just(&prompt)
    } else {
        // A message asked again brings what it brought.
        let own = target.content.attachments.iter().filter(|_| place.resend);
        let own = own.filter_map(|a| a.view_id);
        let along = linked.iter().map(|(v, _)| *v).chain(own).collect();
        history.along(along).afresh(&prompt)?
    };

    let setup = Setup {
        cli,
        cwd: PathBuf::from(&project.path),
        model,
        effort: options.effort.clone(),
        purpose: Purpose::Chat { mode },
        chat_key: task_list,
        agent_tools: can.agents && agent_tools::offered(app),
        own_settings,
    };
    Ok(Plan {
        epoch,
        mode,
        prompt,
        options,
        account,
        shell: if place.resend {
            target.content.shell_id
        } else {
            asked.shell
        },
        last,
        linked,
        setup,
        origin: Origin::from(resume, resume_at),
        told,
        retry,
        cost_base,
        reuse,
    })
}

/// The turn's two nodes, and what goes with its message.
struct Stored {
    user: Node,
    assistant: Node,
    attachments: Vec<AttachmentInput>,
    plan_note: Option<(AttachmentId, PlanNote)>,
}

/// Takes `plan.linked`.
fn store(
    app: &App,
    place: &Place,
    plan: &mut Plan,
    new: Vec<(AttachmentInput, u64)>,
    slot: &TurnSlot,
) -> Result<Stored, RpcError> {
    // A turn that starts a window is not found by `node.delete` until that has its first message.
    let _clear_order = app.clear_changes();
    not_hidden(app, place.target.id)?;
    let project = place.project.id;
    let mut with = Attached::default();
    if place.resend {
        with.again(app, &place.target)?;
    }
    for (a, size) in new {
        with.add(app, project, a, size, None)?;
    }
    // `deny_from`: the reply whose owed deny note this turn carries; taken once the user node
    // exists, so a turn that fails before then leaves it owed.
    let (plan_note, deny_from) = match plan.last {
        Some(p) => {
            let goes_on = !place.resend && !place.is_draft && place.head.is_some();
            let (note, deny) = one_time_notes(app, p, plan.account, goes_on)?;
            (note, deny.then_some(p))
        }
        None => (None, None),
    };
    let plan_note = match plan_note {
        Some(n) => Some((
            with.note(app, project, "Plan changes from a side question", n.text())?,
            n,
        )),
        None => None,
    };
    if deny_from.is_some() {
        with.note(app, project, "Side-question denials", DENY_NOTE.to_owned())?;
    }
    for (view_id, a) in std::mem::take(&mut plan.linked) {
        let size = match a.kind {
            AttachmentKind::Image => base64_len(&a.data).unwrap_or(0),
            _ => a.data.len() as u64,
        };
        with.add(app, project, a, size, Some(view_id))?;
    }

    let reply = NodeContent {
        session_epoch: plan.epoch,
        replayed: plan.told.replayed,
        ..Default::default()
    };
    let stored = if place.is_draft {
        send_draft(app, place, plan, with.refs, reply)
    } else {
        store_message(app, place, plan, with.refs, reply, slot)
    };
    let (user, assistant) = stored.inspect_err(|_| {
        if let Some((_, n)) = &plan_note {
            crate::features::plan::return_note(app, n);
        }
    })?;
    // The reply is there from here on, and needs its turn: nothing may fail any more.
    if let Some(reply) = deny_from
        && let Err(e) = app.store.take_deny_note(reply, user.id)
    {
        eprintln!("clerse-daemon: the denials of node {reply} will be told once more: {e}");
    }
    app.emit(
        project,
        Event::NodeCreated {
            node: assistant.clone(),
        },
    );
    Ok(Stored {
        user,
        assistant,
        attachments: with.inputs,
        plan_note,
    })
}

/// A message's attachments: what the CLI gets, and the rows the user node names.
#[derive(Default)]
struct Attached {
    inputs: Vec<AttachmentInput>,
    refs: Vec<AttachmentRef>,
}

impl Attached {
    /// Those of `original`: the same rows, on a new node.
    fn again(&mut self, app: &App, original: &Node) -> Result<(), RpcError> {
        for r in &original.content.attachments {
            if let Some(a) = app.store.get_attachment(r.id).map_err(internal)? {
                self.inputs.push(AttachmentInput {
                    kind: a.attachment.kind,
                    name: a.attachment.name,
                    media_type: a.attachment.media_type,
                    data: a.data,
                });
                self.refs.push(r.clone());
            }
        }
        Ok(())
    }

    /// `view`: the View it is a copy of.
    fn add(
        &mut self,
        app: &App,
        project: ProjectId,
        a: AttachmentInput,
        size: u64,
        view: Option<ViewId>,
    ) -> Result<AttachmentId, RpcError> {
        let r = (app.store)
            .insert_attachment(project, &a, size, view)
            .map_err(internal)?;
        let id = r.id;
        self.refs.push(r);
        self.inputs.push(a);
        Ok(id)
    }

    /// A note of ours to the CLI.
    fn note(
        &mut self,
        app: &App,
        project: ProjectId,
        name: &str,
        data: String,
    ) -> Result<AttachmentId, RpcError> {
        let a = AttachmentInput {
            kind: AttachmentKind::Note,
            name: name.into(),
            media_type: None,
            data,
        };
        let size = a.data.len() as u64;
        self.add(app, project, a, size, None)
    }
}

/// The draft becomes the sent message, with its reply or not at all.
fn send_draft(
    app: &App,
    place: &Place,
    plan: &Plan,
    attachments: Vec<AttachmentRef>,
    reply: NodeContent,
) -> Result<(Node, Node), RpcError> {
    let target = &place.target;
    // Sent, it would rank by its id: an unmarked draft that is not its parent's continuation
    // stays a window of its own.
    if place.head == Some(target.id) && target.parent_id.is_some() {
        mode::ensure_window_head(&app.store, target.id, plan.mode)?;
    }
    // Under the store lock, on the row as it is now: a `chat.update` that landed since
    // `target` was read keeps its fields.
    let sent = |n: &mut Node| {
        n.content.text = plan.prompt.clone();
        n.content.attachments = attachments;
        n.content.model = plan.options.model.clone();
        n.content.effort = plan.options.effort.clone();
        n.account_id = plan.account;
        n.content.permission_mode = Some(plan.mode);
        n.status = NodeStatus::Done;
        crate::features::chat::apply_initial_auto_meta(n, &plan.prompt);
    };
    let (n, reply) = (app.store.send_draft(target.id, sent, reply))
        .map_err(internal)?
        .ok_or_else(|| internal("draft node vanished"))?;
    app.emit(place.project.id, Event::NodeUpdated { node: n.clone() });
    Ok((n, reply))
}

/// A new user node, after its parent or in the place of the message it asks again, with its reply
/// or not at all.
fn store_message(
    app: &App,
    place: &Place,
    plan: &Plan,
    attachments: Vec<AttachmentRef>,
    reply: NodeContent,
    slot: &TurnSlot,
) -> Result<(Node, Node), RpcError> {
    let project = place.project.id;
    let (parent, starts_window) = (place.after(), place.head.is_none());
    let mut content = NodeContent {
        text: plan.prompt.clone(),
        resend_of: place.resend.then_some(place.target.id),
        attachments,
        model: plan.options.model.clone(),
        effort: plan.options.effort.clone(),
        permission_mode: Some(plan.mode),
        session_epoch: plan.epoch,
        shell_id: plan.shell,
        ..Default::default()
    };
    if starts_window && let Some(p) = parent {
        content.branch_head = true;
        content.branch_of = crate::features::chat::next_message(app, p)?;
    }
    // A direct fork / branch turn gets its auto-title (<= 32) and auto-description (<= 200)
    // from its first message (P12, P13).
    if !place.resend && starts_window && parent.is_some() {
        if let Some(t) = crate::features::chat::auto_branch_title(&plan.prompt) {
            content.title = Some(t);
            content.title_by = Some(clerse_protocol::Author::Agent);
        }
        if let Some(d) = crate::features::chat::auto_branch_description(&plan.prompt) {
            content.description = Some(d);
            content.described_by = Some(clerse_protocol::Author::Agent);
        }
    }
    let replaced = if place.resend {
        Some(app.store.standing(place.target.id).map_err(internal)?)
    } else {
        None
    };
    let starts = (starts_window && parent.is_some()).then_some(plan.mode);
    let (n, reply) = (app.store)
        .insert_turn(plan.account, project, parent, content, reply, starts)
        .map_err(internal)?;
    if starts_window {
        slot.in_window(n.id);
    } else if !place.resend
        && let Some(head) = place.head
        && plan.last.is_none()
        && plan.shell.is_none()
    {
        // First message after `/clear`: set initial auto-title (and branch description) on the
        // cleared window head unless the owner already wrote one.
        let mut meta_changed = false;
        let titled = app.store.patch_visible_node(head, |h| {
            let before = (h.content.title.clone(), h.content.description.clone());
            crate::features::chat::apply_initial_auto_meta(h, &plan.prompt);
            meta_changed = (h.content.title.clone(), h.content.description.clone()) != before;
            Ok::<(), RpcError>(())
        });
        match titled {
            Ok(Some(Ok(node))) if meta_changed => app.emit(project, Event::NodeUpdated { node }),
            Ok(_) => {}
            Err(e) => eprintln!("clerse-daemon: could not name chat {head}: {e}"),
        }
    }
    // The attempt that left first, so a client never sees two in one place.
    if let Some(id) = replaced {
        match app.store.get_node(id) {
            Ok(Some(node)) => app.emit(project, Event::NodeUpdated { node }),
            Ok(None) => {}
            // The reply is there, and needs its turn.
            Err(e) => eprintln!("clerse-daemon: could not read node {id}: {e}"),
        }
    }
    app.emit(project, Event::NodeCreated { node: n.clone() });
    if starts_window {
        mode::announce(app, &n, plan.mode);
    }
    Ok((n, reply))
}

/// Starts the turn's task, which has the slot from here on.
fn launch(app: &Arc<App>, place: Place, plan: Plan, stored: Stored, slot: TurnSlot) -> TurnStarted {
    let Stored {
        user, assistant, ..
    } = stored;
    if plan.setup.agent_tools {
        slot.starts_agents(assistant.id);
    }
    let head = place.head.unwrap_or(user.id);
    let turn = Turn {
        cost_base: plan.cost_base,
        plan_note: stored.plan_note,
        reuse: plan.reuse,
        retry: plan.retry,
        ..new_turn(
            app,
            slot,
            assistant.clone(),
            place.root,
            head,
            plan.setup,
            plan.mode,
        )
    };
    let prompt = Prompt {
        text: plan.told.text,
        attachments: stored.attachments,
    };
    run(app, turn, plan.origin, prompt);
    TurnStarted {
        user_node: user,
        assistant_node: assistant,
    }
}

/// A turn that writes `reply`, in a session of its own from its first message on.
fn new_turn(
    app: &Arc<App>,
    slot: TurnSlot,
    reply: Node,
    chat_root: NodeId,
    window_head: NodeId,
    setup: Setup,
    mode: PermissionMode,
) -> Turn {
    let project = reply.project_id;
    Turn {
        cost_base: Some(0.0),
        plan_note: None,
        setup,
        mode,
        reuse: None,
        own_cost: 0.0,
        settling: None,
        resume_at: None,
        asks: Asks::new(app),
        running: Running::new(app, project),
        ctx_deadline: None,
        retry: None,
        resume_miss: false,
        early: HashMap::new(),
        agents: TurnAgents::new(project, reply.id),
        calls: None,
        spawned: None,
        app: app.clone(),
        project_id: project,
        chat_root,
        window_head,
        node: reply,
        cancel: slot.cancel.clone(),
        slot: Some(slot),
    }
}

/// Runs `turn` in a task of its own.
fn run(app: &Arc<App>, turn: Turn, origin: Origin, prompt: Prompt) {
    let (project, reply) = (turn.project_id, turn.node.id);
    in_task(app, project, reply, turn.run(origin, prompt));
}

/// `turn`: a turn that writes `reply`.
fn in_task(
    app: &Arc<App>,
    project: ProjectId,
    reply: NodeId,
    turn: impl Future<Output = ()> + Send + 'static,
) {
    let run = AbortOnDrop(tokio::spawn(turn));
    app.spawn(supervise(app.clone(), project, reply, run));
}

/// Where the reply goes that a CLI writes in a turn it started by itself.
pub(super) struct OwnPlace {
    slot: TurnSlot,
    /// The window it goes on in; `None`: it starts a branch.
    head: Option<NodeId>,
    epoch: u32,
}

/// Why it has no place.
pub(super) enum NoPlace {
    /// Its window runs a turn, which may be about to take this very session.
    Busy,
    /// It may not go on: its chat was deleted, or is no longer in Bypass while the process is, or the user
    /// has said "no" to the folder's settings, which the process has. Or the daemon stops.
    Never,
}

/// The place after the last reply of the session `whose`. The turn runs already, so no limit holds it
/// back; it counts for those that start later. `apart`: not in the window, whatever goes on there.
pub(super) fn own_place(app: &Arc<App>, whose: &Parked, apart: bool) -> Result<OwnPlace, NoPlace> {
    let never = |e: RpcError| {
        eprintln!(
            "clerse-daemon: a turn of the CLI's own has no place: {}",
            e.message
        );
        NoPlace::Never
    };
    let store = &app.store;
    let _clear_order = app.clear_changes();
    not_hidden(app, whose.tip).map_err(never)?;
    let window = store.window_path(whose.tip).map_err(internal);
    let window = window.map_err(never)?.ok_or(NoPlace::Never)?;
    let now = mode::for_cli(store, window.head, whose.setup.cli.driver).map_err(never)?;
    if whose.mode() == PermissionMode::Bypass && now != PermissionMode::Bypass {
        return Err(NoPlace::Never);
    }
    let setup = &whose.setup;
    if setup.cli.driver == Driver::Claude
        && setup.own_settings
        && folder::is_no(app, whose.project_id)
    {
        return Err(NoPlace::Never);
    }
    let tip = store.get_node(whose.tip).map_err(internal).map_err(never)?;
    let epoch = tip.ok_or(NoPlace::Never)?.content.session_epoch;
    let window_epoch = store.window_epoch(window.head).map_err(internal);
    let goes_on = !apart
        && window.stands
        && window_epoch.map_err(never)? == epoch
        && !mode::has_continuation(store, whose.tip).map_err(never)?;
    let head = goes_on.then_some(window.head);
    let slot = app.claim_turn(head, usize::MAX);
    let slot = slot.map_err(|_| match head.is_some_and(|h| app.is_window_busy(h)) {
        true => NoPlace::Busy,
        false => NoPlace::Never,
    })?;
    Ok(OwnPlace { slot, head, epoch })
}

/// The turn that the CLI of `live` has started by itself gets its reply: a message nobody wrote says
/// what `woke` it. An error gives `live` back: nothing goes on in it.
pub(super) fn start_own_turn(
    app: &Arc<App>,
    whose: Parked,
    place: OwnPlace,
    woke: &Woke,
    live: Live,
) -> Result<(), (RpcError, Box<Live>)> {
    let turn = match own_turn(app, whose, place, woke) {
        Ok(turn) => turn,
        Err(e) => return Err((e, Box::new(live))),
    };
    in_task(app, turn.project_id, turn.node.id, turn.go_on(live));
    Ok(())
}

/// Stores that turn's message and its reply, which nothing may follow that can fail: it would stay
/// `streaming`.
fn own_turn(app: &Arc<App>, whose: Parked, place: OwnPlace, woke: &Woke) -> Result<Turn, RpcError> {
    let OwnPlace { slot, head, epoch } = place;
    let (project, mode) = (whose.project_id, whose.mode());
    let text = woke_words(woke);
    let mut content = NodeContent {
        text: text.clone(),
        woken: true,
        model: whose.setup.model.clone(),
        effort: whose.setup.effort.clone(),
        permission_mode: Some(mode),
        session_epoch: epoch,
        ..Default::default()
    };
    if head.is_none() {
        content.branch_head = true;
        content.branch_of = crate::features::chat::next_message(app, whose.tip)?;
        content.title = crate::features::chat::auto_branch_title(&text);
        content.title_by = Some(clerse_protocol::Author::Agent);
    }
    let tip = app.store.get_node(whose.tip).map_err(internal)?;
    let cost_base = match tip.and_then(|n| n.claude_session_id) {
        Some(sid) => app.store.session_cost_base(&sid).map_err(internal)?,
        None => None,
    };
    // As in `store`: `node.delete` does not find a turn that starts a window before its first message.
    let _clear_order = app.clear_changes();
    not_hidden(app, whose.tip)?;
    let reply = NodeContent {
        session_epoch: epoch,
        ..Default::default()
    };
    let (account, starts) = (whose.setup.cli.account, head.is_none().then_some(mode));
    let (message, reply) = (app.store)
        .insert_turn(account, project, Some(whose.tip), content, reply, starts)
        .map_err(internal)?;
    if head.is_none() {
        slot.in_window(message.id);
    }
    for node in [&message, &reply] {
        app.emit(project, Event::NodeCreated { node: node.clone() });
    }
    if head.is_none() {
        mode::announce(app, &message, mode);
    }
    if whose.setup.agent_tools {
        slot.starts_agents(reply.id);
    }
    let head = head.unwrap_or(message.id);
    Ok(Turn {
        cost_base,
        ..new_turn(app, slot, reply, whose.chat_root, head, whose.setup, mode)
    })
}

fn woke_words(woke: &Woke) -> String {
    match woke {
        Woke::Task {
            shell,
            title,
            failed,
        } => {
            let what = if *shell { "Command" } else { "Agent" };
            let end = if *failed { "failed" } else { "finished" };
            format!("{what} \u{201c}{title}\u{201d} {end}")
        }
        Woke::Unknown => "Claude went on by itself".into(),
    }
}

/// What a reply asks an agent to do.
pub(crate) struct AgentTask {
    pub reply: NodeId,
    /// What the turn of that reply runs with.
    pub by: Setup,
    /// Its tool call.
    pub call: String,
    pub name: String,
    pub task: String,
    pub account: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Starts an agent for a reply (`spawn_agent`, ADR 0031): a chat of its own, in the same folder, with
/// one message and one turn. As in [`begin_turn`], nothing is stored before all that can be refused has
/// been.
pub(crate) fn start_agent_turn(app: &Arc<App>, asked: AgentTask) -> Result<Agent, RpcError> {
    check_prompt(&asked.task)?;
    if let Some(m) = &asked.model {
        check_model(m)?;
    }
    if let Some(e) = &asked.effort {
        check_effort(e)?;
    }
    let cli = accounts::cli(app, asked.account)?;
    check_mode(cli.driver, AGENT_MODE)?;
    let parent = (app.store.get_node(asked.reply).map_err(internal)?)
        .ok_or_else(|| not_found("the reply that asked for it is gone"))?;
    agents::refuse_agents_chat(&parent)?; // an agent starts none
    let project = (app.store.get_project(parent.project_id).map_err(internal)?)
        .ok_or_else(|| not_found("the workspace is gone"))?;
    // `None`: the question is asked at the reply that starts it, and only its CLI waits for that.
    let own_settings = folder::for_agent(app, &project, cli.driver)?;
    let slot = app.claim_agent(parent.id, max_agents(app))?; // any early return frees it

    let agent = Agent {
        id: 0, // the store gives it, and the chat
        project_id: parent.project_id,
        chat_id: 0,
        parent_node_id: parent.id,
        parent_agent_id: None,
        tool_call_id: asked.call,
        child_node_id: None,
        description: asked.name,
        agent_type: None,
        model: asked.model.clone(),
        account_id: Some(asked.account),
        effort: asked.effort.clone(),
        status: AgentStatus::Running,
        stuck: own_settings.is_none().then(|| spawned::ASKS_FOLDER.into()),
        asks_folder: own_settings.is_none(),
        tool_call_count: 0,
        recent_tools: vec![],
        steps: vec![],
        answer: None,
        started_at: now_ms(),
        ended_at: None,
    };
    let task = NodeContent {
        text: asked.task.clone(),
        model: asked.model.clone(),
        effort: asked.effort.clone(),
        permission_mode: Some(AGENT_MODE),
        ..Default::default()
    };
    let (agent, task, reply) =
        (app.store.insert_agent(&agent, task, NodeContent::default())).map_err(internal)?;
    slot.in_window(task.id);
    for node in [&task, &reply] {
        app.emit(node.project_id, Event::NodeCreated { node: node.clone() });
    }
    app.emit(
        agent.project_id,
        Event::AgentUpdated {
            agent: agent.clone(),
        },
    );

    let other_cli = cli.driver != asked.by.cli.driver;
    let setup = Setup {
        cli,
        cwd: asked.by.cwd,
        model: asked.model,
        effort: asked.effort,
        purpose: Purpose::Chat { mode: AGENT_MODE },
        chat_key: task_list_of(task.id, task.created_at, 0),
        agent_tools: false,
        own_settings: own_settings == Some(true),
    };
    let turn = Turn {
        spawned: Some(Spawned::new(agent.clone(), other_cli)),
        ..new_turn(app, slot, reply, task.id, task.id, setup, AGENT_MODE)
    };
    let prompt = Prompt {
        text: format!("{AGENT_NOTE}\n\n{}", asked.task),
        attachments: vec![],
    };
    run(app, turn, Origin::New, prompt);
    Ok(agent)
}

/// Waits for the turn task. If it panicked, the node must not stay `streaming` forever
/// (`Turn`'s drop already freed its slot, killed the process group, and ended what earlier turns had
/// left in it, while unwinding).
async fn supervise(app: Arc<App>, project_id: ProjectId, node_id: NodeId, mut run: AbortOnDrop) {
    let Err(e) = (&mut run.0).await else { return };
    eprintln!("clerse-daemon: turn task for node {node_id} died: {e}");
    app.stop_agents(node_id);
    agents::settle(&app, node_id, AgentStatus::Failed);
    let Ok(Some(mut n)) = app.store.get_node(node_id) else {
        return;
    };
    if n.status != NodeStatus::Streaming {
        return spawned::settle(&app, &n);
    }
    let msg = format!("turn task failed: {e}");
    n.status = NodeStatus::Error;
    n.content.error = Some(msg.clone());
    n.content.end = Some(EndReason::Internal);
    cancel_pending(&mut n.content);
    end_thinking(&mut n.content, now_ms());
    n.content.finished_at = Some(now_ms().max(n.created_at));
    if let Err(e) = app.store.save_node(&n) {
        eprintln!("clerse-daemon: could not save node {node_id}: {e}");
    }
    spawned::settle(&app, &n);
    app.emit(
        project_id,
        Event::Error {
            node_id: Some(node_id),
            message: msg,
            reason: Some(EndReason::Internal),
        },
    );
    reply::tell_late(&app, n);
}

pub(crate) fn setting_str(app: &App, key: &str) -> Option<String> {
    let v = app.store.get_setting("global", key).ok().flatten()?;
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// One-time notes for a turn continuing from `parent` (never across a `/clear` boundary: the
/// caller passes the last node of this epoch), shown on the bubble too: a btw changed this
/// branch's plan since Claude last spoke, and/or this is the first turn on a
/// branch made from a btw whose tools the CLI denied (its resumed transcript shows the denials).
/// The deny note belongs to the btw branch's own window: only a turn that `continues_window`
/// carries it; a plain branch, fork, retry or edit off the btw's reply leaves it pending. It is
/// only read here (true when owed): the caller takes it with the user node that carries it
/// (`Store::take_deny_note`).
fn one_time_notes(
    app: &App,
    parent: NodeId,
    account: AccountId,
    continues_window: bool,
) -> Result<(Option<PlanNote>, bool), RpcError> {
    let plan = crate::features::plan::take_note(app, parent, account);
    let deny = continues_window && app.store.deny_note_owed(parent).map_err(internal)?;
    Ok((plan, deny))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chat of two messages with their replies: the app, and the four nodes.
    fn chat() -> (tempfile::TempDir, Arc<App>, [NodeId; 4]) {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/tmp/turns", "demo").unwrap().id;
        let mut parent = None;
        let nodes = [Role::User, Role::Assistant, Role::User, Role::Assistant].map(|role| {
            let content = NodeContent {
                text: "hi".into(),
                ..Default::default()
            };
            let n = store.insert_node(project, parent, role, NodeStatus::Done, content);
            parent = Some(n.unwrap().id);
            parent.unwrap()
        });
        (dir, App::for_test(store), nodes)
    }

    /// The reply ends, and says so, between the look at it and the claim of its window.
    #[tokio::test]
    async fn a_reply_that_ended_just_before_the_claim_is_not_being_written() {
        let (_dir, app, nodes) = chat();
        let mut reply = app.store.get_node(nodes[3]).unwrap().unwrap();
        reply.status = NodeStatus::Streaming;
        app.store.save_node(&reply).unwrap();
        let asked = Request {
            node_id: reply.id,
            prompt: Some("go on".into()),
            resend: false,
            new_window: None,
            shell: None,
            options: TurnOptions::default(),
            attachments: vec![],
        };
        let send = |ends: Option<&Node>| {
            let (mut place, wrong) = find(&app, &asked).unwrap();
            if let Some(reply) = ends {
                app.store.save_node(reply).unwrap();
            }
            let (_slot, epoch) = claim(&app, &mut place, wrong).unwrap();
            plan(&app, &place, epoch, &asked).map(|_| ())
        };
        assert_eq!(send(None).unwrap_err().code, ErrorCode::Busy);
        reply.status = NodeStatus::Done;
        send(Some(&reply)).unwrap();
    }

    /// A turn that goes on in a session needs the last reply, not the chat: v0.1.0 read all of it
    /// twice for each turn, and the process stayed as large as that.
    #[tokio::test]
    async fn a_turn_in_a_long_chat_needs_no_more_memory_than_in_a_short_one() {
        let need = |replies: usize| {
            let dir = tempfile::tempdir().unwrap();
            let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
            let project = store.add_project("/tmp/turns", "demo").unwrap().id;
            let mut last = None;
            for role in [Role::User, Role::Assistant].repeat(replies) {
                let content = NodeContent {
                    text: "a word ".repeat(500),
                    ..Default::default()
                };
                let n = store.insert_node(project, last, role, NodeStatus::Done, content);
                let mut n = n.unwrap();
                n.claude_session_id = (role == Role::Assistant).then(|| "s".into());
                store.save_node(&n).unwrap();
                last = Some(n.id);
            }
            let app = App::for_test(store);
            let asked = Request {
                node_id: last.unwrap(),
                prompt: Some("go on".into()),
                resend: false,
                new_window: None,
                shell: None,
                options: TurnOptions::default(),
                attachments: vec![],
            };
            let (plan, peak) = crate::memory::counted::peak(|| {
                let (mut place, wrong) = find(&app, &asked).unwrap();
                let (_slot, epoch) = claim(&app, &mut place, wrong).unwrap();
                plan(&app, &place, epoch, &asked).unwrap()
            });
            assert!(matches!(plan.origin, Origin::Fork { .. }));
            // The history is there when that session is gone.
            let again = plan.retry.unwrap().told(&app, vec![]).unwrap().text;
            assert_eq!(again.matches("Assistant: a word").count(), replies);
            peak
        };
        let (short, long) = (need(3), need(40)); // 300 KB of text
        assert!(long < short + 20_000, "{short} -> {long} bytes");
    }

    fn count(app: &App, node: NodeId) -> usize {
        app.store.subtree(node).unwrap().len()
    }

    #[tokio::test]
    async fn a_retry_that_gets_no_reply_leaves_the_old_attempt_in_its_place() {
        let (_dir, app, [_, first_reply, message, _]) = chat();
        app.store.refuse_replies();
        let mut events = app.events.subscribe();
        assert!(resend_turn(&app, message, Some("again".into())).is_err());
        assert_eq!(app.store.standing(message).unwrap(), message);
        assert_eq!(
            count(&app, first_reply),
            3,
            "and no attempt without a reply"
        );
        assert!(events.try_recv().is_err(), "nothing has happened");
    }

    /// Else the message is in the chat without a reply, and again in the text box it came from.
    #[tokio::test]
    async fn a_message_that_gets_no_reply_is_not_stored() {
        let (_dir, app, [_, reply, message, answer]) = chat();
        let project = app.store.get_node(reply).unwrap().unwrap().project_id;
        let (user, draft) = (Role::User, NodeStatus::Draft);
        let draft = (app.store).insert_node(project, Some(reply), user, draft, Default::default());
        let draft = draft.unwrap();
        app.store.refuse_replies();
        let before = app.store.list_visible_nodes(project).unwrap();
        let mut events = app.events.subscribe();
        // On in the chat, a new branch, and a branch that was made before.
        for (node_id, new_window) in [
            (answer, None),
            (answer, Some(PermissionMode::Bypass)),
            (draft.id, None),
        ] {
            let asked = Request {
                node_id,
                prompt: Some("go on".into()),
                resend: false,
                new_window,
                shell: None,
                options: TurnOptions::default(),
                attachments: vec![],
            };
            assert!(begin_turn(&app, asked).is_err());
        }
        assert_eq!(app.store.list_visible_nodes(project).unwrap(), before);
        assert_eq!(count(&app, message), 2);
        assert!(events.try_recv().is_err(), "nothing has happened");
    }

    /// Another client deletes the branch while a send from the middle of it makes a new window.
    #[tokio::test]
    async fn a_turn_is_not_stored_in_a_branch_that_was_deleted_meanwhile() {
        let (_dir, app, [_, reply, message, answer]) = chat();
        let next = {
            let n = app.store.get_node(answer).unwrap().unwrap();
            let done = NodeStatus::Done;
            (app.store).insert_node(n.project_id, Some(answer), Role::User, done, n.content)
        };
        next.unwrap(); // so that a send from `answer` starts a window
        let asked = Request {
            node_id: answer,
            prompt: Some("a branch".into()),
            resend: false,
            new_window: None,
            shell: None,
            options: TurnOptions::default(),
            attachments: vec![],
        };
        let (mut place, wrong) = find(&app, &asked).unwrap();
        assert!(place.head.is_none());
        let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
        let mut plan = plan(&app, &place, epoch, &asked).unwrap();
        (crate::features::chat::delete_branch(&app, message).await).expect("it sees no turn there");
        let Err(e) = store(&app, &place, &mut plan, asked.attachments, &slot) else {
            panic!("a turn in a deleted branch");
        };
        assert_eq!(e.code, ErrorCode::NotFound);
        assert_eq!(count(&app, reply), 4);
    }

    #[test]
    fn a_btw_branch_turn_carries_both_one_time_notes_once_and_only_its_own_window_takes_the_deny_note()
     {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = store.add_project("/tmp/notes", "demo").unwrap();
        let app = App::for_test(store);
        let node = |parent, role| {
            app.store
                .insert_node(p.id, parent, role, NodeStatus::Done, NodeContent::default())
                .unwrap()
                .id
        };
        let root = node(None, Role::User);
        let reply = node(Some(root), Role::Assistant);
        let btw_user = node(Some(reply), Role::User);
        let btw_reply = node(Some(btw_user), Role::Assistant);
        let aside = app
            .store
            .insert_aside(p.id, Some(reply), None, "q")
            .unwrap();
        app.store.set_aside_branch(aside.id, btw_user).unwrap();
        app.store.set_aside_deny_note(aside.id, true).unwrap();
        let plan_note = |app: &App| {
            app.store
                .update_plan(btw_reply, |_, note| {
                    *note = Some("Task #1 is now pending".into());
                    true
                })
                .unwrap();
        };
        plan_note(&app);
        // (plan note carried, deny note owed)
        let notes = |continues| {
            let (plan, deny) = one_time_notes(&app, btw_reply, 1, continues).unwrap();
            (plan.is_some(), deny)
        };
        // A turn that starts a window of its own (branch, fork, retry) gets the plan note only.
        assert_eq!(notes(false), (true, false));
        plan_note(&app);
        // The btw branch's own first turn: both notes in one turn...
        assert_eq!(notes(true), (true, true));
        // ...the plan note taken as it is read; the deny note only by the user node that
        // carries it (R-F2d: a turn that fails before its node exists leaves it owed).
        assert_eq!(notes(true), (false, true));
        let first = node(Some(btw_reply), Role::User);
        assert!(app.store.take_deny_note(btw_reply, first).unwrap());
        // Each sent once.
        assert_eq!(notes(true), (false, false));
        // R-F2d: the turn that took it is deleted: the next one on the reply resumes the same
        // transcript, denials included, so it owes the note again.
        app.store.soft_delete_node(first).unwrap();
        assert_eq!(notes(true), (false, true));
    }

    #[test]
    fn model_names_are_one_plain_token() {
        for ok in ["opus", "claude-haiku-5-5", "a".repeat(100).as_str()] {
            assert!(check_model(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "-p",
            "--help",
            "a b",
            "a\nb",
            "a\tb",
            "a".repeat(101).as_str(),
        ] {
            assert_eq!(
                check_model(bad).unwrap_err().code,
                ErrorCode::BadRequest,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_cli_is_only_started_in_a_mode_it_has() {
        for mode in [PermissionMode::Auto, PermissionMode::Bypass] {
            check_mode(Driver::Claude, mode).unwrap();
            check_mode(Driver::Codex, mode).unwrap();
            let refused = check_mode(Driver::Unknown, mode).unwrap_err();
            assert_eq!(refused.code, ErrorCode::BadRequest);
        }
    }
}
