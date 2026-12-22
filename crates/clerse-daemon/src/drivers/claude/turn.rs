//! Running one turn of `claude -p`: start/resend, the turn loop, attachments check.
//!
//! Wire format verified against claude 2.1.332; see `dev/fixtures/claude/` and ADR 0001.

use super::command::{command, spawn_error, warn_unlisted};
use super::parser::{CliEvent, is_resume_miss, parse_line};
use crate::control::permissions::{self, Ask, PermUpdate};
use crate::data::store::{cancel_pending, now_ms};
use crate::execution::pool::{self, Key, Live};
use crate::features::plan::PlanNote;
use crate::features::{accounts, clear, context, mode};
use crate::{App, STOP_WAIT, TurnSlot};
use clerse_protocol::{
    AccountId, AttachmentId, AttachmentInput, AttachmentKind, AttachmentRef, Driver, EndReason,
    ErrorCode, Event, Node, NodeContent, NodeId, NodeStatus, PermissionOutcome, ProjectId, Role,
    RpcError, Thinking, ToolCall, ToolKind, ToolPermission, TurnOptions, TurnStarted,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

const MAX_PROMPT_CHARS: usize = 1_000_000;
/// Attachment limits (`PROTOCOL.md` "Attachments"). Sizes are decoded bytes.
const MAX_ATTACHMENTS: usize = 20;
const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
pub(crate) const MAX_TEXT_BYTES: u64 = 256 * 1024;
/// All text attachments of one message: a prompt should not outgrow the context window.
const MAX_TEXT_TOTAL: u64 = 1024 * 1024;
const MAX_ATTACHMENT_TOTAL: u64 = 20 * 1024 * 1024;
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
pub(crate) const STDERR_TAIL_BYTES: usize = 2048;
/// The note the first turn on a btw branch gets when the btw had tool calls denied (one-time, like
/// the plan note: `Store::take_deny_note`).
const DENY_NOTE: &str =
    "Earlier tool denials came from side-question mode; tools now go through normal approval.";

/// The CLI keeps a task list per session id, and every spawn forks a new session (empty list).
/// We name the list instead (recorded: `btw_tasks.ndjson` vs `btw_fork_notasks.ndjson`), so a
/// chat's plan survives respawns and a btw's TaskUpdate reaches it. Not scrubbed by `scrub_env`.
/// The daemon never reads `~/.claude/tasks`: the plan is built from the stream.
pub(crate) const TASK_LIST_ENV: &str = "CLAUDE_CODE_TASK_LIST_ID";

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

/// Aborts the task when dropped, so nothing we spawn outlives the owner that created it.
pub(crate) struct AbortOnDrop<T = ()>(pub(crate) JoinHandle<T>);
impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What this turn cost. `reported` is the CLI's own figure for it (`turn_cost_usd`). A `result`
/// without one only has `total_cost_usd`, which is cumulative for the session: the turn then cost
/// `total - base`, `base` being the total last seen for the session we resumed (0 for a fresh
/// one). `None` = unknown, never 0: no figure at all, a session whose total we never saw, or a
/// total below its base (the resumed process started its total again: CLI 2.1.353, a btw forked
/// from a live chat).
pub(crate) fn per_turn_cost(
    reported: Option<f64>,
    total: Option<f64>,
    base: Option<f64>,
) -> Option<f64> {
    reported.or_else(|| Some(total? - base?).filter(|c| *c >= 0.0))
}

/// A stop was asked for and not seen yet (`App::cancel_turns` stores a `notify_one` permit when
/// no loop is waiting): take it, without waiting.
fn stop_pending(cancel: &Notify) -> bool {
    let stop = std::pin::pin!(cancel.notified());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    stop.poll(&mut cx).is_ready()
}

/// A stop that arrives after the turn's `result` (the loop is only waiting for the context answer)
/// must not rewrite a finished, saved turn as cancelled; it still kills the process.
fn cancel_cancels(finished: bool) -> bool {
    !finished
}

/// Why a `result` line ended the turn. Shape verified for a 404 (`api_error.ndjson`); an overload
/// that arrives some other way is `CliError` and its text is still shown.
pub(crate) fn classify(is_error: bool, api_status: Option<u16>) -> EndReason {
    match (is_error, api_status) {
        (false, _) => EndReason::Completed,
        (true, Some(529)) => EndReason::Overloaded,
        (true, Some(429)) => EndReason::RateLimited,
        (true, Some(401 | 403)) => EndReason::Auth,
        (true, Some(_)) => EndReason::ApiError,
        (true, None) => EndReason::CliError,
    }
}

// ---------- turn.send ----------

pub(crate) fn bad_request(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, msg)
}

pub(crate) fn not_found(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::NotFound, msg)
}

pub fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, e.to_string())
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

/// Decoded size of standard padded base64, or `None` if it is not that.
fn base64_len(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(4) {
        return None;
    }
    let pad = b.iter().rev().take(2).take_while(|&&c| c == b'=').count();
    let body = &b[..b.len() - pad];
    if !body
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/'))
    {
        return None;
    }
    Some((b.len() / 4 * 3 - pad) as u64)
}

