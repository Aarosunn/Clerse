//! Driving `claude -p`: building the command, parsing its stream-json stdout, running one turn.
//!
//! Wire format verified against claude 2.1.332; see `fixtures/claude/` and ADR 0001.

use crate::live::{self, Key, Live};
use crate::permissions::{self, Ask, PermUpdate};
use crate::store::{cancel_pending, now_ms};
use crate::{App, context};
use clerse_protocol::{
    AttachmentInput, AttachmentKind, AttachmentRef, Effort, EndReason, Event, Node, NodeContent,
    NodeId, NodeStatus, PermissionMode, PermissionOutcome, ProjectId, Role, RpcError, ToolCall,
    ToolPermission, TurnOptions, TurnStarted,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

const MAX_PROMPT_CHARS: usize = 1_000_000;
/// Attachment limits (docs/plans/backend-attach-btw.md section 1). Sizes are decoded bytes.
const MAX_ATTACHMENTS: usize = 20;
pub(crate) const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
pub(crate) const MAX_TEXT_BYTES: u64 = 256 * 1024;
/// All text attachments of one message: a prompt should not outgrow the context window.
const MAX_TEXT_TOTAL: u64 = 1024 * 1024;
const MAX_ATTACHMENT_TOTAL: u64 = 20 * 1024 * 1024;
pub(crate) const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const MAX_TOOL_RESULT_BYTES: usize = 4096;
pub(crate) const STDERR_TAIL_BYTES: usize = 2048;

/// Credentials `claude` must find on its own (keychain / its config), never inherited from us.
const SCRUBBED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];
/// Also dropped by prefix. `CLERSE_*` keeps the agent (and its Bash) from finding our socket.
const SCRUBBED_ENV_PREFIXES: &[&str] = &["CLAUDE_CODE_USE_", "CLERSE_"];

/// `--tools` allowlist for every chat AND btw process (ADR 0010; recorded `plan_tasks.ndjson`):
/// any built-in tool not named here does not exist for Claude. The btw passes the same list so
/// its prompt prefix (and cache) matches the chat's. `ToolSearch` must stay: the Task tools are
/// deferred and loaded through it. `WebFetch` is kept although 2.1.333 does not expose it (harmless).
/// `AskUserQuestion` / `ExitPlanMode` reach the user through the permission bridge (`ask.ndjson`,
/// `permissions.rs` `is_interactive`); in a btw (`--permission-prompts none`) they are refused.
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion,ExitPlanMode";

/// Tools in a `system:init` that are not in [`TOOLS`] (user MCP tools, tools a newer CLI adds).
pub(crate) fn unlisted_tools(init: &[String]) -> Vec<&str> {
    let listed: Vec<&str> = TOOLS.split(',').collect();
    init.iter()
        .map(String::as_str)
        .filter(|t| !listed.contains(t))
        .collect()
}

/// Logged once per process (from its `system:init`); never fatal, nothing is removed.
pub(crate) fn warn_unlisted(init: &[String], who: &str) {
    let extra = unlisted_tools(init);
    if !extra.is_empty() {
        eprintln!(
            "clerse-daemon: warn: {who}: tools not in the allowlist: {}",
            extra.join(", ")
        );
    }
}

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
pub(crate) fn task_list_id(app: &App, node: NodeId) -> Result<String, RpcError> {
    let root = root_of(app, node)?;
    let created = app
        .store
        .get_node(root)
        .map_err(internal)?
        .map_or(0, |n| n.created_at);
    Ok(format!("clerse-{root}-{created}"))
}

// ---------- command ----------

pub fn command(
    bin: &Path,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<Effort>,
    mode: PermissionMode,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
        "--tools",
        TOOLS,
    ]);
    // The user's own settings may set a default mode that approves tools without asking
    // (`auto`, `acceptEdits`, `bypassPermissions`); then the request never reaches our bridge.
    // `manual` makes claude ask for every tool its allow rules do not cover. `plan` runs no
    // project tools, but (recorded, `plan.ndjson`) the CLI writes its own plan file under
    // `~/.claude/plans/` with no permission request: that write never reaches the bridge. `PermissionMode` has no other value, so nothing here can skip the bridge.
    cmd.args(["--permission-mode", mode.cli_flag()]);
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    if let Some(e) = effort {
        cmd.args(["--effort", e.as_str()]);
    }
    resume_args(&mut cmd, resume, resume_at);
    finish_command(cmd, cwd)
}

/// A spawned process always forks: two branches resuming one session would share a transcript
/// (ADR 0001 #2, still true for spawns; ADR 0009). `resume_at` cuts the history at the node's last
/// assistant message: a session continued by a live process holds later turns too (recorded:
/// `fork_at.ndjson`).
fn resume_args(cmd: &mut Command, resume: Option<&str>, resume_at: Option<&str>) {
    if let Some(sid) = resume {
        cmd.args(["--resume", sid]);
        if let Some(uuid) = resume_at {
            cmd.args(["--resume-session-at", uuid]);
        }
        cmd.arg("--fork-session");
    }
}

/// A side question's process (ADR 0007). No permission bridge by design: the CLI denies anything
/// that would prompt (`--permission-prompts none`) and the daemon denies any control request it
/// still gets, so a btw is never given an approval (tools that need none still run; ADR 0007). Its
/// transcript is kept (ADR 0007 amendment) so `aside.branch` can resume it. The tool list is
/// deliberately the chat's own: the same `--tools` (ADR 0010); any other tool flag changes the
/// prompt prefix and loses the cache (recorded: cache_read 25k -> 0).
pub(crate) fn aside_command(
    bin: &Path,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<Effort>,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--tools",
        TOOLS,
        "--permission-mode",
        "manual",
        "--permission-prompts",
        "none",
    ]);
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    if let Some(e) = effort {
        cmd.args(["--effort", e.as_str()]);
    }
    resume_args(&mut cmd, resume, resume_at);
    finish_command(cmd, cwd)
}

