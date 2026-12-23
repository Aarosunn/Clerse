//! Starting a turn (`turn.send`, `turn.resend`, `turn.restore`): check the request, claim the
//! window's slot, plan what the CLI is told, store the nodes, and launch the [`Turn`].

use crate::data::store::Step;
use crate::drivers;
use crate::drivers::Origin;
use crate::errors::{bad_request, internal, not_found};
use crate::features::agents;
use crate::features::attachments::check_attachments;
use crate::features::mode;
use crate::{App, STOP_WAIT, TurnSlot};
use clerse_protocol::{
    AttachmentInput, Event, Node, NodeId, NodeStatus, PermissionMode, Project, Role, RpcError,
    ShellId, TurnOptions, TurnStarted,
};
use std::sync::Arc;

mod checks;
mod launch;
mod own;
mod plan;
mod store;
pub use checks::check_model;
use checks::{check_effort, check_mode};
pub(crate) use checks::{check_options, check_prompt};
use launch::{in_task, launch, new_turn, run};
pub(crate) use own::{AgentTask, start_agent_turn};
pub(in crate::execution) use own::{NoPlace, own_place, start_own_turn};
use plan::{DENY_NOTE, Plan, one_time_notes, plan, task_list_of};
pub(crate) use plan::{root_of, setting_str, task_list_id};
use store::{Stored, store};

/// `not_found` for a node in a deleted branch: nothing grows there until it is restored.
pub(crate) fn not_hidden(app: &App, id: NodeId) -> Result<(), RpcError> {
    if app.store.is_hidden(id).map_err(internal)? {
        return Err(not_found(format!("node {id} is in a deleted branch")));
    }
    Ok(())
}

/// The most `global/max_concurrent_turns` can be set to.
pub(crate) const MAX_TURNS: u64 = 12;
const DEFAULT_TURNS: u64 = 10;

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

/// `global/max_concurrent_turns`: 1 to [`MAX_TURNS`] (ADR 0008).
fn max_turns(app: &App) -> usize {
    app.store
        .get_setting("global", "max_concurrent_turns")
        .ok()
        .flatten()
        .and_then(|v| v.as_u64())
        .unwrap_or(DEFAULT_TURNS)
        .clamp(1, MAX_TURNS) as usize
}

/// `turn.send`: validate, create the user + assistant nodes, start the turn in the background.
pub fn start_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: String,
    options: TurnOptions,
    attachments: Vec<AttachmentInput>,
    send_id: u64,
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
        send_id: Some(send_id),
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
        send_id: None,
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
        send_id: None,
    };
    begin_turn(app, asked)
}

/// `turn.resend`: ask the sent user node `node_id` again as a new sibling turn, which stands in
/// its place in its window (ADR 0024).
pub fn resend_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: Option<String>,
    options: TurnOptions,
    send_id: u64,
) -> Result<TurnStarted, RpcError> {
    if let Some(p) = &prompt {
        check_prompt(p)?;
    }
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    let asked = Request {
        node_id,
        prompt,
        resend: true,
        new_window: None,
        shell: None,
        options,
        attachments: vec![],
        send_id: Some(send_id),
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
    /// In a resend without any: the original's.
    options: TurnOptions,
    /// New ones, with their decoded sizes. A resend has the original's.
    attachments: Vec<(AttachmentInput, u64)>,
    /// The client's request, for `NodeContent::send_id`.
    send_id: Option<u64>,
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
    let stored = store(app, &mut place, &mut plan, asked.attachments, &slot)?;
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
        crate::features::projects::restore_on_send(app, &project)?;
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
        if wrong.is_none()
            && !place.resend
            && !place.is_draft
            && mode::has_continuation(&app.store, place.target.id)?
        {
            // Another message may have gone on from there, and been answered, since `find` looked.
            place.head = None;
        }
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

#[cfg(test)]
mod tests;
