use crate::data::store::{NewBranch, Step};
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
pub(in crate::execution) use own::{NoPlace, OwnPlace, own_place, start_own_turn};
use plan::{DENY_NOTE, Plan, one_time_notes, plan, task_list_of};
pub(crate) use plan::{root_of, setting_str, task_list_id};
use store::{Stored, store};

/// `not_found` for a node in a deleted branch.
pub(crate) fn not_hidden(app: &App, id: NodeId) -> Result<(), RpcError> {
    if app.store.is_hidden(id).map_err(internal)? {
        return Err(not_found(format!("node {id} is in a deleted branch")));
    }
    Ok(())
}

pub(crate) const MAX_TURNS: u64 = 12;
const DEFAULT_TURNS: u64 = 10;

/// The default too (ADR 0031).
pub(crate) const MAX_AGENTS: u64 = 3;

/// Whatever the chat's own mode is (ADR 0031).
pub(crate) const AGENT_MODE: PermissionMode = PermissionMode::Auto;

/// Not stored: the user sees the task.
const AGENT_NOTE: &str = "You were started by another chat. Your last message is returned to it.";

/// `global/max_agents`; 0: no chat can start one.
pub(crate) fn max_agents(app: &App) -> Result<usize, RpcError> {
    let set: Option<u64> = app.store.global("max_agents").map_err(internal)?;
    Ok(set.map_or(MAX_AGENTS, |n| n.min(MAX_AGENTS)) as usize)
}

/// `global/max_concurrent_turns` (ADR 0008).
fn max_turns(app: &App) -> Result<usize, RpcError> {
    let set: Option<u64> = (app.store.global("max_concurrent_turns")).map_err(internal)?;
    Ok(set.unwrap_or(DEFAULT_TURNS).clamp(1, MAX_TURNS) as usize)
}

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

/// A new branch in `mode` under `parent_id`.
/// Start a turn as a brand-new window `branch` under `parent_id` (used by `aside.branch`'s
pub(crate) fn start_branch_turn(
    app: &Arc<App>,
    parent_id: NodeId,
    prompt: String,
    options: TurnOptions,
    branch: NewBranch,
) -> Result<TurnStarted, RpcError> {
    check_prompt(&prompt)?;
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    let asked = Request {
        node_id: parent_id,
        prompt: Some(prompt),
        resend: false,
        new_window: Some(branch),
        shell: None,
        options,
        attachments: vec![],
        send_id: None,
    };
    begin_turn(app, asked)
}

/// `report`, the daemon's own words, says how `shell` ended.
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

/// A new sibling that stands in the place of the sent message `node_id` (ADR 0024).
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

/// Puts attempt `node_id` back in its message's place (ADR 0024) once the turn that runs in its
/// window is stopped.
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

const BEFORE_CLEAR: &str = "that message is from before /clear: make a branch from it instead";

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

struct Request {
    /// The assistant reply to go on from, or a draft; `resend`: the sent message to ask again.
    node_id: NodeId,
    /// `None` only in a resend: the original's text.
    prompt: Option<String>,
    resend: bool,
    /// The turn starts a branch in this mode.
    /// The turn starts this branch of its own, whatever follows `node_id`.
    new_window: Option<NewBranch>,
    /// The message says how this shell ended; nobody wrote it.
    shell: Option<ShellId>,
    /// None set in a resend: the original's.
    options: TurnOptions,
    /// With their decoded sizes. A resend has the original's.
    attachments: Vec<(AttachmentInput, u64)>,
    send_id: Option<u64>,
}

/// No node is stored before all that can be refused has been: it would stay `streaming`.
fn begin_turn(app: &Arc<App>, asked: Request) -> Result<TurnStarted, RpcError> {
    let (mut place, wrong) = find(app, &asked)?;
    let (slot, epoch) = claim(app, &mut place, wrong)?;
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

struct Place {
    target: Node,
    project: Project,
    root: NodeId,
    /// [`crate::data::store::Store::context`], without the new message.
    chain: Vec<Step>,
    /// The head of the window it goes on in; `None`: it starts one.
    head: Option<NodeId>,
    resend: bool,
    /// `target` is the message itself, not sent until now.
    is_draft: bool,
}

impl Place {
    fn after(&self) -> Option<NodeId> {
        if self.resend {
            self.target.parent_id
        } else {
            Some(self.target.id)
        }
    }
}

/// Also why nothing can be sent there: [`claim`] says so, since "busy" wins.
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
    // A send in an archived canvas restores it, even one refused as busy.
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

/// One turn per window, a few windows at once (ADR 0008). What is read here nothing else can change
/// until the slot is free.
fn claim(
    app: &Arc<App>,
    place: &mut Place,
    wrong: Option<RpcError>,
) -> Result<(TurnSlot, u32), RpcError> {
    let (slot, epoch) = {
        // A `chat.clear` is over before the epoch is read, or finds this window busy.
        let _clear_order = app.clear_changes();
        if wrong.is_none()
            && !place.resend
            && !place.is_draft
            && mode::has_continuation(&app.store, place.target.id)?
        {
            // Another message may have gone on from there, and been answered, since `find` looked.
            place.head = None;
        }
        let slot = app.claim_turn(place.head, max_turns(app)?)?;
        not_hidden(app, place.target.id)?;
        if place.target.status == NodeStatus::Streaming {
            // Its turn may have ended since `find` read it.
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
        // The turn goes on its window's line; a replaced attempt itself can be asked again.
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
