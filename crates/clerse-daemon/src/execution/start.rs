use crate::data::store::{NewAttachment, NewBranch, Step};
use crate::drivers::Folders;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::catch_up::{Caught, catch_up};
use crate::features::agents;
use crate::features::attachments::checked;
use crate::features::canvas_chats::{self, WordsOf};
use crate::features::links;
use crate::features::mode;
use crate::features::projects;
use crate::features::saved_prompts::{self, ReadPrompt, ToSend};
use crate::{App, STOP_WAIT, TurnSlot};
use clerse_protocol::{
    AttachmentInput, ErrorCode, Event, Node, NodeId, NodeStatus, PermissionMode, Project, Role,
    RpcError, SavedPromptId, ShellId, TurnOptions, TurnStarted, Writer,
};
use std::sync::Arc;

mod checks;
mod launch;
mod message;
mod own;
mod plan;
mod store;
pub(crate) use checks::check_model;
use checks::{check_effort, check_mode};
pub(crate) use checks::{check_options, check_prompt};
use launch::{in_task, launch, new_turn, run};
use message::Written;
pub(crate) use message::{
    NOTE_OF_CLERSE, WHO_WROTE_IT, account_of_next, another_chat, folder_question, not_the_user,
    start_message_turn,
};
pub(crate) use own::{AgentTask, start_agent_turn};
pub(in crate::execution) use own::{NoPlace, OwnPlace, own_place, phone_place, start_own_turn};
use plan::{DENY_NOTE, Plan, mode_now, one_time_notes, plan, task_list_of};
pub(crate) use plan::{root_of, setting_str, task_list_id};
use store::{Stored, store};

pub(crate) fn not_hidden(app: &App, id: NodeId) -> Result<(), RpcError> {
    if app.store.is_hidden(id).map_err(internal)? {
        return Err(not_found(format!("node {id} is in a deleted branch")));
    }
    Ok(())
}

pub(crate) const MAX_TURNS: u64 = 12;
const DEFAULT_TURNS: u64 = 10;

pub(crate) const MAX_AGENTS_IN_CHAT: u64 = 10;
const DEFAULT_AGENTS_IN_CHAT: u64 = 3;
pub(crate) const MAX_AGENTS_IN_ALL: u64 = 30;
const DEFAULT_AGENTS_IN_ALL: u64 = 10;

/// Whatever the chat's own mode is (ADR 0031).
pub(crate) const AGENT_MODE: PermissionMode = PermissionMode::Auto;

const AGENT_NOTE: &str = "You were started by another chat and go on also when its reply is over. \
     It fetches your last message.";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AgentLimits {
    pub in_chat: usize,
    pub in_all: usize,
}

impl AgentLimits {
    pub(crate) fn starts_none(self) -> bool {
        self.in_chat == 0 || self.in_all == 0
    }
}

pub(crate) fn agent_limits(app: &App) -> Result<AgentLimits, RpcError> {
    let limit = |key, default, max| -> Result<usize, RpcError> {
        let set: Option<u64> = app.store.global(key).map_err(internal)?;
        Ok(set.unwrap_or(default).min(max) as usize)
    };
    Ok(AgentLimits {
        in_chat: limit(
            "max_agents_per_chat",
            DEFAULT_AGENTS_IN_CHAT,
            MAX_AGENTS_IN_CHAT,
        )?,
        in_all: limit("max_agents", DEFAULT_AGENTS_IN_ALL, MAX_AGENTS_IN_ALL)?,
    })
}

fn max_turns(app: &App) -> Result<usize, RpcError> {
    let set: Option<u64> = (app.store.global("max_concurrent_turns")).map_err(internal)?;
    Ok(set.unwrap_or(DEFAULT_TURNS).clamp(1, MAX_TURNS) as usize)
}

