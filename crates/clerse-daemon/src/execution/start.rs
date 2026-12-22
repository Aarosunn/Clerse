//! Starting a turn (`turn.send`, `turn.resend`, `turn.restore`): check the request, claim the
//! window's slot, plan what the CLI is told, store the nodes, and launch the [`Turn`].

use crate::control::permissions;
use crate::data::store::{cancel_pending, end_thinking, now_ms};
use crate::drivers::claude::{self, AbortOnDrop, TASK_LIST_ENV, user_content};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::history::Replay;
use crate::execution::pool::Key;
use crate::execution::turn::Turn;
use crate::features::agents::{self, TurnAgents};
use crate::features::attachments::{base64_len, check_attachments};
use crate::features::plan::PlanNote;
use crate::features::{accounts, clear, mode};
use crate::{App, STOP_WAIT};
use clerse_protocol::{
    AgentStatus, AttachmentId, AttachmentInput, AttachmentKind, AttachmentRef, EndReason,
    ErrorCode, Event, Node, NodeContent, NodeId, NodeStatus, PermissionMode, ProjectId, Role,
    RpcError, TurnOptions, TurnStarted,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

const MAX_PROMPT_CHARS: usize = 1_000_000;
/// The note the first turn on a btw branch gets when the btw had tool calls denied (one-time, like
/// the plan note: `Store::take_deny_note`).
const DENY_NOTE: &str =
    "Earlier tool denials came from side-question mode; tools now go through normal approval.";

/// One task list per chat (`root_of`: retries of the first message share it), for its turns and
/// its btws. `created_at` keeps two data dirs (dev, tests) from sharing a list under one id.
/// ponytail: per chat, not per branch: a fork then still finds the tasks it was created with;
/// each branch's plan is our own (built from its stream). Ceiling: `TaskList` in one branch
/// also shows tasks a sibling branch created or changed.
pub(crate) fn task_list_id(app: &App, node: NodeId, epoch: u32) -> Result<String, RpcError> {
    let root = root_of(app, node)?;
    let created = app
        .store
        .get_node(root)
        .map_err(internal)?
        .map_or(0, |n| n.created_at);
    if epoch == 0 {
        Ok(format!("clerse-{root}-{created}"))
    } else {
        Ok(format!("clerse-{root}-{created}-e{epoch}"))
    }
}

/// The chat a node belongs to, by its first message's first attempt: what the task list, the slash
/// commands and the subagents go by, all windows of the chat together ([`Node::toward_chat`]).
pub(crate) fn root_of(app: &App, id: NodeId) -> Result<NodeId, RpcError> {
    let mut node = (app.store.get_node(id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no node {id}")))?;
    while let Some(up) = node.toward_chat() {
        let Some(n) = app.store.get_node(up).map_err(internal)? else {
            break;
        };
        node = n;
    }
    Ok(node.id)
}

/// `not_found` for a node in a deleted branch: nothing grows there until it is restored.
pub(crate) fn not_hidden(app: &App, id: NodeId) -> Result<(), RpcError> {
    if app.store.is_hidden(id).map_err(internal)? {
        return Err(not_found(format!("node {id} is in a deleted branch")));
    }
    Ok(())
}

/// `global/max_concurrent_turns`: 1-8, default 2 (the quota guard, ADR 0008).
fn max_turns(app: &App) -> usize {
    app.store
        .get_setting("global", "max_concurrent_turns")
        .ok()
        .flatten()
        .and_then(|v| v.as_u64())
        .map_or(2, |n| n.clamp(1, 8) as usize)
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
    begin_turn(
        app,
        node_id,
        Some(prompt),
        false,
        None,
        options,
        attachments.into_iter().zip(sizes).collect(),
    )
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
    begin_turn(
        app,
        parent_id,
        Some(prompt),
        false,
        Some(mode),
        options,
        vec![],
    )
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
    // A retry or edit asks again with what the original asked with (model/effort in `begin_turn`).
    begin_turn(
        app,
        node_id,
        prompt,
        true,
        None,
        TurnOptions::default(),
        vec![],
    )
}

/// `turn.restore`: put attempt `node_id` back in its message's place (ADR 0024), once the turn
/// that runs in its window is stopped. Nothing runs after it.
pub async fn restore_attempt(app: &Arc<App>, node_id: NodeId) -> Result<Node, RpcError> {
    let node = (app.store.get_node(node_id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    if node.role != Role::User || node.status == NodeStatus::Draft {
        return Err(bad_request("turn.restore takes a sent user message"));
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
    let sent_user = target.role == Role::User && target.status != NodeStatus::Draft;
    match (resend, sent_user) {
        (true, false) => Some(bad_request("resend a sent user message")),
        (false, true) => Some(bad_request("send from the assistant reply or a draft")),
        _ => None,
    }
}

/// Shared by send and resend. `resend`: `node_id` is a sent user node and `prompt` defaults to its
/// text; otherwise `node_id` is a draft user node or an assistant node and `prompt` is set.
/// `new_window`: the turn starts a branch of its own in this mode, whatever follows `node_id`.
fn begin_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: Option<String>,
    resend: bool,
    new_window: Option<PermissionMode>,
    mut options: TurnOptions,
    // New attachments with their decoded sizes; a resend ignores them and reuses the original's.
    new_atts: Vec<(AttachmentInput, u64)>,
) -> Result<TurnStarted, RpcError> {
    let target = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;
    let project = app
        .store
        .get_project(target.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("node's project is missing"))?;
    // A send in an archived canvas restores it, even one refused as busy below;
    // one from a node nothing can be sent from does not. Busy is still the answer that wins.
    let wrong = wrong_target(&target, resend);
    if wrong.is_none() {
        crate::features::chat::restore_on_send(app, &project)?;
    }
    // One turn per window, a few windows at once (ADR 0008).
    // Serialize claim + window_epoch read with `chat.clear` so a concurrent clear either finishes
    // before we read the epoch or observes this window as busy and refuses.
    let mut chain = app.store.ancestors(target.id).map_err(internal)?;
    let root = root_of(app, target.id)?;
    let is_draft_prelim = target.role == Role::User && target.status == NodeStatus::Draft;
    let creates_new_window = new_window.is_some()
        || (wrong.is_none()
            && !resend
            && !is_draft_prelim
            && mode::has_continuation(&app.store, target.id)?);
    let existing_head = if creates_new_window {
        None
    } else {
        Some(mode::window_head(&app.store, target.id)?)
    };
    let (slot, epoch) = {
        let _clear_order = app.clear_changes();
        let slot = app.claim_turn(existing_head, max_turns(app))?; // any early return frees it
        not_hidden(app, node_id)?; // `node.delete` finds the slot, or was first
        let epoch = if let Some(head) = existing_head {
            app.store.window_epoch(head).map_err(internal)?
        } else {
            target.content.session_epoch
        };
        (slot, epoch)
    };
    if let Some(e) = wrong {
        return Err(e);
    }
    if existing_head.is_some() {
        // The turn goes on its window's line. (Read after the claim: `turn.restore` cannot move
        // the line now.) A replaced attempt itself can be asked again.
        let on_line = if resend {
            target.parent_id
        } else {
            Some(target.id)
        };
        let path = on_line.map(|id| app.store.window_path(id)).transpose();
        let path = path.map_err(internal)?.flatten();
        if path.is_some_and(|p| Some(p.head) == existing_head && !p.stands()) {
            return Err(bad_request(
                "a retry or an edit replaced that part of the chat: turn.restore it first",
            ));
        }
    }
    if resend && target.content.session_epoch != epoch {
        return Err(bad_request(BEFORE_CLEAR));
    }
    // Read before any node is inserted (an error after that would leave one `streaming`).
    let task_list = task_list_id(app, root, epoch)?;

    // `resend` = the user message is re-asked: the new user node takes the original's place under
    // its parent, so the chain it continues is the original's ancestors (empty for a root).
    let (prompt, parent, resend_of, is_draft) = if resend {
        let prompt = prompt.unwrap_or_else(|| target.content.text.clone());
        check_prompt(&prompt)?;
        options = TurnOptions {
            account_id: Some(target.account_id),
            model: target.content.model.clone(),
            effort: target.content.effort.clone(),
        };
        (prompt, target.parent_id, Some(target.id), false)
    } else {
        // A reply still being written has nothing to continue from (and its chat is busy).
        if target.status == NodeStatus::Streaming {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "that reply is still being written",
            ));
        }
        let is_draft = target.role == Role::User; // (non-draft users: `wrong_target`)
        let prompt = prompt.expect("send always has a prompt");
        (prompt, Some(target.id), None, is_draft)
    };
    // The window's mode; a branch made by this turn keeps the mode of the window it leaves.
    let mode = match new_window {
        Some(mode) => mode,
        None => mode::of_window(&app.store, target.id)?,
    };

    if let Some(e) = &options.effort {
        check_effort(e)?;
    }
    // Who runs it: this turn's choice, else the account the chat last used. (Read before any node
    // exists, like the plan below.)
    let account = options.account_id.unwrap_or(target.account_id);
    let cli = accounts::cli(app, account)?;

    // Plan before touching the DB, so a failure here can't leave a node stuck `streaming`.
    if !resend && !is_draft {
        chain.push(target.clone());
    }
    // Precedence: this turn's choice, then the account's default (for Claude the `global/model`
    // setting), then the CLI's own.
    // The setting is checked here too (before any node exists): it was stored before `settings.set` validated it.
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
    let epoch_chain = clear::epoch_suffix(&chain, epoch);
    let history = Replay::load(app, Path::new(&project.path), &epoch_chain, account)?;
    let (resume, prompt_to_send) = history.plan_resume(&prompt);
    // Where in that session the parent's turn ended (None for rows from before ADR 0009).
    let resume_at = match (&resume, epoch_chain.last()) {
        (Some(_), Some(p)) => app.store.resume_point(p.id).map_err(internal)?,
        _ => None,
    };
    // The resumed session's cumulative total.
    let cost_base = match resume.as_deref() {
        Some(sid) => app.store.session_cost_base(sid).map_err(internal)?,
        None => Some(0.0),
    };

    // Linked Views missing from this epoch's context or changed since it last got them
    // (found before anything is stored): with the client's own attachments they
    // must fit one message's limits. `windows` keeps the full chain so a View linked to the chat
    // root stays linked after `/clear`, while `epoch_chain` makes the fresh session receive it.
    let linked = if resend {
        vec![]
    } else {
        // By first attempts: what is linked to a message stays linked to its retry.
        let first = |n: &Node| n.content.resend_of.unwrap_or(n.id);
        let mut windows: Vec<NodeId> = chain.iter().map(first).collect();
        windows.push(first(&target));
        crate::features::views::linked_context(app, project.id, &windows, &epoch_chain)?
    };
    if !linked.is_empty() {
        check_attachments(
            new_atts
                .iter()
                .map(|(a, _)| a)
                .chain(linked.iter().map(|(_, a)| a)),
        )
        .map_err(|e| {
            bad_request(format!(
                "with the linked Views added: {} (unlink or trim a linked View)",
                e.message
            ))
        })?;
    }

    // Attachments: a resend re-sends the original's (same rows, new node); otherwise store the new ones.
    let (mut atts, mut refs): (Vec<AttachmentInput>, Vec<AttachmentRef>) = if resend {
        let mut pairs = vec![];
        for r in &target.content.attachments {
            if let Some(a) = app.store.get_attachment(r.id).map_err(internal)? {
                pairs.push((
                    AttachmentInput {
                        kind: a.attachment.kind,
                        name: a.attachment.name,
                        media_type: a.attachment.media_type,
                        data: a.data,
                    },
                    r.clone(),
                ));
            }
        }
        pairs.into_iter().unzip()
    } else {
        let mut atts = vec![];
        let mut refs = vec![];
        for (a, size) in new_atts {
            refs.push(
                app.store
                    .insert_attachment(project.id, &a, size, None)
                    .map_err(internal)?,
            );
            atts.push(a);
        }
        (atts, refs)
    };
    // `deny_from`: the reply whose owed deny note this turn carries; taken once the user node
    // exists, so a turn that fails before then leaves it owed.
    let (plan_note, deny_from) = match epoch_chain.last() {
        Some(p) => {
            let (plan, deny) =
                one_time_notes(app, p.id, !resend && !is_draft && !creates_new_window)?;
            (plan, deny.then_some(p.id))
        }
        None => (None, None),
    };
    let mut attach_note = |name: &str, data: String| -> Result<AttachmentId, RpcError> {
        let a = AttachmentInput {
            kind: AttachmentKind::Note,
            name: name.into(),
            media_type: None,
            data,
        };
        let size = a.data.len() as u64;
        let r = (app.store)
            .insert_attachment(project.id, &a, size, None)
            .map_err(internal)?;
        let id = r.id;
        refs.push(r);
        atts.push(a);
        Ok(id)
    };
    let plan_note = match plan_note {
        Some(n) => Some((
            attach_note("Plan changes from a side question", n.text())?,
            n,
        )),
        None => None,
    };
    if deny_from.is_some() {
        attach_note("Side-question denials", DENY_NOTE.to_owned())?;
    }
    for (view_id, a) in linked {
        let size = match a.kind {
            AttachmentKind::Image => base64_len(&a.data).unwrap_or(0),
            _ => a.data.len() as u64,
        };
        refs.push(
            app.store
                .insert_attachment(project.id, &a, size, Some(view_id))
                .map_err(internal)?,
        );
        atts.push(a);
    }
    let content = user_content(&prompt_to_send, &atts);
    let user = if is_draft {
        // Sent, it would rank by its id: an unmarked draft that is not its parent's continuation
        // stays a window of its own.
        if existing_head == Some(target.id) && target.parent_id.is_some() {
            mode::ensure_window_head(&app.store, target.id, mode)?;
        }
        // Under the store lock, on the row as it is now: a `chat.update` that landed since
        // `target` was read keeps its fields.
        let n = app
            .store
            .patch_node(target.id, |n| {
                n.content.text = prompt.clone();
                n.content.attachments = refs;
                n.content.model = options.model.clone();
                n.content.effort = options.effort.clone();
                n.account_id = account;
                n.content.permission_mode = Some(mode);
                n.status = NodeStatus::Done;
                crate::features::chat::apply_initial_auto_meta(n, &prompt);
                Ok::<(), RpcError>(())
            })
            .map_err(internal)?
            .ok_or_else(|| internal("draft node vanished"))??;
        app.emit(project.id, Event::NodeUpdated { node: n.clone() });
        n
    } else {
        let mut content = NodeContent {
            text: prompt.clone(),
            resend_of,
            attachments: refs,
            model: options.model.clone(),
            effort: options.effort.clone(),
            permission_mode: Some(mode),
            session_epoch: epoch,
            ..Default::default()
        };
        if creates_new_window && let Some(p) = parent {
            content.branch_head = true;
            content.branch_of = crate::features::chat::next_message(app, p)?;
        }
        // A direct fork / branch turn gets its auto-title (<= 32) and auto-description (<= 200)
        // from its first message (P12, P13).
        if !resend && creates_new_window && parent.is_some() {
            if let Some(t) = crate::features::chat::auto_branch_title(&prompt) {
                content.title = Some(t);
                content.title_by = Some(clerse_protocol::Author::Agent);
            }
            if let Some(d) = crate::features::chat::auto_branch_description(&prompt) {
                content.description = Some(d);
                content.described_by = Some(clerse_protocol::Author::Agent);
            }
        }
        let replaced = if resend {
            Some(app.store.standing(target.id).map_err(internal)?)
        } else {
            None
        };
        let n = app
            .store
            .insert_node_as(
                Some(account),
                project.id,
                parent,
                Role::User,
                NodeStatus::Done,
                content,
            )
            .map_err(internal)?;
        if creates_new_window {
            if n.parent_id.is_some() {
                mode::mark_window_head(&app.store, n.id, mode)?;
            }
            slot.in_window(n.id);
        } else if !resend
            && let Some(head) = existing_head
            && epoch_chain.is_empty()
        {
            // First message after `/clear`: set initial auto-title (and branch description) on the
            // cleared window head unless the owner already wrote one.
            let mut meta_changed = false;
            if let Some(Ok(updated_head)) = app
                .store
                .patch_visible_node(head, |h| {
                    let before = (h.content.title.clone(), h.content.description.clone());
                    crate::features::chat::apply_initial_auto_meta(h, &prompt);
                    meta_changed =
                        (h.content.title.clone(), h.content.description.clone()) != before;
                    Ok::<(), RpcError>(())
                })
                .map_err(internal)?
                && meta_changed
            {
                app.emit(project.id, Event::NodeUpdated { node: updated_head });
            }
        }
        // The attempt that left first, so a client never sees two in one place.
        if let Some(id) = replaced
            && let Some(old) = app.store.get_node(id).map_err(internal)?
        {
            app.emit(project.id, Event::NodeUpdated { node: old });
        }
        app.emit(project.id, Event::NodeCreated { node: n.clone() });
        if creates_new_window {
            mode::announce(app, &n, mode);
        }
        n
    };
    if let Some(reply) = deny_from {
        app.store.take_deny_note(reply, user.id).map_err(internal)?;
    }
    let window_head = existing_head.unwrap_or(user.id);
    let assistant = app
        .store
        .insert_node(
            project.id,
            Some(user.id),
            Role::Assistant,
            NodeStatus::Streaming,
            NodeContent {
                session_epoch: epoch,
                ..Default::default()
            },
        )
        .map_err(internal)?;
    app.emit(
        project.id,
        Event::NodeCreated {
            node: assistant.clone(),
        },
    );

    let key = Key {
        cli: cli.clone(),
        cwd: PathBuf::from(&project.path),
        model: model.clone(),
        effort: options.effort.clone(),
        mode,
    };
    // The process that produced the parent, if still idle with the same settings, is written to
    // instead of spawning (ADR 0009; the turn task looks, so it can wait out a finishing turn).
    // Never for a resend (always a fork), never across a `/clear` boundary (`epoch_chain` is empty),
    // nor without a resume point (a later fork from this node could not cut the session there).
    let reuse_tip = match (epoch_chain.last(), resume_at.is_some() && !resend) {
        (Some(p), true) => Some(p.id),
        _ => None,
    };
    let mut cmd = claude::command(
        &cli,
        Path::new(&project.path),
        model.as_deref(),
        options.effort.as_deref(),
        mode,
        resume.as_deref(),
        resume_at.as_deref(),
    );
    cmd.env(TASK_LIST_ENV, &task_list);
    let retry = resume.is_some().then(|| {
        let mut cmd = claude::command(
            &cli,
            Path::new(&project.path),
            model.as_deref(),
            options.effort.as_deref(),
            mode,
            None,
            None,
        );
        cmd.env(TASK_LIST_ENV, &task_list);
        (cmd, user_content(&history.before(&prompt), &atts))
    });

    let (perm_tx, perm_rx) = mpsc::unbounded_channel();
    let turn = Turn {
        cost_base,
        plan_note,
        key,
        reuse_tip,
        settling: None,
        last_uuid: None,
        perm_tx,
        perm_rx,
        ctx_req: None,
        ctx_deadline: None,
        retry,
        resume_miss: false,
        reply_model_seen: false,
        tools_checked: false,
        early: HashMap::new(),
        agents: TurnAgents::new(project.id, assistant.id),
        app: app.clone(),
        project_id: project.id,
        chat_root: root,
        window_head,
        node: assistant.clone(),
        streamed: String::new(),
        cancel: slot.cancel.clone(),
        slot: Some(slot),
    };
    let run = AbortOnDrop(tokio::spawn(turn.run(cmd, cli.bin, content)));
    app.spawn(supervise(app.clone(), project.id, assistant.id, run));
    Ok(TurnStarted {
        user_node: user,
        assistant_node: assistant,
    })
}

/// Waits for the turn task. If it panicked, the node must not stay `streaming` forever
/// (`Turn`'s drop already freed its slot and killed the process group while unwinding).
async fn supervise(app: Arc<App>, project_id: ProjectId, node_id: NodeId, mut run: AbortOnDrop) {
    let Err(e) = (&mut run.0).await else { return };
    eprintln!("clerse-daemon: turn task for node {node_id} died: {e}");
    permissions::cancel_node(&app, node_id, "turn ended");
    agents::settle(&app, node_id, AgentStatus::Failed);
    let Ok(Some(mut n)) = app.store.get_node(node_id) else {
        return;
    };
    if n.status != NodeStatus::Streaming {
        return;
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
    app.emit(
        project_id,
        Event::Error {
            node_id: Some(node_id),
            message: msg,
            reason: Some(EndReason::Internal),
        },
    );
    app.emit(project_id, Event::NodeUpdated { node: n });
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
    continues_window: bool,
) -> Result<(Option<PlanNote>, bool), RpcError> {
    let plan = crate::features::plan::take_note(app, parent);
    let deny = continues_window && app.store.deny_note_owed(parent).map_err(internal)?;
    Ok((plan, deny))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let (plan, deny) = one_time_notes(&app, btw_reply, continues).unwrap();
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
}