/// Validate an image payload (`media_type` + standard padded base64 up to `MAX_IMAGE_BYTES`) and
/// return its decoded byte length. Shared by `turn.send` attachments and `view.*` image items.
pub(crate) fn check_image_data(
    label: &str,
    media_type: Option<&str>,
    data: &str,
) -> Result<u64, RpcError> {
    if !media_type.is_some_and(|m| IMAGE_TYPES.contains(&m)) {
        return Err(bad_request(format!(
            "{label}: media_type must be one of {}",
            IMAGE_TYPES.join(", ")
        )));
    }
    let size = base64_len(data)
        .filter(|&s| s > 0)
        .ok_or_else(|| bad_request(format!("{label}: image data is not base64")))?;
    if size > MAX_IMAGE_BYTES {
        return Err(bad_request(format!(
            "{label}: image over {MAX_IMAGE_BYTES} bytes"
        )));
    }
    Ok(size)
}

/// Validate before anything is stored or taken: the decoded size of each attachment, in order.
/// Every failure is a `bad_request` naming the attachment.
fn check_attachments<'a>(
    atts: impl IntoIterator<Item = &'a AttachmentInput>,
) -> Result<Vec<u64>, RpcError> {
    let atts: Vec<&AttachmentInput> = atts.into_iter().collect();
    if atts.len() > MAX_ATTACHMENTS {
        return Err(bad_request(format!(
            "at most {MAX_ATTACHMENTS} attachments per message"
        )));
    }
    let mut total = 0;
    let mut text_total = 0;
    let mut sizes = Vec::with_capacity(atts.len());
    for a in atts {
        let n = &a.name;
        if n.trim().is_empty() || n.chars().count() > 200 || n.chars().any(char::is_control) {
            return Err(bad_request(
                "attachment name must be 1-200 characters, no control characters or newlines",
            ));
        }
        let size = if a.kind == AttachmentKind::Image {
            check_image_data(n, a.media_type.as_deref(), &a.data)?
        } else {
            let size = a.data.len() as u64;
            if size > MAX_TEXT_BYTES {
                return Err(bad_request(format!(
                    "{n}: text over {MAX_TEXT_BYTES} bytes; reference large files with @path instead"
                )));
            }
            text_total += size;
            size
        };
        total += size;
        sizes.push(size);
    }
    if text_total > MAX_TEXT_TOTAL {
        return Err(bad_request(format!(
            "text attachments total over {MAX_TEXT_TOTAL} bytes; reference large files with @path instead"
        )));
    }
    if total > MAX_ATTACHMENT_TOTAL {
        return Err(bad_request(format!(
            "attachments total over {MAX_ATTACHMENT_TOTAL} bytes"
        )));
    }
    Ok(sizes)
}

/// The `content` of the stdin user message. No attachments: the plain string, exactly as before.
/// Otherwise blocks: images first, then one text block per text attachment, then the prompt.
/// Verified against the real CLI: image blocks on stream-json stdin (`dev/fixtures/claude/attach.ndjson`).
fn user_content(prompt: &str, atts: &[AttachmentInput]) -> Value {
    if atts.is_empty() {
        return json!(prompt);
    }
    let mut blocks = vec![];
    for a in atts.iter().filter(|a| a.kind == AttachmentKind::Image) {
        blocks.push(json!({"type": "image", "source": {"type": "base64",
            "media_type": a.media_type, "data": a.data}}));
    }
    for a in atts.iter().filter(|a| a.kind != AttachmentKind::Image) {
        let kind = serde_json::to_value(a.kind).unwrap_or_default();
        // ponytail: a file containing `</attachment>` can close its own wrapper; harmless here.
        blocks.push(json!({"type": "text", "text": format!(
            "<attachment kind=\"{}\" name=\"{}\">\n{}\n</attachment>",
            kind.as_str().unwrap_or("file"), a.name.replace('"', "'"), a.data)}));
    }
    blocks.push(json!({"type": "text", "text": prompt}));
    Value::Array(blocks)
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
        false,
        options,
        attachments.into_iter().zip(sizes).collect(),
    )
}