pub(crate) fn start_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: String,
    options: TurnOptions,
    attachments: Vec<AttachmentInput>,
    send_id: u64,
    goes_on: bool,
) -> Result<TurnStarted, RpcError> {
    check_prompt(&prompt)?;
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    let attachments = checked(attachments)?;
    let asked = Request {
        node_id,
        words: Words::Send(prompt),
        new_window: None,
        shell: None,
        options,
        attachments,
        send_id: Some(send_id),
        goes_on,
    };
    begin_turn(app, asked)
}

pub(crate) fn start_saved_turn(
    app: &Arc<App>,
    id: SavedPromptId,
    options: TurnOptions,
    send_id: u64,
) -> Result<TurnStarted, RpcError> {
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    begin_turn(app, saved_message(app, id, options, send_id)?)
}

fn saved_message(
    app: &App,
    id: SavedPromptId,
    options: TurnOptions,
    send_id: u64,
) -> Result<Request, RpcError> {
    let ToSend {
        text,
        read,
        attachments,
        after,
    } = saved_prompts::to_send(app, id)?;
    Ok(Request {
        node_id: after,
        words: Words::Saved(text, read),
        new_window: None,
        shell: None,
        options,
        attachments,
        send_id: Some(send_id),
        goes_on: true,
    })
}

pub(crate) fn start_branch_turn(
    app: &Arc<App>,
    parent_id: NodeId,
    prompt: String,
    options: TurnOptions,
    attachments: Vec<NewAttachment>,
    branch: NewBranch,
) -> Result<TurnStarted, RpcError> {
    check_prompt(&prompt)?;
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    let asked = Request {
        node_id: parent_id,
        words: Words::Send(prompt),
        new_window: Some(branch),
        shell: None,
        options,
        attachments,
        send_id: None,
        goes_on: false,
    };
    begin_turn(app, asked)
}

pub(crate) fn start_shell_turn(
    app: &Arc<App>,
    node_id: NodeId,
    report: String,
    options: TurnOptions,
    shell: ShellId,
) -> Result<TurnStarted, RpcError> {
    let asked = Request {
        node_id,
        words: Words::Send(report),
        new_window: None,
        shell: Some(shell),
        options,
        attachments: vec![],
        send_id: None,
        goes_on: false,
    };
    begin_turn(app, asked)
}

pub(crate) fn resend_turn(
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
        words: Words::Resend(prompt),
        new_window: None,
        shell: None,
        options,
        attachments: vec![],
        send_id: Some(send_id),
        goes_on: false,
    };
    begin_turn(app, asked)
}