fn finish_command(mut cmd: Command, cwd: &Path) -> Command {
    scrub_env(&mut cmd, std::env::vars_os().map(|(k, _)| k));
    // Own process group, so a turn's whole process tree can be killed at once (`KillGroup`).
    #[cfg(unix)]
    cmd.process_group(0);
    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // If the turn task is dropped (daemon shutdown), the child must not outlive it.
        .kill_on_drop(true);
    cmd
}

fn scrub_env(cmd: &mut Command, inherited: impl Iterator<Item = std::ffi::OsString>) {
    for k in SCRUBBED_ENV {
        cmd.env_remove(k);
    }
    for k in inherited {
        let name = k.to_string_lossy();
        if SCRUBBED_ENV_PREFIXES.iter().any(|p| name.starts_with(p)) {
            cmd.env_remove(&k);
        }
    }
}

/// SIGKILLs the child's whole process group when dropped (turn end, cancel, panic, shutdown), so
/// grandchildren (tool subprocesses) never outlive their turn. The child is its own group leader
/// (`process_group(0)`), so pgid == pid.
// ponytail: after the child is reaped its pid could in theory be reused by an unrelated group
// before this drop; the window is microseconds. Upgrade path: pidfd, or kill before reaping.
pub(crate) struct KillGroup(pub(crate) Option<u32>);
impl KillGroup {
    pub(crate) fn kill(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.0 {
            // SAFETY: plain syscall; a stale/missing group just returns ESRCH.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}
impl Drop for KillGroup {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Aborts the task when dropped, so nothing we spawn outlives the turn that owns it.
pub(crate) struct AbortOnDrop(pub(crate) JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// ---------- stdout parser ----------

#[derive(Debug, PartialEq)]
pub enum CliEvent {
    Init {
        session_id: String,
        model: Option<String>,
        /// The `tools` array: what this process actually exposes.
        tools: Vec<String>,
    },
    /// A new text content block starts (used to separate text blocks).
    TextStart,
    TextDelta(String),
    /// Full text block from an `assistant` message; usually already seen as deltas.
    AssistantText(String),
    /// The `uuid` of a top-level `assistant` line: the last one of a turn is the point a fork
    /// resumes at (`--resume-session-at`).
    MessageUuid(String),
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
    },
    CanUseTool(AskLine),
    /// The CLI's answer to a control request WE sent (`response` is `None` for `subtype: "error"`).
    /// Recorded: `fixtures/claude/context_usage.json` (see `context.rs`).
    ControlResponse {
        request_id: String,
        response: Option<Value>,
    },
    /// Any other control request subtype; must still be answered or claude waits forever.
    OtherControl {
        request_id: String,
    },
    Result {
        text: String,
        is_error: bool,
        session_id: Option<String>,
        cost_usd: Option<f64>,
        usage: Value,
        /// The CLI's `api_error_status` when it is a number (recorded: `api_error.ndjson`, 404).
        api_status: Option<u16>,
    },
}

#[derive(Debug, PartialEq)]
pub struct AskLine {
    pub request_id: String,
    pub tool_use_id: Option<String>,
    pub tool_name: String,
    pub input: Value,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    pub requires_user_interaction: bool,
}

/// The CLI's texts for a `--resume` / `--resume-session-at` it cannot satisfy: the session is gone,
/// or the uuid is not in it (the second is from the 2.1.332 binary's strings, not recorded).
pub(crate) fn is_resume_miss(text: &str) -> bool {
    text.contains("No conversation found") || text.contains("No message found with message.uuid")
}

/// One stdout line → the events we care about. Unknown types/fields are ignored, never fatal.
pub fn parse_line(line: &str) -> Vec<CliEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![];
    };
    let s = |v: &Value| v.as_str().map(str::to_owned);
    let mut out = Vec::new();
    let ty = v["type"].as_str().unwrap_or("");
    // Subagent internals (Task tool) carry the parent's tool_use id; they are not this turn's text.
    if matches!(ty, "assistant" | "user" | "stream_event") && !v["parent_tool_use_id"].is_null() {
        return out;
    }
    // On an API error the CLI writes a synthetic assistant line holding the error text, then the
    // error `result` with the same text. The text belongs in `content.error`, not the reply.
    if ty == "assistant" && v["is_api_error_message"] == true {
        return out;
    }
    match ty {
        "system" if v["subtype"] == "init" => {
            if let Some(session_id) = s(&v["session_id"]) {
                out.push(CliEvent::Init {
                    session_id,
                    model: s(&v["model"]),
                    tools: v["tools"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(s)
                        .collect(),
                });
            }
        }
        "stream_event" => {
            let ev = &v["event"];
            match ev["type"].as_str() {
                Some("content_block_start") if ev["content_block"]["type"] == "text" => {
                    out.push(CliEvent::TextStart)
                }
                Some("content_block_delta") if ev["delta"]["type"] == "text_delta" => {
                    if let Some(t) = s(&ev["delta"]["text"]) {
                        out.push(CliEvent::TextDelta(t));
                    }
                }
                _ => {}
            }
        }
        "assistant" => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = s(&block["text"]) {
                            out.push(CliEvent::AssistantText(t));
                        }
                    }
                    Some("tool_use") => out.push(CliEvent::ToolUse {
                        id: s(&block["id"]).unwrap_or_default(),
                        name: s(&block["name"]).unwrap_or_default(),
                        input: block["input"].clone(),
                    }),
                    _ => {}
                }
            }
            if let Some(u) = s(&v["uuid"]) {
                out.push(CliEvent::MessageUuid(u));
            }
        }
        "user" => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_result" {
                    out.push(CliEvent::ToolResult {
                        tool_use_id: s(&block["tool_use_id"]).unwrap_or_default(),
                        content: tool_result_text(&block["content"]),
                        is_error: block["is_error"].as_bool().unwrap_or(false),
                    });
                }
            }
        }
        "control_request" => {
            let request_id = s(&v["request_id"]).unwrap_or_default();
            let r = &v["request"];
            if r["subtype"] == "can_use_tool" {
                out.push(CliEvent::CanUseTool(AskLine {
                    request_id,
                    tool_use_id: s(&r["tool_use_id"]),
                    tool_name: s(&r["tool_name"]).unwrap_or_default(),
                    input: r["input"].clone(),
                    description: s(&r["description"]),
                    decision_reason: s(&r["decision_reason"]),
                    requires_user_interaction: r["requires_user_interaction"]
                        .as_bool()
                        .unwrap_or(false),
                }));
            } else {
                out.push(CliEvent::OtherControl { request_id });
            }
        }
        "control_response" => {
            let r = &v["response"];
            out.push(CliEvent::ControlResponse {
                request_id: s(&r["request_id"]).unwrap_or_default(),
                response: (r["subtype"] == "success").then(|| r["response"].clone()),
            });
        }
        "result" => out.push(CliEvent::Result {
            // An `error_during_execution` result has no `result`; the reason is in `errors[]`.
            text: s(&v["result"]).unwrap_or_else(|| {
                v["errors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            }),
            is_error: v["is_error"].as_bool().unwrap_or(false),
            session_id: s(&v["session_id"]),
            cost_usd: v["total_cost_usd"].as_f64(),
            usage: v["usage"].clone(),
            api_status: v["api_error_status"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok()),
        }),
        _ => {}
    }
    out
}

/// `tool_result.content` is a string or an array of blocks; keep the text, note anything else.
fn tool_result_text(content: &Value) -> String {
    let full = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .map(|b| match b["text"].as_str() {
                Some(t) => t.to_owned(),
                None => format!("[{}]", b["type"].as_str().unwrap_or("block")),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    truncate(full, MAX_TOOL_RESULT_BYTES)
}

/// `s` cut to at most `max` bytes, the marker included, so the result still passes a `max`
/// limit check (review-p4: a linked View's tab was cut to `max` and then grew past it).
pub(crate) fn truncate(mut s: String, max: usize) -> String {
    const MARK: &str = "\n[truncated by clerse]";
    if s.len() > max {
        let mut cut = max.saturating_sub(MARK.len());
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str(MARK);
    }
    s
}

/// The CLI's `total_cost_usd` is cumulative per session, and a resumed session inherits the whole
/// source session's total (even past the fork point). This turn cost `total - base`, where `base`
/// is the total last seen for the session we resumed (0 for a fresh one). Never negative.
pub(crate) fn per_turn_cost(total: Option<f64>, base: f64) -> Option<f64> {
    total.map(|t| (t - base).max(0.0))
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
    RpcError {
        code: "bad_request".into(),
        message: msg.into(),
    }
}

pub fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError {
        code: "internal".into(),
        message: e.to_string(),
    }
}

/// Releases a chat's turn slot when dropped (turn finished, failed, or aborted).
struct Busy {
    app: Arc<App>,
    root: NodeId,
}
impl Drop for Busy {
    fn drop(&mut self) {
        self.app.release_turn(self.root);
    }
}

/// The chat a node belongs to, as ONE key for the turn slot (`begin_turn`) and `turn.cancel`: the
/// node's top ancestor, and while that root is itself a re-ask of another root (`resend_of`, ADR
/// 0005: a resend of a chat's first message makes a new root), the chat of the root it re-asks.
/// So the original and every attempt share a slot, and Stop by any node's id finds it.
pub(crate) fn root_of(app: &App, id: NodeId) -> Result<NodeId, RpcError> {
    let mut id = id;
    // `resend_of` always names an older node, so this ends; the bound is only a seatbelt.
    for _ in 0..10_000 {
        let node = app
            .store
            .get_node(id)
            .map_err(internal)?
            .ok_or_else(|| RpcError {
                code: "not_found".into(),
                message: format!("no node {id}"),
            })?;
        let ancestors = app.store.ancestors(node.id).map_err(internal)?;
        let root = ancestors.first().unwrap_or(&node);
        match root.content.resend_of {
            Some(orig) => id = orig,
            None => return Ok(root.id),
        }
    }
    Err(internal("resend chain too long"))
}

/// `not_found` for a node in a deleted branch: nothing grows there until it is restored.
pub(crate) fn not_hidden(app: &App, id: NodeId) -> Result<(), RpcError> {
    if app.store.is_hidden(id).map_err(internal)? {
        return Err(RpcError {
            code: "not_found".into(),
            message: format!("node {id} is in a deleted branch"),
        });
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
pub(crate) fn base64_len(s: &str) -> Option<u64> {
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
            if !a
                .media_type
                .as_deref()
                .is_some_and(|m| IMAGE_TYPES.contains(&m))
            {
                return Err(bad_request(format!(
                    "{n}: media_type must be one of {}",
                    IMAGE_TYPES.join(", ")
                )));
            }
            let size = base64_len(&a.data)
                .filter(|&s| s > 0)
                .ok_or_else(|| bad_request(format!("{n}: image data is not base64")))?;
            if size > MAX_IMAGE_BYTES {
                return Err(bad_request(format!(
                    "{n}: image over {MAX_IMAGE_BYTES} bytes"
                )));
            }
            size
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
/// Verified against the real CLI: image blocks on stream-json stdin (`fixtures/claude/attach.ndjson`).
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
        options,
        attachments.into_iter().zip(sizes).collect(),
    )
}

/// `turn.resend`: ask the sent user node `node_id` again as a new sibling turn (ADR 0005).
pub fn resend_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: Option<String>,
) -> Result<TurnStarted, RpcError> {
    if let Some(p) = &prompt {
        check_prompt(p)?;
    }
    // A retry or edit asks again with what the original asked with (set in `begin_turn`).
    begin_turn(app, node_id, prompt, true, TurnOptions::default(), vec![])
}

/// Shared by send and resend. `resend`: `node_id` is a sent user node and `prompt` defaults to its
/// text; otherwise `node_id` is a draft user node or an assistant node and `prompt` is set.
fn begin_turn(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: Option<String>,
    resend: bool,
    mut options: TurnOptions,
    // New attachments with their decoded sizes; a resend ignores them and reuses the original's.
    new_atts: Vec<(AttachmentInput, u64)>,
) -> Result<TurnStarted, RpcError> {
    let target = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| RpcError {
            code: "not_found".into(),
            message: format!("no node {node_id}"),
        })?;
    not_hidden(app, node_id)?;
    let project = app
        .store
        .get_project(target.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("node's project is missing"))?;
    // One turn per chat (its root), a few chats at once (ADR 0008).
    let mut chain = app.store.ancestors(target.id).map_err(internal)?;
    let root = root_of(app, target.id)?;
    let cancel = app.claim_turn(root, max_turns(app))?;
    let busy = Busy {
        app: app.clone(),
        root,
    }; // from here, any early return releases the slot
    // Read before any node is inserted (an error after that would leave one `streaming`).
    let task_list = task_list_id(app, root)?;

    // `resend` = the user message is re-asked: the new user node takes the original's place under
    // its parent, so the chain it continues is the original's ancestors (empty for a root).
    let (prompt, parent, resend_of, is_draft) = if resend {
        if target.role != Role::User || target.status == NodeStatus::Draft {
            return Err(bad_request("resend a sent user message"));
        }
        let prompt = prompt.unwrap_or_else(|| target.content.text.clone());
        check_prompt(&prompt)?;
        options = TurnOptions {
            model: target.content.model.clone(),
            effort: target.content.effort,
            permission_mode: target.content.permission_mode,
        };
        (prompt, target.parent_id, Some(target.id), false)
    } else {
        if target.role == Role::User && target.status != NodeStatus::Draft {
            return Err(bad_request("send from the assistant reply or a draft"));
        }
        // A reply still being written has nothing to continue from (and its chat is busy).
        if target.status == NodeStatus::Streaming {
            return Err(RpcError {
                code: "busy".into(),
                message: "that reply is still being written".into(),
            });
        }
        let is_draft = target.role == Role::User; // (non-draft users were rejected above)
        let prompt = prompt.expect("send always has a prompt");
        (prompt, Some(target.id), None, is_draft)
    };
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
    let (resume, prompt_to_send) = plan_resume(&chain, &prompt);
    // Where in that session the parent's turn ended (None for rows from before ADR 0009).
    let resume_at = match (&resume, chain.last()) {
        (Some(_), Some(p)) => app.store.resume_point(p.id).map_err(internal)?,
        _ => None,
    };
    // The resumed session's cumulative total (rows from before the fix kept it in `cost_usd`).
    let cost_base = resume
        .as_deref()
        .map_or(0.0, |sid| app.store.session_cost_base(sid).unwrap_or(0.0));

    // Linked Views missing from this chain's context or changed since it last got them
    // (V010-SPEC 4), found before anything is stored: with the client's own attachments they
    // must fit one message's limits. A resend re-sends the original's attachments instead.
    let linked = if resend {
        vec![]
    } else {
        let mut windows: Vec<NodeId> = chain.iter().map(|n| n.id).collect();
        windows.push(target.id);
        crate::view::linked_context(app, project.id, &windows, &chain)?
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
    // A btw changed this branch's plan since Claude last spoke: tell it once, as a note the user
    // sees on the bubble too (V010-SPEC 10).
    if let Some(note) = chain.last().and_then(|p| crate::plan::take_note(app, p.id)) {
        let a = AttachmentInput {
            kind: AttachmentKind::Note,
            name: "Plan changes from a side question".into(),
            media_type: None,
            data: note,
        };
        let size = a.data.len() as u64;
        refs.push(
            app.store
                .insert_attachment(project.id, &a, size, None)
                .map_err(internal)?,
        );
        atts.push(a);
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
        // Under the store lock, on the row as it is now: a `chat.update` that landed since
        // `target` was read keeps its fields.
        let n = app
            .store
            .patch_node(target.id, |n| {
                n.content.text = prompt.clone();
                n.content.attachments = refs;
                n.content.model = options.model.clone();
                n.content.effort = options.effort;
                n.content.permission_mode = options.permission_mode;
                n.status = NodeStatus::Done;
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
            effort: options.effort,
            permission_mode: options.permission_mode,
            ..Default::default()
        };
        // A re-asked first message makes a new root: the chat keeps its name, star, collection
        // and state (the old root keeps them too; it is the same chat).
        if resend && target.parent_id.is_none() {
            let t = &target.content;
            content.title = t.title.clone();
            content.title_by = t.title_by;
            content.description = t.description.clone();
            content.described_by = t.described_by;
            content.starred = t.starred;
            content.collection = t.collection.clone();
            content.state = t.state;
            content.trashed_at = t.trashed_at;
            content.off_canvas = t.off_canvas;
        }
        let n = app
            .store
            .insert_node(project.id, parent, Role::User, NodeStatus::Done, content)
            .map_err(internal)?;
        app.emit(project.id, Event::NodeCreated { node: n.clone() });
        n
    };
    let assistant = app
        .store
        .insert_node(
            project.id,
            Some(user.id),
            Role::Assistant,
            NodeStatus::Streaming,
            NodeContent::default(),
        )
        .map_err(internal)?;
    app.emit(
        project.id,
        Event::NodeCreated {
            node: assistant.clone(),
        },
    );

    let bin = setting_str(app, "claude_bin")
        .map(PathBuf::from)
        .unwrap_or_else(|| app.claude_bin.clone());
    let mode = options.permission_mode.unwrap_or_default();
    let key = Key {
        bin: bin.clone(),
        cwd: PathBuf::from(&project.path),
        model: model.clone(),
        effort: options.effort,
        mode,
    };
    // The process that produced the parent, if still idle with the same settings, is written to
    // instead of spawning (ADR 0009; the turn task looks, so it can wait out a finishing turn).
    // Never for a resend (always a fork) nor without a resume point (a later fork from this node
    // could not cut the session there).
    let reuse_tip = match (chain.last(), resume_at.is_some() && !resend) {
        (Some(p), true) => Some(p.id),
        _ => None,
    };
    let mut cmd = command(
        &bin,
        Path::new(&project.path),
        model.as_deref(),
        options.effort,
        mode,
        resume.as_deref(),
        resume_at.as_deref(),
    );
    cmd.env(TASK_LIST_ENV, &task_list);
    let retry = resume.is_some().then(|| {
        let mut cmd = command(
            &bin,
            Path::new(&project.path),
            model.as_deref(),
            options.effort,
            mode,
            None,
            None,
        );
        cmd.env(TASK_LIST_ENV, &task_list);
        (cmd, user_content(&replay_text(&chain, &prompt), &atts))
    });

    let (perm_tx, perm_rx) = mpsc::unbounded_channel();
    let turn = Turn {
        cost_base,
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
        plan_mode: options.permission_mode == Some(PermissionMode::Plan),
        tools_checked: false,
        early: HashMap::new(),
        app: app.clone(),
        project_id: project.id,
        node: assistant.clone(),
        streamed: String::new(),
        busy: Some(busy),
        cancel,
    };
    let run = AbortOnDrop(tokio::spawn(turn.run(cmd, bin, content)));
    app.spawn(supervise(app.clone(), project.id, assistant.id, run));
    Ok(TurnStarted {
        user_node: user,
        assistant_node: assistant,
    })
}

/// Waits for the turn task. If it panicked, the node must not stay `streaming` forever
/// (`Turn`'s drop already released `busy` and killed the process group while unwinding).
async fn supervise(app: Arc<App>, project_id: ProjectId, node_id: NodeId, mut run: AbortOnDrop) {
    let Err(e) = (&mut run.0).await else { return };
    eprintln!("clerse-daemon: turn task for node {node_id} died: {e}");
    permissions::cancel_node(&app, node_id, "turn ended");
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
/// `chain` = the new user node's ancestors, root first.
fn plan_resume(chain: &[Node], prompt: &str) -> (Option<String>, String) {
    let prompt = prompt.to_owned();
    if let Some(parent) = chain.last()
        && parent.role == Role::Assistant
        && parent.status == NodeStatus::Done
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
    // window. Upgrade path: summarise or trim old turns (SPEC §4.2 "prompt assembly").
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
    cost_base: f64,
    /// What the process was started with; a finished turn parks it in the pool under this.
    key: Key,
    /// The idle process that produced the parent node, to continue in if it is still there.
    reuse_tip: Option<NodeId>,
    /// Held from the `result` until the process is parked or killed (see `live::Pool::take_wait`).
    settling: Option<live::Settling>,
    /// Uuid of the last top-level assistant line seen: the node's resume point.
    last_uuid: Option<String>,
    app: Arc<App>,
    project_id: ProjectId,
    /// The assistant node being filled.
    node: Node,
    /// Text received as deltas and not yet matched by a full `assistant` text block.
    streamed: String,
    /// Dropped at `result` (not process exit) so a client reacting to `Result` isn't told `busy`.
    busy: Option<Busy>,
    /// Notified by `turn.cancel`.
    cancel: Arc<Notify>,
    /// Permission outcomes from the bridge (`permissions.rs`) for this turn's tools. `perm_tx` is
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
    /// This turn runs with `--permission-mode plan`.
    plan_mode: bool,
    /// The init's tool list was checked against [`TOOLS`] (once per process: set for a reused one).
    tools_checked: bool,
    /// Requests whose `tool_use` has not arrived yet, by `tool_use_id`: (requested_at, answer).
    /// Attached to the tool when it does (the CLI may ask first; parallel calls are unrecorded).
    early: HashMap<String, (i64, Option<PermUpdate>)>,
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
            self.cost_base = 0.0;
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
                    return self.fail(
                        EndReason::SpawnFailed,
                        format!("failed to start {}: {e}", bin.display()),
                    );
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
            // The process stays up for the next message from this node (idle timer, LRU cap).
            live::park(&self.app, self.node.id, self.key.clone(), live);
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
            } => {
                if !self.tools_checked {
                    self.tools_checked = true;
                    warn_unlisted(&tools, &format!("turn for node {id}"));
                }
                self.node.claude_session_id = Some(session_id);
                self.node.content.model = model;
            }
            CliEvent::MessageUuid(u) => self.last_uuid = Some(u),
            CliEvent::TextStart => {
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
                input,
            } => {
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
                            resolved_at: answer.map(|u| u.resolved_at.max(requested_at)),
                        });
                self.node.content.tools.push(ToolCall {
                    id: tid.clone(),
                    name: name.clone(),
                    input: input.clone(),
                    started_at,
                    permission,
                    ..Default::default()
                });
                self.save();
                self.emit(Event::ToolUse {
                    node_id: id,
                    id: tid,
                    name,
                    input,
                    started_at,
                });
            }
            CliEvent::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => {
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
                    t.finished_at = finished_at;
                    task_tool = t.name.starts_with("Task").then(|| t.clone());
                }
                self.save();
                self.emit(Event::ToolResult {
                    node_id: id,
                    tool_use_id,
                    content,
                    is_error,
                    finished_at,
                });
                if let Some(t) = task_tool {
                    crate::plan::on_result(&self.app, self.project_id, id, &t);
                }
            }
            CliEvent::CanUseTool(a) => {
                let ask = Ask {
                    request_id: a.request_id,
                    tool_use_id: a.tool_use_id.clone(),
                    tool_name: a.tool_name,
                    input: a.input,
                    description: a.description,
                    decision_reason: a.decision_reason,
                    requires_user_interaction: a.requires_user_interaction,
                    plan_mode: self.plan_mode,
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
                    });
                    self.save();
                } else if let Some(tid) = a.tool_use_id.clone() {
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
            CliEvent::Result {
                text,
                is_error,
                session_id,
                cost_usd,
                usage,
                api_status,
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
                c.end = Some(reason);
                c.api_status = api_status.filter(|_| is_error);
                if c.text.is_empty() && !is_error {
                    c.text = text.clone();
                }
                c.session_cost_usd = cost_usd;
                let cost_usd = per_turn_cost(cost_usd, self.cost_base);
                let c = &mut self.node.content;
                c.cost_usd = cost_usd;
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
                // Before `busy` is released: the next turn from this node reads it.
                if !is_error
                    && let Some(u) = &self.last_uuid
                    && let Err(e) = self.app.store.set_resume_point(id, u)
                {
                    eprintln!("clerse-daemon: could not save resume point for node {id}: {e}");
                }
                self.busy = None;
                self.emit(Event::Result {
                    node_id: id,
                    text,
                    cost_usd,
                    session_id,
                    usage,
                    is_error,
                    reason: Some(reason),
                });
                self.emit(Event::NodeUpdated {
                    node: self.node.clone(),
                });
                if !is_error {
                    crate::chat::agent_describe(&self.app, &self.node);
                }
                // Ask the same process what fills its window; the turn is already saved, so a
                // missing answer costs only the snapshot. The CLI is still open for input here.
                if !is_error {
                    self.settling = Some(live::Pool::settling(&self.app, id));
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
        self.emit(Event::AssistantDelta {
            node_id: self.node.id,
            text: t,
        });
        // Not saved per delta (backend item 11): the store keeps the text in memory for reads and
        // the row is written at block end (`AssistantText`), on tools and when the turn ends.
        // ponytail: copies the whole text per delta; append in place if replies get huge.
        self.app
            .store
            .set_live_text(self.node.id, &self.node.content.text);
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
        // Before the events: a client reacting to `error` must not be told `busy`.
        self.busy = None;
        self.emit(Event::Error {
            node_id: Some(self.node.id),
            message: msg,
            reason: Some(reason),
        });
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
        cancel_pending(&mut self.node.content);
    }

    /// Daemon clock, clamped so `finished_at >= created_at` even if the wall clock stepped back.
    fn stamp_finished(&mut self) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_that_lands_after_the_result_does_not_turn_a_done_turn_into_cancelled() {
        // Review-4 #3: after `result` the loop keeps waiting for the context answer, so a
        // `turn.cancel` that took the Notify just before `Busy` dropped is seen by the cancel arm.
        assert!(cancel_cancels(false), "a stop before the result cancels");
        assert!(
            !cancel_cancels(true),
            "a stop after the result is only a kill"
        );
    }

    fn fixture(name: &str) -> Vec<CliEvent> {
        let path = format!(
            "{}/../../fixtures/claude/{name}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .flat_map(parse_line)
            .collect()
    }

    fn deltas(evs: &[CliEvent]) -> String {
        evs.iter()
            .filter_map(|e| match e {
                CliEvent::TextDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }

    fn result_text(evs: &[CliEvent]) -> &str {
        match evs.last() {
            Some(CliEvent::Result {
                text,
                is_error: false,
                session_id: Some(_),
                ..
            }) => text,
            other => panic!("last event should be a successful result, got {other:?}"),
        }
    }

    #[test]
    fn allow_fixture_streams_a_bash_call_and_its_output() {
        let evs = fixture("allow");
        assert!(
            matches!(&evs[0], CliEvent::Init { model: Some(m), .. } if m == "claude-haiku-5-5")
        );
        assert!(
            evs.iter()
                .any(|e| matches!(e, CliEvent::ToolUse { name, .. } if name == "Bash"))
        );
        assert!(evs.iter().any(|e| matches!(e,
            CliEvent::ToolResult { content, is_error: false, .. } if content == "clerse-ok")));
        assert!(!evs.iter().any(|e| matches!(e, CliEvent::CanUseTool(_))));
        assert_eq!(deltas(&evs), "clerse-ok");
        assert_eq!(result_text(&evs), "clerse-ok");
    }

    #[test]
    fn recorded_init_tools_are_all_in_the_allowlist_and_extras_are_named() {
        // plan_tasks.ndjson was recorded with `--tools TOOLS` (WebFetch is listed but not exposed).
        let evs = fixture("plan_tasks");
        let Some(CliEvent::Init { tools, .. }) = evs.first() else {
            panic!("init first")
        };
        assert!(tools.iter().any(|t| t == "TaskCreate"), "{tools:?}");
        assert!(unlisted_tools(tools).is_empty(), "{tools:?}");
        let mut more = tools.clone();
        more.push("mcp__x__y".into());
        assert_eq!(unlisted_tools(&more), ["mcp__x__y"]);
    }

    #[test]
    fn allowlist_keeps_the_tools_the_permission_bridge_answers() {
        // ask.ndjson: Claude asks the user through `AskUserQuestion`; a plan-mode turn ends with
        // an `ExitPlanMode` approval (permissions.rs `is_interactive`). Unlisted = gone.
        let listed: Vec<&str> = TOOLS.split(',').collect();
        for t in ["AskUserQuestion", "ExitPlanMode"] {
            assert!(listed.contains(&t), "{t} missing from TOOLS");
        }
    }

    #[test]
    fn deny_fixture_asks_for_write() {
        let evs = fixture("deny");
        let ask = evs.iter().find_map(|e| match e {
            CliEvent::CanUseTool(a) => Some(a),
            _ => None,
        });
        let ask = ask.expect("control request");
        assert_eq!(ask.tool_name, "Write");
        assert_eq!(ask.input["content"], "hello");
        assert_eq!(ask.description.as_deref(), Some("note.txt"));
        assert!(
            evs.iter()
                .any(|e| matches!(e, CliEvent::ToolResult { is_error: true, .. }))
        );
        assert_eq!(result_text(&evs), "denied");
    }

    #[test]
    fn ask_fixture_is_an_ordinary_can_use_tool() {
        let evs = fixture("ask");
        let ask = evs.iter().find_map(|e| match e {
            CliEvent::CanUseTool(a) => Some(a),
            _ => None,
        });
        let ask = ask.expect("control request");
        assert_eq!(ask.tool_name, "AskUserQuestion");
        assert!(ask.input["questions"].is_array());
        assert_eq!(result_text(&evs), "Blue");
    }

    fn costs(evs: &[CliEvent]) -> Vec<f64> {
        evs.iter()
            .filter_map(|e| match e {
                CliEvent::Result { cost_usd, .. } => *cost_usd,
                _ => None,
            })
            .collect()
    }

    #[test]
    fn per_turn_cost_subtracts_the_source_sessions_total() {
        // multiturn.ndjson: two turns in ONE live session, so the totals are cumulative.
        let totals = costs(&fixture("multiturn"));
        assert_eq!(totals.len(), 2);
        let first = per_turn_cost(Some(totals[0]), 0.0).unwrap();
        let second = per_turn_cost(Some(totals[1]), totals[0]).unwrap();
        assert_eq!(first, totals[0]);
        assert!((second - (totals[1] - totals[0])).abs() < 1e-12 && second > 0.0 && second < first);
        assert!(
            (first + second - totals[1]).abs() < 1e-12,
            "turns add up to the session total"
        );

        // resume.ndjson: a resumed session reports the source's total plus its own turn. The base
        // here is invented (the fixture does not record its source): the fix is just the subtraction.
        let resumed = costs(&fixture("resume"))[0];
        let base = 0.005;
        let turn = per_turn_cost(Some(resumed), base).unwrap();
        assert!(turn > 0.0 && turn < resumed);
        assert!((turn + base - resumed).abs() < 1e-12);

        assert_eq!(per_turn_cost(None, 1.0), None);
        assert_eq!(per_turn_cost(Some(1.0), 2.0), Some(0.0), "never negative");
    }

    #[test]
    fn classify_covers_every_result_shape() {
        use EndReason::*;
        for (err, st, want) in [
            (false, None, Completed),
            (false, Some(529), Completed),
            (true, Some(529), Overloaded),
            (true, Some(429), RateLimited),
            (true, Some(401), Auth),
            (true, Some(403), Auth),
            (true, Some(500), ApiError),
            (true, None, CliError),
        ] {
            assert_eq!(classify(err, st), want, "{err} {st:?}");
        }
    }

    #[test]
    fn result_line_api_status_is_read_only_when_a_number() {
        let status = |extra: &str| {
            let l = format!(r#"{{"type":"result","is_error":true,"result":"x"{extra}}}"#);
            match parse_line(&l).pop() {
                Some(CliEvent::Result { api_status, .. }) => api_status,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(status(r#","api_error_status":529"#), Some(529));
        assert_eq!(status(r#","api_error_status":"overloaded""#), None);
        assert_eq!(status(r#","api_error_status":null"#), None);
        assert_eq!(status(""), None);
    }

    #[test]
    fn api_error_fixture_maps_to_the_api_error_end() {
        // Real bad-model recording: `subtype:"success"` but `is_error:true`, `api_error_status` 404.
        let evs = fixture("api_error");
        let Some(CliEvent::Result {
            is_error: true,
            api_status: Some(404),
            text,
            ..
        }) = evs.last()
        else {
            panic!(
                "last event should be the 404 error result, got {:?}",
                evs.last()
            );
        };
        assert!(text.contains("no-such-model"));
        assert_eq!(classify(true, Some(404)), EndReason::ApiError);
        // The synthetic assistant line carries the same text: it is not reply text.
        assert!(
            !evs.iter()
                .any(|e| matches!(e, CliEvent::AssistantText(_) | CliEvent::TextDelta(_)))
        );
    }

    #[test]
    fn control_response_parses_success_and_error() {
        let ok = parse_line(
            r#"{"type":"control_response","response":{"request_id":"r1","subtype":"success","response":{"totalTokens":5}}}"#,
        );
        assert_eq!(
            ok,
            vec![CliEvent::ControlResponse {
                request_id: "r1".into(),
                response: Some(json!({"totalTokens": 5}))
            }]
        );
        let bad = parse_line(
            r#"{"type":"control_response","response":{"request_id":"r2","subtype":"error","error":"nope"}}"#,
        );
        assert_eq!(
            bad,
            vec![CliEvent::ControlResponse {
                request_id: "r2".into(),
                response: None
            }]
        );
    }

    #[test]
    fn gone_fixture_takes_its_reason_from_errors() {
        // Real `--resume` of a missing session: `error_during_execution`, no `result` text.
        match fixture("gone").last() {
            Some(CliEvent::Result {
                is_error: true,
                text,
                api_status: None,
                ..
            }) => assert!(text.contains("No conversation found"), "{text}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn resume_fixture_is_plain_text() {
        let evs = fixture("resume");
        assert_eq!(deltas(&evs), "note.txt");
        assert_eq!(result_text(&evs), "note.txt");
    }

    #[test]
    fn junk_and_unknown_lines_are_ignored() {
        assert_eq!(parse_line("not json"), vec![]);
        assert_eq!(parse_line(r#"{"type":"brand_new","x":1}"#), vec![]);
        assert_eq!(parse_line(r#"{"type":"system","subtype":"hook"}"#), vec![]);
        let other = parse_line(
            r#"{"type":"control_request","request_id":"r","request":{"subtype":"mcp"}}"#,
        );
        assert_eq!(
            other,
            vec![CliEvent::OtherControl {
                request_id: "r".into()
            }]
        );
    }

    #[test]
    fn tool_result_blocks_are_flattened_and_truncated() {
        let v = json!([{"type":"text","text":"a"},{"type":"image"}]);
        assert_eq!(tool_result_text(&v), "a\n[image]");
        let long = tool_result_text(&json!("é".repeat(5000)));
        assert!(long.len() < MAX_TOOL_RESULT_BYTES + 40 && long.ends_with("[truncated by clerse]"));
        // review-p4: the cut text, marker included, stays within the limit (a linked View tab
        // over 256 KiB must not fail every send's attachment check).
        let max = MAX_TEXT_BYTES as usize;
        for s in ["a".repeat(max + 1), "é".repeat(max)] {
            let cut = truncate(s, max);
            assert!(cut.len() <= max && cut.ends_with("[truncated by clerse]"));
        }
    }

    #[test]
    fn command_scrubs_credentials_and_forks_on_resume() {
        let cmd = command(
            Path::new("claude"),
            Path::new("/"),
            Some("haiku"),
            None,
            PermissionMode::Ask,
            Some("S"),
            Some("U"),
        );
        let cmd = cmd.as_std();
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(5).any(|w| w
            == [
                "--resume",
                "S",
                "--resume-session-at",
                "U",
                "--fork-session"
            ]));
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-prompt-tool", "stdio"])
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-mode", "manual"]),
            "the user's default permission mode must not bypass the bridge"
        );
        assert_modes_never_skip_the_bridge();
        assert!(args.windows(2).any(|w| w == ["--model", "haiku"]));
        assert!(
            !args.iter().any(|a| a == "--effort"),
            "no effort unless asked"
        );
        let removed: Vec<_> = cmd
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for k in SCRUBBED_ENV {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }

        // Prefix rules, checked on synthetic names (mutating our own env would race other tests).
        let mut cmd = Command::new("claude");
        let names = [
            "CLAUDE_CODE_USE_BEDROCK",
            "CLERSE_SOCKET",
            "CLERSE_DATA_DIR",
            "PATH",
        ];
        scrub_env(&mut cmd, names.iter().map(Into::into));
        let removed: Vec<_> = cmd
            .as_std()
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for k in &names[..3] {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }
        assert!(!removed.contains(&"PATH".to_string()));
    }

    #[test]
    fn effort_and_model_are_separate_argv_elements() {
        let args = |model: Option<&str>, effort| -> Vec<String> {
            command(
                Path::new("claude"),
                Path::new("/"),
                model,
                effort,
                PermissionMode::Ask,
                None,
                None,
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
        };
        let a = args(Some("opus"), Some(Effort::Xhigh));
        assert!(a.windows(2).any(|w| w == ["--model", "opus"]));
        assert!(a.windows(2).any(|w| w == ["--effort", "xhigh"]));
        let a = args(None, None);
        assert!(!a.iter().any(|x| x == "--model" || x == "--effort"));
    }

    /// An allow-list, not a deny-list: for every mode the flag value is `manual` or `plan`, and
    /// the argv holds none of the flags or modes that would skip the permission bridge.
    fn assert_modes_never_skip_the_bridge() {
        for mode in [PermissionMode::Ask, PermissionMode::Plan] {
            let cmd = command(
                Path::new("claude"),
                Path::new("/"),
                None,
                None,
                mode,
                Some("S"),
                None,
            );
            let args: Vec<String> = cmd
                .as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let i = args.iter().position(|a| a == "--permission-mode").unwrap();
            assert!(
                ["manual", "plan"].contains(&args[i + 1].as_str()),
                "{args:?}"
            );
            for banned in [
                "--dangerously-skip-permissions",
                "--allow-dangerously-skip-permissions",
                "bypassPermissions",
                "auto",
                "acceptEdits",
                "dontAsk",
            ] {
                assert!(!args.iter().any(|a| a == banned), "{banned} in {args:?}");
            }
        }
    }

    #[test]
    fn plan_mode_is_the_only_other_flag_value() {
        let flag = |m| {
            command(
                Path::new("claude"),
                Path::new("/"),
                None,
                None,
                m,
                None,
                None,
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
        };
        assert!(
            flag(PermissionMode::Plan)
                .windows(2)
                .any(|w| w == ["--permission-mode", "plan"])
        );
        assert!(
            flag(PermissionMode::Ask)
                .windows(2)
                .any(|w| w == ["--permission-mode", "manual"])
        );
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
            assert_eq!(check_model(bad).unwrap_err().code, "bad_request", "{bad:?}");
        }
    }

    #[test]
    fn subagent_lines_are_ignored() {
        let sub = |t: &str, body: &str| {
            format!(r#"{{"type":"{t}","parent_tool_use_id":"toolu_1",{body}}}"#)
        };
        let lines = [
            sub(
                "assistant",
                r#""message":{"content":[{"type":"text","text":"inner"}]}"#,
            ),
            sub(
                "stream_event",
                r#""event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"inner"}}"#,
            ),
            sub(
                "user",
                r#""message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"x"}]}"#,
            ),
        ];
        for l in &lines {
            assert_eq!(parse_line(l), vec![], "{l}");
        }
        // The same line with a null parent is the main agent's and is kept.
        let main = lines[0].replace(r#""toolu_1""#, "null");
        assert_eq!(
            parse_line(&main),
            vec![CliEvent::AssistantText("inner".into())]
        );
    }

    #[test]
    fn can_use_tool_carries_requires_user_interaction() {
        let l = |flag: &str| {
            format!(
                r#"{{"type":"control_request","request_id":"r","request":{{"subtype":"can_use_tool","tool_name":"X","input":{{}}{flag}}}}}"#
            )
        };
        let flag = |l: String| match parse_line(&l).pop() {
            Some(CliEvent::CanUseTool(a)) => a.requires_user_interaction,
            other => panic!("{other:?}"),
        };
        assert!(flag(l(r#","requires_user_interaction":true"#)));
        assert!(!flag(l("")));
    }
}