/// Start a turn as a brand-new branch window under `parent_id` (used by `aside.branch`'s re-ask
/// fallback).
pub(crate) fn start_branch_turn(
    app: &Arc<App>,
    parent_id: NodeId,
    prompt: String,
    options: TurnOptions,
) -> Result<TurnStarted, RpcError> {
    check_prompt(&prompt)?;
    if let Some(m) = &options.model {
        check_model(m)?;
    }
    begin_turn(app, parent_id, Some(prompt), false, true, options, vec![])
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
        false,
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
fn begin_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: Option<String>,
    resend: bool,
    force_new_window: bool,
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
    let creates_new_window = force_new_window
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
    let mode = mode::of_window(&app.store, target.id)?;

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
    // Precedence: this turn's choice, then the `global/model` setting, then the CLI's own default.
    // The setting is checked here too (before any node exists): it was stored before `settings.set` validated it.
    let model = options.model.clone().or_else(|| setting_str(app, "model"));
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
    let (resume, prompt_to_send) = plan_resume(&epoch_chain, account, &prompt);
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
    let mut cmd = command(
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
        let mut cmd = command(
            &cli,
            Path::new(&project.path),
            model.as_deref(),
            options.effort.as_deref(),
            mode,
            None,
            None,
        );
        cmd.env(TASK_LIST_ENV, &task_list);
        (
            cmd,
            user_content(&replay_text(&epoch_chain, &prompt), &atts),
        )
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
        subagent_tools: std::collections::HashSet::new(),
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
    app.spawn(supervise(app.clone(), project.id, root, assistant.id, run));
    Ok(TurnStarted {
        user_node: user,
        assistant_node: assistant,
    })
}

/// Waits for the turn task. If it panicked, the node must not stay `streaming` forever
/// (`Turn`'s drop already freed its slot and killed the process group while unwinding).
async fn supervise(
    app: Arc<App>,
    project_id: ProjectId,
    chat_root: NodeId,
    node_id: NodeId,
    mut run: AbortOnDrop,
) {
    let Err(e) = (&mut run.0).await else { return };
    eprintln!("clerse-daemon: turn task for node {node_id} died: {e}");
    permissions::cancel_node(&app, node_id, "turn ended");
    crate::features::subagents::settle_turn(&app, project_id, chat_root, node_id, true);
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

/// Resume the parent assistant's session if we can; otherwise start fresh, replaying the
/// ancestor chain as plain text when there is history the new process would not know about.
/// `chain` = the new user node's ancestors, root first. A session belongs to the account that made
/// it: another account starts fresh.
fn plan_resume(chain: &[Node], account: AccountId, prompt: &str) -> (Option<String>, String) {
    let prompt = prompt.to_owned();
    if let Some(parent) = chain.last()
        && parent.role == Role::Assistant
        && parent.status == NodeStatus::Done
        && parent.account_id == account
        && let Some(sid) = &parent.claude_session_id
    {
        return (Some(sid.clone()), prompt);
    }
    if !chain.iter().any(|n| n.role == Role::Assistant) {
        return (None, prompt);
    }
    (None, replay_text(chain, &prompt))
}

fn kind_word(a: &AttachmentRef) -> &'static str {
    match a.kind {
        AttachmentKind::Image => "image",
        AttachmentKind::File => "file",
        AttachmentKind::Diff => "diff",
        AttachmentKind::Note => "note",
    }
}

/// The chain as plain text before `prompt`, for a process that cannot resume the session.
pub(crate) fn replay_text(chain: &[Node], prompt: &str) -> String {
    // ponytail: replays the whole chain uncompressed; a long history can blow the context
    // window. Upgrade path: summarise or trim old turns.
    let mut text = String::from(
        "[Earlier conversation, replayed by Clerse because the original session could not be resumed]\n\n",
    );
    for n in chain {
        if n.content.text.trim().is_empty() {
            continue;
        }
        let who = if n.role == Role::User {
            "User"
        } else {
            "Assistant"
        };
        text.push_str(&format!("{who}: {}\n\n", n.content.text));
        // ponytail: names only; the bytes are not replayed. Upgrade: re-send them as blocks.
        for a in &n.content.attachments {
            text.push_str(&format!("[attached {}: {}]\n", kind_word(a), a.name));
        }
    }
    text.push_str("[End of earlier conversation]\n\n");
    text.push_str(prompt);
    text
}

// ---------- turn runner ----------

struct Turn {
    /// Cumulative session total the resumed session started from; see `per_turn_cost`.
    cost_base: Option<f64>,
    /// The plan note this turn's message carries, and its attachment: given back if the CLI
    /// never starts the turn ([`Turn::return_plan_note`]).
    plan_note: Option<(AttachmentId, PlanNote)>,
    /// What the process was started with; a finished turn parks it in the pool under this.
    key: Key,
    /// The idle process that produced the parent node, to continue in if it is still there.
    reuse_tip: Option<NodeId>,
    /// Held from the `result` until the process is parked or killed (see `pool::Pool::take_wait`).
    settling: Option<pool::Settling>,
    /// Uuid of the last top-level assistant line seen: the node's resume point.
    last_uuid: Option<String>,
    app: Arc<App>,
    project_id: ProjectId,
    /// Root node of the chat this turn belongs to (for per-chat slash commands).
    chat_root: NodeId,
    /// Head node of the window this turn belongs to (checked before parking in case `chat.clear`
    /// ran while the process was settling for its context answer).
    window_head: NodeId,
    /// The assistant node being filled.
    node: Node,
    /// Text received as deltas and not yet matched by a full `assistant` text block.
    streamed: String,
    /// Dropped at `result` (not process exit) so a client reacting to `Result` isn't told `busy`.
    slot: Option<TurnSlot>,
    /// Notified by `turn.cancel`.
    cancel: Arc<Notify>,
    /// Permission outcomes from the bridge (`control/permissions.rs`) for this turn's tools. `perm_tx` is
    /// cloned into each request; the turn keeps one so the channel never closes under `select!`.
    perm_tx: mpsc::UnboundedSender<PermUpdate>,
    perm_rx: mpsc::UnboundedReceiver<PermUpdate>,
    /// After a successful `result`: the id of the `get_context_usage` request we sent and are
    /// waiting on, and when to give up. The process is kept open until it is answered or the
    /// deadline passes (`context::ANSWER_WAIT_SECS`).
    ctx_req: Option<String>,
    ctx_deadline: Option<tokio::time::Instant>,
    /// Set when the turn resumed a session: the same turn without `--resume` (history replayed as
    /// text), run once if the CLI says that session is gone.
    retry: Option<(Command, Value)>,
    resume_miss: bool,
    /// True once a top-level `message_start` or `assistant` line reported the model that actually
    /// answered (ADR 0013: preferred over `Init.model` and `Result.modelUsage`).
    reply_model_seen: bool,
    /// The init's tool list was checked against [`TOOLS`] (once per process: set for a reused one).
    tools_checked: bool,
    /// Requests whose `tool_use` has not arrived yet, by `tool_use_id`: (requested_at, answer).
    /// Attached to the tool when it does (the CLI may ask first; parallel calls are unrecorded).
    early: HashMap<String, (i64, Option<PermUpdate>)>,
    /// `tool_use_id`s seen on `SubagentToolUse` in this turn: their `can_use_tool` never attaches
    /// to a top-level tool on `self.node`, so they must not stay parked in `early`.
    subagent_tools: std::collections::HashSet<String>,
}

impl Turn {
    /// Continues in the idle process of `reuse_tip` if there is one; otherwise `cmd` is spawned.
    async fn run(mut self, cmd: Command, bin: PathBuf, content: Value) {
        let live = match self.reuse_tip {
            // A Stop during the wait (up to 3 s for the previous turn's context answer) ends the
            // turn at once, without touching the process (review-7 #3).
            Some(tip) => {
                let cancel = self.cancel.clone();
                tokio::select! {
                    l = self.app.live.take_wait(tip, &self.key) => l,
                    _ = cancel.notified() => {
                        permissions::cancel_node(&self.app, self.node.id, "turn cancelled");
                        self.fail(EndReason::Cancelled, "cancelled".into());
                        return;
                    }
                }
            }
            None => None,
        };
        self.run_once(live, cmd, &bin, content).await;
        // The parent's session is gone from the CLI's cache (our database is the source of truth):
        // ask again once with the history as text, and mark the node.
        if self.resume_miss
            && let Some((cmd, content)) = self.retry.take()
        {
            self.resume_miss = false;
            self.reply_model_seen = false;
            // A stop asked while the first try was ending ("Deny and stop" at a timeout, the
            // user's Stop) was meant for this turn: end it, and start no new process.
            if stop_pending(&self.cancel) {
                self.fail(EndReason::Cancelled, "cancelled".into());
                return;
            }
            self.cost_base = Some(0.0);
            self.node.content.resume_fallback = true;
            self.save();
            self.emit(Event::NodeUpdated {
                node: self.node.clone(),
            });
            self.run_once(None, cmd, &bin, content).await;
        }
    }

    async fn run_once(&mut self, live: Option<Live>, mut cmd: Command, bin: &Path, content: Value) {
        let reused = live.is_some();
        self.tools_checked = reused;
        let mut live = match live {
            Some(l) => l,
            None => match Live::spawn(&mut cmd) {
                Ok(l) => l,
                Err(e) => {
                    return self.fail(EndReason::SpawnFailed, spawn_error(bin, &e));
                }
            },
        };
        eprintln!(
            "clerse-daemon: turn for node {} {} (pid {:?})",
            self.node.id,
            if reused {
                "continues a live process"
            } else {
                "started"
            },
            live.pid()
        );
        let first = json!({"type": "user", "message": {"role": "user", "content": content}});
        let _ = live.tx.send(format!("{first}\n"));

        let cancel = self.cancel.clone();
        let (mut finished, mut cancelled, mut killed, mut eof) = (false, false, false, false);
        loop {
            tokio::select! {
                biased;
                _ = cancel.notified() => {
                    cancelled = cancel_cancels(finished);
                    killed = true;
                    live.kill();
                    break;
                }
                // Before stdout, so a user's answer is on the node before the tool_result.
                Some(u) = self.perm_rx.recv() => self.apply_permission(u),
                // The CLI did not answer the context request in time: the turn is saved already.
                _ = tokio::time::sleep_until(
                    self.ctx_deadline.unwrap_or_else(tokio::time::Instant::now)
                ), if self.ctx_req.is_some() => break,
                line = live.lines.recv() => {
                    let Some(line) = line else { eof = true; break };
                    for ev in parse_line(&line) {
                        finished |= self.handle(ev, &live.tx);
                    }
                    // Don't wait for stdout EOF (the process now stays alive), but keep reading
                    // until the context answer arrives (or its deadline, above).
                    if finished && self.ctx_req.is_none() {
                        break;
                    }
                }
            }
        }
        let why = if cancelled {
            "turn cancelled"
        } else {
            "turn ended"
        };
        permissions::cancel_node(&self.app, self.node.id, why);

        if cancelled {
            live.reap().await;
            self.fail(EndReason::Cancelled, "cancelled".into());
        } else if !finished {
            let status = live.reap().await;
            let tail = live.stderr_tail().await;
            self.fail(
                EndReason::Crashed,
                format!("claude exited without a result ({status}). stderr: {tail}"),
            );
        } else if self.node.status == NodeStatus::Done && !killed && !eof {
            // Do not park a process from a superseded `/clear` epoch (a clear may have landed
            // during the brief context-answer settling window after `result` freed the slot).
            let still_current_epoch = self.app.store.window_epoch(self.window_head).ok()
                == Some(self.node.content.session_epoch);
            if still_current_epoch {
                // The process stays up for the next message from this node (idle timer, LRU cap).
                pool::park(&self.app, self.node.id, self.key.clone(), live);
            } else {
                drop(live);
            }
        } else {
            drop(live);
        }
        self.settling = None; // after the park, so a waiting turn finds the process
        // Anything else (an error result, a resume miss, a kill) drops `live`: SIGKILL of its group.
    }

    /// Returns true when the turn's `result` arrived.
    fn handle(&mut self, ev: CliEvent, stdin: &mpsc::UnboundedSender<String>) -> bool {
        let id = self.node.id;
        match ev {
            CliEvent::Init {
                session_id,
                model,
                tools,
                slash_commands,
                skills,
                terminal_slash_commands,
            } => {
                if !self.tools_checked {
                    self.tools_checked = true;
                    warn_unlisted(&tools, &format!("turn for node {id}"));
                }
                self.node.claude_session_id = Some(session_id);
                if !self.reply_model_seen {
                    self.node.content.model = model;
                }
                crate::features::commands::record_init(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &slash_commands,
                    &skills,
                    &terminal_slash_commands,
                );
            }
            CliEvent::CommandsChanged(meta) => {
                crate::features::commands::record_changed(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &meta,
                );
            }
            CliEvent::MessageUuid(u) => self.last_uuid = Some(u),
            CliEvent::AssistantModel(m) => {
                self.reply_model_seen = true;
                self.node.content.model = Some(m);
            }
            CliEvent::ThinkingStart => {
                self.end_thinking();
            }
            CliEvent::ThinkingDelta(t) => self.push_thinking(t),
            CliEvent::AssistantThinking(t) => {
                let last = self.node.content.thinking.last();
                if last.is_none_or(|s| s.text != t) {
                    self.push_thinking(t); // it did not come as deltas
                }
                self.end_thinking();
                // Block end: save the block's text.
                self.save();
            }
            CliEvent::TextStart => {
                self.end_thinking();
                // Separate text blocks (e.g. before and after a tool call), in the stream too.
                if !self.node.content.text.is_empty() {
                    self.push_text("\n\n".into());
                }
            }
            CliEvent::TextDelta(t) => {
                self.streamed.push_str(&t);
                self.push_text(t);
            }
            CliEvent::AssistantText(t) => {
                match self.streamed.find(&t) {
                    // Already streamed as deltas: consume it from the buffer.
                    Some(pos) => drop(self.streamed.drain(..pos + t.len())),
                    None => {
                        if !self.node.content.text.is_empty() {
                            self.push_text("\n\n".into());
                        }
                        self.push_text(t);
                    }
                }
                // Block end: save the block's text.
                self.save();
            }
            CliEvent::ToolUse {
                id: tid,
                name,
                kind,
                input,
            } => {
                self.end_thinking();
                let started_at = Some(now_ms());
                // A request that came before this tool_use: record it (and its answer) now.
                let permission =
                    self.early
                        .remove(&tid)
                        .map(|(requested_at, answer)| ToolPermission {
                            outcome: answer
                                .as_ref()
                                .map_or(PermissionOutcome::Pending, |u| u.outcome),
                            requested_at,
                            resolved_at: answer.as_ref().map(|u| u.resolved_at.max(requested_at)),
                            message: answer.and_then(|u| u.message),
                        });
                let text_offset = u32::try_from(self.node.content.text.len()).ok();
                self.node.content.tools.push(ToolCall {
                    id: tid.clone(),
                    name: name.clone(),
                    kind,
                    input: input.clone(),
                    started_at,
                    permission,
                    text_offset,
                    ..Default::default()
                });
                self.save();
                self.emit(Event::ToolUse {
                    node_id: id,
                    id: tid.clone(),
                    name,
                    kind,
                    input: input.clone(),
                    started_at,
                    text_offset,
                });
                if kind == ToolKind::Agent {
                    crate::features::subagents::on_spawn(
                        &self.app,
                        self.project_id,
                        self.chat_root,
                        id,
                        &tid,
                        &input,
                    );
                }
            }
            CliEvent::ToolResult {
                tool_use_id,
                content,
                is_error,
                files,
            } => {
                let files = if is_error { vec![] } else { files };
                let now = now_ms();
                let mut finished_at = Some(now);
                let mut task_tool = None;
                if let Some(t) = self
                    .node
                    .content
                    .tools
                    .iter_mut()
                    .find(|t| t.id == tool_use_id)
                {
                    // now_ms is wall-clock and can step back; never show a negative duration.
                    let done = now.max(t.started_at.unwrap_or(now));
                    finished_at = Some(done);
                    t.result = Some(content.clone());
                    t.is_error = is_error;
                    t.files = files.clone();
                    t.finished_at = finished_at;
                    task_tool = t.name.starts_with("Task").then(|| t.clone());
                }
                self.save();
                self.emit(Event::ToolResult {
                    node_id: id,
                    tool_use_id: tool_use_id.clone(),
                    content,
                    is_error,
                    finished_at,
                    files,
                });
                crate::features::subagents::on_spawn_tool_result(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &tool_use_id,
                    is_error,
                );
                if let Some(t) = task_tool {
                    crate::features::plan::on_result(&self.app, self.project_id, id, &t);
                }
            }
            CliEvent::CanUseTool(a) => {
                let ask = Ask {
                    driver: Driver::Claude,
                    request_id: a.request_id,
                    tool_use_id: a.tool_use_id.clone(),
                    tool_name: a.tool_name,
                    kind: a.kind,
                    input: a.input,
                    description: a.description,
                    decision_reason: a.decision_reason,
                    requires_user_interaction: a.requires_user_interaction,
                    mode: self.key.mode,
                };
                // Mark the tool pending before the bridge can answer, so updates arrive in order.
                if let Some(t) = a
                    .tool_use_id
                    .as_deref()
                    .and_then(|tid| self.node.content.tools.iter_mut().find(|t| t.id == tid))
                {
                    t.permission = Some(ToolPermission {
                        outcome: PermissionOutcome::Pending,
                        requested_at: now_ms(),
                        resolved_at: None,
                        message: None,
                    });
                    self.save();
                } else if let Some(tid) = a.tool_use_id.clone()
                    && !self.subagent_tools.contains(&tid)
                {
                    self.early.insert(tid, (now_ms(), None));
                }
                let perm_tx = self.perm_tx.clone();
                permissions::on_request(
                    &self.app,
                    self.project_id,
                    id,
                    stdin.clone(),
                    perm_tx,
                    ask,
                );
            }
            CliEvent::ControlResponse {
                request_id,
                response,
            } => {
                if self.ctx_req.as_deref() == Some(request_id.as_str()) {
                    self.ctx_req = None;
                    if let Some(raw) = response {
                        self.store_context(raw);
                    }
                }
            }
            CliEvent::OtherControl { request_id } => {
                let _ = stdin.send(permissions::unsupported_line(&request_id));
            }
            CliEvent::RateLimit(windows) => {
                crate::features::usage::record(&self.app, self.key.cli.account, windows);
            }
            CliEvent::SubagentToolUse(line) => {
                self.subagent_tools.insert(line.tool_use_id.clone());
                self.early.remove(&line.tool_use_id);
                crate::features::subagents::on_subagent_tool_use(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    id,
                    &self.key.cwd,
                    &line,
                );
            }
            CliEvent::SubagentToolResult(line) => {
                crate::features::subagents::on_subagent_tool_result(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &line,
                );
            }
            CliEvent::TaskStarted(line) => {
                crate::features::subagents::on_task_started(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    id,
                    &line,
                );
            }
            CliEvent::TaskProgress(line) => {
                crate::features::subagents::on_task_progress(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &line,
                );
            }
            CliEvent::TaskUpdated {
                task_id, status, ..
            } => {
                crate::features::subagents::on_task_updated(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &task_id,
                    status.as_deref(),
                );
            }
            CliEvent::TaskNotification(line) => {
                crate::features::subagents::on_task_notification(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &line,
                );
            }
            CliEvent::SubagentResult(line) => {
                crate::features::subagents::on_subagent_result(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &line,
                );
            }
            CliEvent::Result {
                text,
                is_error,
                session_id,
                cost_usd,
                turn_cost_usd,
                usage,
                api_status,
                model,
                // A turn's denials are the bridge's own, already on its tool rows.
                denials: _,
            } => {
                // `--resume` of a session the CLI no longer has fails before any output: not the
                // turn's end. `run` runs it again once without `--resume`.
                if is_error
                    && self.retry.is_some()
                    && self.node.content.text.is_empty()
                    && self.node.content.tools.is_empty()
                    && is_resume_miss(&text)
                {
                    self.resume_miss = true;
                    return true;
                }
                let reason = classify(is_error, api_status);
                let c = &mut self.node.content;
                if !self.reply_model_seen
                    && let Some(m) = model
                {
                    c.model = Some(m);
                }
                c.end = Some(reason);
                c.api_status = api_status.filter(|_| is_error);
                if c.text.is_empty() && !is_error {
                    c.text = text.clone();
                }
                c.session_cost_usd = cost_usd;
                let cost_usd = per_turn_cost(turn_cost_usd, cost_usd, self.cost_base);
                let c = &mut self.node.content;
                c.cost_usd = cost_usd;
                c.usage = clerse_protocol::TurnUsage::from_cli_usage(&usage);
                if is_error {
                    c.error = Some(if text.is_empty() {
                        "claude reported an error".into()
                    } else {
                        text.clone()
                    });
                }
                if session_id.is_some() {
                    self.node.claude_session_id = session_id.clone();
                }
                self.node.status = if is_error {
                    NodeStatus::Error
                } else {
                    NodeStatus::Done
                };
                self.stamp_finished();
                self.save();
                crate::features::subagents::settle_turn(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    id,
                    is_error,
                );
                // Before the slot is free: the next turn from this node reads it.
                if !is_error
                    && let Some(u) = &self.last_uuid
                    && let Err(e) = self.app.store.set_resume_point(id, u)
                {
                    eprintln!("clerse-daemon: could not save resume point for node {id}: {e}");
                }
                if !is_error {
                    crate::features::chat::on_turn_completed(&self.app, self.window_head);
                }
                self.end_with(Event::Result {
                    node_id: id,
                    text,
                    cost_usd,
                    session_id,
                    usage,
                    is_error,
                    reason: Some(reason),
                });
                // Ask the same process what fills its window; the turn is already saved, so a
                // missing answer costs only the snapshot. The CLI is still open for input here.
                if !is_error {
                    self.settling = Some(pool::Pool::settling(&self.app, id));
                    let _ = stdin.send(context::request_line(id));
                    self.ctx_req = Some(context::request_id(id));
                    self.ctx_deadline = Some(
                        tokio::time::Instant::now()
                            + Duration::from_secs(context::ANSWER_WAIT_SECS),
                    );
                }
                return true;
            }
        }
        false
    }

    /// Keep the CLI's `get_context_usage` answer for this node and tell clients.
    fn store_context(&self, raw: Value) {
        let id = self.node.id;
        let stored = context::raw_to_store(raw, now_ms());
        // Only keep what a client can use; anything else is dropped (shape drift).
        let Some(u) = context::normalise(&stored, id) else {
            eprintln!("clerse-daemon: context answer for node {id} had no usable totals");
            return;
        };
        if let Err(e) =
            self.app
                .store
                .set_setting(&context::setting_scope(id), context::SETTING_KEY, &stored)
        {
            eprintln!("clerse-daemon: could not save context usage for node {id}: {e}");
            return;
        }
        self.emit(Event::ContextUsage {
            node_id: id,
            total_tokens: u.total_tokens,
            max_tokens: u.max_tokens,
        });
    }

    fn push_text(&mut self, t: String) {
        self.node.content.text.push_str(&t);
        // Not saved per delta (backend item 11): the store keeps the text in memory for reads and
        // the row is written at block end (`AssistantText`), on tools and when the turn ends.
        self.app
            .store
            .append_live_text(self.node.id, &t, &self.node.content.text);
        self.emit(Event::AssistantDelta {
            node_id: self.node.id,
            text: t,
        });
    }

    /// A turn that ends before the CLI reported a session never told Claude anything: the plan
    /// note goes back to the plan for the next turn, and off the message, so a retry (which
    /// sends the message's own attachments again) carries it once.
    fn return_plan_note(&mut self) {
        if self.node.claude_session_id.is_some() {
            return;
        }
        let (Some((attachment, note)), Some(user)) = (self.plan_note.take(), self.node.parent_id)
        else {
            return;
        };
        crate::features::plan::return_note(&self.app, &note);
        let patched = self.app.store.patch_node(user, |n| {
            n.content.attachments.retain(|a| a.id != attachment);
            Ok::<(), RpcError>(())
        });
        match patched {
            Ok(Some(Ok(node))) => self.emit(Event::NodeUpdated { node }),
            Ok(_) => {}
            Err(e) => eprintln!("clerse-daemon: could not save node {user}: {e}"),
        }
    }

    /// More thinking: onto the open stretch, else a new one where the reply stands now.
    fn push_thinking(&mut self, t: String) {
        let id = self.node.id;
        let c = &mut self.node.content;
        let new = c.thinking.last().is_none_or(|s| s.finished_at.is_some());
        if new {
            c.thinking.push(Thinking {
                text_offset: u32::try_from(c.text.len()).unwrap_or(u32::MAX),
                tools_before: u32::try_from(c.tools.len()).unwrap_or(u32::MAX),
                started_at: now_ms(),
                ..Default::default()
            });
        }
        let index = c.thinking.len() - 1;
        let open = &mut c.thinking[index];
        open.text.push_str(&t);
        let started_at = new.then_some(open.started_at);
        self.app.store.append_live_thinking(id, index, &t, open);
        self.emit(Event::ThinkingDelta {
            node_id: id,
            index: u32::try_from(index).unwrap_or(u32::MAX),
            text: t,
            started_at,
        });
    }

    /// The reply went on, or ended: the open stretch of thinking is over.
    fn end_thinking(&mut self) {
        if let Some(open) = self.node.content.thinking.last_mut()
            && open.finished_at.is_none()
        {
            open.finished_at = Some(now_ms().max(open.started_at));
        }
    }

    fn fail(&mut self, reason: EndReason, msg: String) {
        eprintln!(
            "clerse-daemon: turn for node {} failed: {msg}",
            self.node.id
        );
        self.node.status = NodeStatus::Error;
        self.node.content.error = Some(msg.clone());
        self.node.content.end = Some(reason);
        self.stamp_finished();
        self.save();
        crate::features::subagents::settle_turn(
            &self.app,
            self.project_id,
            self.chat_root,
            self.node.id,
            true,
        );
        self.return_plan_note();
        self.end_with(Event::Error {
            node_id: Some(self.node.id),
            message: msg,
            reason: Some(reason),
        });
    }

    /// The turn is over: free its slot and say so with `ended` and the final node.
    fn end_with(&mut self, ended: Event) {
        // A `node.delete` or `turn.restore` that waits for the slot goes on after these events:
        // an update sent after `node_deleted` would bring the node back in the clients.
        let app = self.app.clone();
        let _order = app.clear_changes();
        // Before the events: a client reacting to them must not be told `busy`.
        self.slot = None;
        self.emit(ended);
        self.emit(Event::NodeUpdated {
            node: self.node.clone(),
        });
    }

    /// The bridge answered a request for one of this turn's tools. A tool the node does not have
    /// (a subagent's) is ignored: the request itself still worked as before.
    fn apply_permission(&mut self, u: PermUpdate) {
        if let Some(t) = self
            .node
            .content
            .tools
            .iter_mut()
            .find(|t| t.id == u.tool_use_id)
            && let Some(p) = &mut t.permission
        {
            p.outcome = u.outcome;
            p.resolved_at = Some(u.resolved_at.max(p.requested_at));
            p.message = u.message;
            self.save();
        } else if let Some(e) = self.early.get_mut(&u.tool_use_id) {
            e.1 = Some(u);
        }
    }

    /// Turn over: answers already sent but not yet applied land first, then anything still
    /// pending was never answered and becomes `cancelled`.
    fn settle_permissions(&mut self) {
        while let Ok(u) = self.perm_rx.try_recv() {
            self.apply_permission(u);
        }
        self.early.clear();
        cancel_pending(&mut self.node.content);
    }

    /// Daemon clock, clamped so `finished_at >= created_at` even if the wall clock stepped back.
    fn stamp_finished(&mut self) {
        self.end_thinking();
        self.settle_permissions();
        self.node.content.finished_at = Some(now_ms().max(self.node.created_at));
    }

    fn save(&self) {
        if let Err(e) = self.app.store.save_node(&self.node) {
            eprintln!("clerse-daemon: could not save node {}: {e}", self.node.id);
        }
    }

    fn emit(&self, ev: Event) {
        self.app.emit(self.project_id, ev);
    }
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
    fn a_stop_that_lands_after_the_result_does_not_turn_a_done_turn_into_cancelled() {
        // After `result` the loop keeps waiting for the context answer, so a
        // `turn.cancel` that took the Notify just before its slot dropped is seen by the cancel arm.
        assert!(cancel_cancels(false), "a stop before the result cancels");
        assert!(
            !cancel_cancels(true),
            "a stop after the result is only a kill"
        );
    }

    #[test]
    fn a_stop_asked_while_the_first_try_ended_skips_the_resume_retry() {
        // Hfix: "Deny and stop" (a withheld timeout) or the user's Stop can land after the first
        // try's loop ended on its resume miss, before the retry starts: its permit is waiting.
        let n = Notify::new();
        assert!(!stop_pending(&n), "no stop: the retry runs");
        n.notify_one();
        assert!(
            stop_pending(&n),
            "a stop asked meanwhile ends the turn instead"
        );
        assert!(!stop_pending(&n), "the stop is taken once");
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

    #[tokio::test]
    async fn subagent_can_use_tool_is_not_parked_in_early_and_settle_clears_early() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/subagent-early", "demo").unwrap();
        let app = App::for_test(store);
        let root = app
            .store
            .insert_node(
                proj.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let asst = app
            .store
            .insert_node(
                proj.id,
                Some(root.id),
                Role::Assistant,
                NodeStatus::Streaming,
                NodeContent::default(),
            )
            .unwrap();
        let (perm_tx, perm_rx) = mpsc::unbounded_channel();
        let (stdin_tx, _stdin_rx) = mpsc::unbounded_channel();
        let mut turn = Turn {
            cost_base: Some(0.0),
            plan_note: None,
            key: Key {
                cwd: PathBuf::from(&proj.path),
                cli: accounts::Cli {
                    account: 1,
                    bin: PathBuf::from("claude"),
                    config_dir: None,
                },
                model: None,
                effort: None,
                mode: Default::default(),
            },
            reuse_tip: None,
            settling: None,
            last_uuid: None,
            perm_tx,
            perm_rx,
            ctx_req: None,
            ctx_deadline: None,
            retry: None,
            resume_miss: false,
            reply_model_seen: false,
            tools_checked: false,
            early: HashMap::new(),
            subagent_tools: std::collections::HashSet::new(),
            app: app.clone(),
            project_id: proj.id,
            chat_root: root.id,
            window_head: root.id,
            node: asst,
            streamed: String::new(),
            slot: None,
            cancel: Arc::new(Notify::new()),
        };

        // Case 1: SubagentToolUse arrives before CanUseTool -> must not park in `early`, while
        // the permission bridge still receives the request normally.
        turn.handle(
            CliEvent::SubagentToolUse(Box::new(super::super::SubagentToolUseLine {
                parent_tool_use_id: "toolu_agent_1".into(),
                tool_use_id: "toolu_sub_1".into(),
                name: "Bash".into(),
                input: serde_json::json!({"command": "ls"}),
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            })),
            &stdin_tx,
        );
        turn.handle(
            CliEvent::CanUseTool(super::super::parser::AskLine {
                request_id: "req_sub_1".into(),
                tool_use_id: Some("toolu_sub_1".into()),
                tool_name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "ls"}),
                description: None,
                decision_reason: None,
                requires_user_interaction: false,
            }),
            &stdin_tx,
        );
        assert!(
            !turn.early.contains_key("toolu_sub_1"),
            "subagent tool must not be parked in early: {:?}",
            turn.early
        );
        assert!(
            app.perms
                .pending()
                .iter()
                .any(|r| r.tool_use_id.as_deref() == Some("toolu_sub_1")),
            "permission bridge must still receive the subagent request"
        );

        // Case 2: CanUseTool arrives before SubagentToolUse -> SubagentToolUse evicts it.
        turn.handle(
            CliEvent::CanUseTool(super::super::parser::AskLine {
                request_id: "req_sub_2".into(),
                tool_use_id: Some("toolu_sub_2".into()),
                tool_name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "pwd"}),
                description: None,
                decision_reason: None,
                requires_user_interaction: false,
            }),
            &stdin_tx,
        );
        turn.handle(
            CliEvent::SubagentToolUse(Box::new(super::super::SubagentToolUseLine {
                parent_tool_use_id: "toolu_agent_1".into(),
                tool_use_id: "toolu_sub_2".into(),
                name: "Bash".into(),
                input: serde_json::json!({"command": "pwd"}),
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            })),
            &stdin_tx,
        );
        assert!(
            !turn.early.contains_key("toolu_sub_2"),
            "subagent tool should be evicted from early: {:?}",
            turn.early
        );
        assert!(
            app.perms
                .pending()
                .iter()
                .any(|r| r.tool_use_id.as_deref() == Some("toolu_sub_2")),
            "permission bridge must still hold the subagent request after eviction from early"
        );

        // Case 3: Any unmatched early entry is dropped at turn end by `settle_permissions`.
        turn.early.insert("toolu_orphan".into(), (100, None));
        turn.settle_permissions();
        assert!(turn.early.is_empty());
    }
}