pub(crate) async fn restore_attempt(app: &Arc<App>, node_id: NodeId) -> Result<Node, RpcError> {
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
            let _order = app.clear_changes();
            not_hidden(app, node_id)?;
            let head = mode::window_head(&app.store, node_id)?;
            if node.content.session_epoch != app.store.window_epoch(head).map_err(internal)? {
                return Err(bad_request(BEFORE_CLEAR));
            }
            let stands = app.store.standing(node_id).map_err(internal)? == node_id;
            if stands || !app.is_window_busy(head)? {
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

enum Words {
    Send(String),
    Saved(String, ReadPrompt),
    Resend(Option<String>),
    Message(String, Written),
}

struct Request {
    node_id: NodeId,
    words: Words,
    new_window: Option<NewBranch>,
    shell: Option<ShellId>,
    options: TurnOptions,
    attachments: Vec<NewAttachment>,
    send_id: Option<u64>,
    goes_on: bool,
}

impl Request {
    fn words_of(&self) -> WordsOf {
        match &self.words {
            Words::Message(_, written) if written.by.writer != Writer::Owner => WordsOf::Another,
            _ if self.shell.is_some() => WordsOf::Shell,
            Words::Send(_) | Words::Saved(..) | Words::Resend(_) | Words::Message(..) => {
                WordsOf::User
            }
        }
    }
}

fn begin_turn(app: &Arc<App>, mut asked: Request) -> Result<TurnStarted, RpcError> {
    let (mut place, wrong) = find(app, &asked)?;
    let folders = match &wrong {
        Some(wrong) => Err(wrong.clone()),
        None => {
            links::settle_and_tell(app, place.project.id, Some(place.target.id));
            Folders::now(app, &place.project, place.target.id)
        }
    };
    if folders.is_ok() {
        projects::restore_on_send(app, &place.project)?;
    }
    let (slot, epoch) = claim(app, &mut place, wrong)?;
    let mut plan = plan(app, &place, epoch, &asked, folders?)?;
    canvas_chats::turn_starts(app, place.root, asked.words_of())?;
    if place.goes_on_in_its_window()
        && let Some((end, caught)) = catch_up(app, &place.project, &place.target)
    {
        asked.node_id = end;
        place = Place {
            head: place.head,
            caught: Some(caught),
            ..find(app, &asked)?.0
        };
        plan = self::plan(app, &place, epoch, &asked, plan.setup.folders)?;
    }
    let stored = store_planned(app, &mut place, &mut plan, asked, &slot)?;
    Ok(launch(app, place, plan, stored, slot))
}

fn store_planned(
    app: &App,
    place: &mut Place,
    plan: &mut Plan,
    asked: Request,
    slot: &TurnSlot,
) -> Result<Stored, RpcError> {
    let _mode_order = app.mode_changes();
    let _clear_order = app.clear_changes();
    let has_gone_on = match plan.goes_on_once_from() {
        Some(reply) => (app.store.resume_point(reply).map_err(internal)?).is_none(),
        None => false,
    };
    if has_gone_on || mode_now(app, place, &asked, plan.account)? != plan.mode {
        *plan = self::plan(app, place, plan.epoch, &asked, plan.setup.folders.clone())?;
    }
    store(app, place, plan, asked.attachments, slot)
}

struct Place {
    target: Node,
    project: Project,
    root: NodeId,
    chain: Vec<Step>,
    head: Option<NodeId>,
    resend: bool,
    is_draft: bool,
    goes_on: bool,
    caught: Option<Caught>,
}

impl Place {
    fn goes_on_in_its_window(&self) -> bool {
        self.head.is_some() && !self.resend && !self.is_draft
    }

    fn after(&self) -> Option<NodeId> {
        if self.resend {
            self.target.parent_id
        } else {
            Some(self.target.id)
        }
    }
}

fn find(app: &Arc<App>, asked: &Request) -> Result<(Place, Option<RpcError>), RpcError> {
    let (node_id, resend) = (asked.node_id, matches!(asked.words, Words::Resend(_)));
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
    let wrong = wrong_target(&target, resend);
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
        goes_on: asked.goes_on,
        caught: None,
    };
    Ok((place, wrong))
}

fn went_on() -> RpcError {
    RpcError::new(
        ErrorCode::WentOn,
        "the chat went on after that message: send from its last reply",
    )
}

fn is_followed(app: &App, id: NodeId) -> Result<bool, RpcError> {
    let now = app.store.get_node(id).map_err(internal)?;
    let sent = now.is_some_and(|n| n.role == Role::User && n.status != NodeStatus::Draft);
    let path = app.store.window_path(id).map_err(internal)?;
    Ok(sent || path.is_some_and(|p| !p.stands) || mode::has_continuation(&app.store, id)?)
}

/// One turn per window, a few windows at once (ADR 0008). What is read here nothing else can change
/// until the slot is free.
fn claim(
    app: &Arc<App>,
    place: &mut Place,
    wrong: Option<RpcError>,
) -> Result<(TurnSlot, u32), RpcError> {
    let (slot, epoch) = {
        let _clear_order = app.clear_changes();
        if place.goes_on && is_followed(app, place.target.id)? {
            return Err(went_on());
        }
        if wrong.is_none()
            && !place.resend
            && !place.is_draft
            && mode::has_continuation(&app.store, place.target.id)?
        {
            place.head = None;
        }
        let slot = app.claim_turn(place.head, max_turns(app)?)?;
        not_hidden(app, place.target.id)?;
        if place.target.status == NodeStatus::Streaming {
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
