//! The Clerse client API — the one contract between the daemon and any UI client.
//!
//! Transport: a Unix socket carrying newline-delimited JSON (one message per line).
//!
//! - Client → daemon: [`Request`] `{"id": 1, "method": "project.list", "params": {}}`
//! - Daemon → client: [`Response`] `{"id": 1, "result": ...}` or `{"id": 1, "error": {...}}`,
//!   or an [`Event`] `{"event": "assistant_delta", ...}` (events never carry `id`).
//!
//! A future client (C++/Quickshell, web) speaks exactly this; see `docs/PROTOCOL.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

pub type ProjectId = i64;
pub type NodeId = i64;
pub type AttachmentId = i64;
pub type AsideId = i64;
pub type ViewId = i64;

// ---------- records ----------

/// Who wrote a title or description. The owner's text is never replaced by the agent's.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    Owner,
    Agent,
    /// A value this build does not know (a newer daemon): read as "not the owner".
    #[serde(other)]
    Unknown,
}

/// Where a workspace or chat lives in the lists. Trash is soft: nothing is ever deleted.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    #[default]
    Active,
    Archived,
    Trashed,
    /// A value this build does not know (a newer daemon): listed like `Active`.
    #[serde(other)]
    Unknown,
}

impl ItemState {
    pub fn is_active(&self) -> bool {
        matches!(self, ItemState::Active | ItemState::Unknown)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Project {
    pub id: ProjectId,
    /// Absolute path of the working directory `claude` runs in.
    pub path: String,
    pub name: String,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
    /// Starred by the owner. Old daemons omit the field (false).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starred: bool,
    /// A free-text collection name (see `project.update`); `None` = no collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    #[serde(default, skip_serializing_if = "ItemState::is_active")]
    pub state: ItemState,
    /// Unix ms when `state` became `trashed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    /// Empty user node from `branch.create`, waiting for a prompt.
    Draft,
    /// Assistant node whose turn is running.
    Streaming,
    Done,
    /// Turn failed, or the daemon died mid-turn. See `content.error`.
    Error,
}

/// One message in the conversation DAG. A turn is a user node plus its assistant child.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub project_id: ProjectId,
    pub parent_id: Option<NodeId>,
    pub role: Role,
    pub status: NodeStatus,
    pub content: NodeContent,
    /// Session id `claude` reported for this assistant turn; children resume from it.
    pub claude_session_id: Option<String>,
    /// Reserved for manual positioning; v0 clients auto-layout and ignore these.
    pub x: f64,
    pub y: f64,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct NodeContent {
    /// Prompt (user node) or all assistant text of the turn (assistant node).
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolCall>,
    /// Cost of THIS turn in USD: the CLI's `total_cost_usd` (cumulative per session, and a resumed
    /// session inherits its source's total) minus the total last seen for the source session.
    /// Rows written before the per-turn fix hold the cumulative total here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Assistant node: the CLI's cumulative `total_cost_usd` for the session at the end of this
    /// turn, as reported. The next turn that resumes from this node subtracts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Assistant node: unix ms (daemon clock) when the turn left `streaming`, whatever the reason.
    /// Turn duration = `finished_at - created_at`. `None` while running, after a daemon restart
    /// (end time unknown), and for nodes that never ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// Assistant node: why the turn ended. `status` stays `done` / `error`; clients branch on this,
    /// never on `error` text. `None` while running and on rows older than the field (migration 0003
    /// backfills finished turns).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<EndReason>,
    /// HTTP status the CLI reported for a failed API call, for example 529.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_status: Option<u16>,
    /// User node only: the sent user node this one asks again (retry, or edit-and-resend).
    /// Set by `turn.resend`; absent on ordinary messages and deliberate forks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resend_of: Option<NodeId>,
    /// User node only: the effort level the turn asked for (`TurnOptions.effort`); absent when the
    /// client sent none. `model` on a user node likewise holds the model asked for, on an
    /// assistant node the model the CLI reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// User node only: the permission mode the turn ran in; absent when the client sent none (`ask`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
    /// Assistant node: the CLI could not resume the parent's session ("No conversation found"), so
    /// the daemon ran the turn again once without `--resume`, replaying the history as text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume_fallback: bool,
    /// User node only: what was attached to the message (refs, never the bytes; fetch with
    /// `attachment.get`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    // Chat metadata. Only the chat's ROOT node carries it (`chat.update`); a chat is the tree
    // under its root. Absent on every other node.
    /// The chat's title; `None` = the client derives one from the first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_by: Option<Author>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub described_by: Option<Author>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starred: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    #[serde(default, skip_serializing_if = "ItemState::is_active")]
    pub state: ItemState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<i64>,
    /// The chat was closed: it is not drawn on the canvas but stays in the lists (`chat.canvas`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off_canvas: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Image,
    File,
    Diff,
    Note,
}

/// What a client sends with `turn.send`. `data` is standard padded base64 for `image`, UTF-8 text
/// for every other kind. The client reads the bytes itself; the daemon never opens a user path.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentInput {
    pub kind: AttachmentKind,
    /// Display name: "shot.png", "src/store.rs", "Note: retry idea".
    pub name: String,
    /// Required for `image`: `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    pub data: String,
}

/// What the DAG records on the user node: small, never the bytes.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentRef {
    pub id: AttachmentId,
    pub kind: AttachmentKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// Decoded bytes (images) or UTF-8 bytes (text).
    pub size: u64,
}

/// `attachment.get` result: the ref's fields plus `data`, encoded as in [`AttachmentInput`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Attachment {
    #[serde(flatten)]
    pub attachment: AttachmentRef,
    pub data: String,
}

/// A side question ("btw") and its answer. Not a DAG node: it never appears in `node.list`, never
/// takes a turn slot, and Claude's main session never sees it (ADR 0007).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Aside {
    pub id: AsideId,
    pub project_id: ProjectId,
    /// The chat node it was asked from (the context is that node's chain).
    #[serde(default)]
    pub node_id: Option<NodeId>,
    pub question: String,
    /// `streaming`, `done` or `error` (never `draft`).
    pub status: NodeStatus,
    /// `text` = the answer; also `tools`, `cost_usd`, `model`, `error`, `end`.
    pub content: NodeContent,
    pub created_at: i64,
    /// `aside.branch` made this btw a branch: the user node of that branch's first turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_node_id: Option<NodeId>,
}

/// A View: a floating window with tabs (V010-SPEC 4, ADR 0011). Stored by the daemon so the
/// collection panel and Read mode survive restarts. Geometry is canvas layout, not stored here.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct View {
    pub id: ViewId,
    pub project_id: ProjectId,
    /// The node (turn) it was made at: Read mode places it there; its chat is that node's root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    /// The chat or branch (its window's node) whose context gets this View before each message
    /// (V010-SPEC 4 "Link"). `None` = unlinked: sends nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_id: Option<NodeId>,
    pub state: ViewState,
    pub tabs: Vec<ViewTab>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One tab. Content is referenced where the DAG has it (`node_id` + `tool_use_id` for a diff,
/// output or Claude's file) and stored otherwise (`text` for a note or a user's file, `data` for
/// an image). The daemon never opens `path`; it is a label.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ViewTab {
    pub kind: ViewKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `image/png|jpeg|gif|webp`, with `data` (standard padded base64), as in [`AttachmentInput`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Diff,
    File,
    Output,
    Note,
    Image,
    /// The one shared progress tab (the plan card's content comes from `plan.get`).
    Progress,
    /// A value this build does not know (a newer daemon). Never accepted on create/update.
    #[serde(other)]
    Unknown,
}

/// One project's canvas (V010-SPEC 1: each workspace has its own canvas): where the camera was
/// and where each window sits. Written whole by the client (`canvas.set`), read back with
/// `canvas.get`; the daemon only checks and stores it. Entries for windows that no longer exist
/// are kept as sent: the client skips them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct CanvasLayout {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<Camera>,
    pub windows: Vec<WindowPlacement>,
}

/// The canvas camera: the canvas point at the window's top-left, and the zoom (> 0).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

/// A window's place on the canvas, in canvas units. `id` is the chat's root node (`chat`), the
/// node a branch window starts at (`branch`) or the `View` id (`view`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct WindowPlacement {
    pub kind: WindowKind,
    pub id: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    Chat,
    Branch,
    View,
    /// A value this build does not know (a newer client). Never accepted by `canvas.set`.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ViewState {
    #[default]
    Open,
    Minimised,
    Hidden,
    Closed,
    /// A value this build does not know (a newer daemon). Never accepted on create/update.
    #[serde(other)]
    Unknown,
}

/// The CLI's `--effort` levels, in its own words.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    /// The value `claude --effort` takes.
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

/// How tool approvals work for one turn. A closed list on purpose: no client string ever reaches
/// `--permission-mode`, and the CLI's own `auto`, `acceptEdits`, `dontAsk` and `bypassPermissions`
/// (which skip the permission bridge) are not representable (ADR 0006).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Every tool the user's own allow rules do not cover asks (CLI `manual`). The default.
    #[default]
    Ask,
    /// The CLI plans (CLI `plan`). Recorded (`fixtures/claude/plan.ndjson`): it runs no project tools, but
    /// writes its own plan file under `~/.claude/plans/` without any permission request (no card, no
    /// `permission` on that tool row), and the plan comes back as reply text, not as an
    /// `ExitPlanMode` request.
    Plan,
}

impl PermissionMode {
    /// The value `claude --permission-mode` takes.
    pub fn cli_flag(self) -> &'static str {
        match self {
            PermissionMode::Ask => "manual",
            PermissionMode::Plan => "plan",
        }
    }
}

/// What the user chose for one turn. Every field is optional: a client that sends none gets the
/// old behaviour. Sits flat beside `node_id` and `prompt` in `turn.send`'s params.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct TurnOptions {
    /// Model alias or full name for this turn. Overrides the `global/model` setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Passed as `--effort`; absent = the CLI and the user's own settings decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// `ask` (default) or `plan`; any other value (`bypass`, `auto`, ...) fails to parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
}

/// Why a turn ended. `content.error` keeps human-readable text for display only.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    /// `result` with `is_error: false`. The only reason with status `done`.
    Completed,
    /// `turn.cancel`.
    Cancelled,
    /// Error result, `api_error_status` 529.
    Overloaded,
    /// Error result, `api_error_status` 429.
    RateLimited,
    /// Error result, `api_error_status` 401 or 403.
    Auth,
    /// Error result, any other `api_error_status`.
    ApiError,
    /// Error result with no API status (for example max turns).
    CliError,
    /// The `claude` binary did not start.
    SpawnFailed,
    /// The process exited without a `result`.
    Crashed,
    /// Found `streaming` at daemon startup.
    DaemonRestarted,
    /// The turn task panicked.
    Internal,
    /// Never written. What a client reads for a value added after it was built; without this,
    /// a new reason would make an older client fail to parse the whole Node.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
    /// Tool output, truncated by the daemon. `None` while running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default)]
    pub is_error: bool,
    /// Unix ms (daemon clock): when the `tool_use` arrived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// Unix ms (daemon clock): when the `tool_result` arrived. `None` while running or if the
    /// turn ended first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// What the permission bridge did for this call. `None` if it never asked (the user's own
    /// Claude allow rules covered it), and for rows older than the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<ToolPermission>,
}

/// What happened to a tool's approval request.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionOutcome {
    /// The CLI asked, nobody has answered.
    Pending,
    /// `allow`, `allow_always`, or auto-allowed from "allow always" memory.
    Allowed,
    /// `deny`, or `defer` (v0 treats it as deny).
    Denied,
    /// The deadline denied it.
    TimedOut,
    /// The turn ended or was stopped first.
    Cancelled,
    /// What a client reads for a value added after it was built.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ToolPermission {
    pub outcome: PermissionOutcome,
    /// Unix ms (daemon clock): when the CLI asked.
    pub requested_at: i64,
    /// Unix ms: when it was answered. `None` while pending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<i64>,
}

/// A pending tool approval. `AskUserQuestion` arrives here too: `input.questions`
/// holds the questions; answer with `allow` + `updated_input` carrying `answers`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PermissionRequest {
    pub request_id: String,
    pub project_id: ProjectId,
    pub node_id: NodeId,
    pub tool_name: String,
    pub input: Value,
    /// The `ToolCall.id` this request is for, when the CLI said (links the card to the tool row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_reason: Option<String>,
    /// Unix milliseconds; the daemon denies automatically after this.
    pub deadline_ms: i64,
}

/// `inbox.list` result: the Hub's "Waiting on you" across every chat, and what was decided.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Inbox {
    /// Still waiting, soonest deadline first (the same list `events.subscribe` returns).
    pub pending: Vec<PermissionRequest>,
    /// Answered or timed out since `since`, newest first.
    pub decided: Vec<DecidedPermission>,
}

/// A request that waited for the user and was answered or timed out (never an auto-allow or a
/// request dropped because its turn ended). Who: `timed_out` = the deadline; otherwise the user.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DecidedPermission {
    /// What was asked (tool, input, chat node, workspace).
    pub request: PermissionRequest,
    /// `allowed`, `denied` or `timed_out`.
    pub outcome: PermissionOutcome,
    /// Display text ("allowed", "allowed always", "denied", "timed out").
    pub reason: String,
    /// Unix ms.
    pub resolved_at: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Deny,
    /// Allow, and auto-allow this tool for this project until the daemon restarts.
    AllowAlways,
    /// Phase 2. v0 treats it as deny with a message.
    Defer,
}

/// One step of a branch's plan, built by the daemon from Claude's `TaskCreate` / `TaskUpdate`
/// tool calls (ADR 0010). Never read from the CLI's own files.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PlanTask {
    /// The CLI's task id ("1", "2", ...), from `Task #N created successfully`. Unique per chat.
    pub id: String,
    pub subject: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Present-tense label while it runs ("Writing tests").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_form: Option<String>,
    pub status: TaskStatus,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
    /// A value this build does not know (a newer daemon).
    #[serde(other)]
    Unknown,
}

/// What fills a thread's context window at the end of a turn, as the CLI reported it
/// (`get_context_usage`, asked of the turn's own process; see ADR 0006). The daemon normalises the
/// CLI's answer into this so a client never depends on CLI field names.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextUsage {
    /// The assistant node whose turn end this describes.
    pub node_id: NodeId,
    /// Unix ms (daemon clock).
    pub captured_at: i64,
    pub model: String,
    pub total_tokens: u64,
    pub max_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_threshold: Option<u64>,
    /// In the CLI's order; a client sorts.
    pub categories: Vec<ContextCategory>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextCategory {
    /// The CLI's row id, passed through ("memory_files", "skills", ...). Classify on `kind` and `id`,
    /// never on `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The CLI's English label, for display only.
    pub name: String,
    pub tokens: u64,
    pub kind: ContextKind,
    /// The rows under this category (files, skills, tools), when the CLI listed them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ContextItem>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContextKind {
    Used,
    Free,
    /// Reserved for auto-compact.
    Buffer,
    Deferred,
    /// A kind a newer CLI added.
    #[serde(other)]
    Other,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextItem {
    pub name: String,
    pub tokens: u64,
}

// ---------- requests ----------

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub call: Call,
}

/// Every method. Each doc line says what `result` holds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "method", content = "params")]
pub enum Call {
    /// → `Project[]`, trashed ones left out unless `include_trashed`.
    #[serde(rename = "project.list")]
    ProjectList {
        #[serde(default)]
        include_trashed: bool,
    },
    /// → `Project`. Sets what is given: `starred`, `collection` (`""` clears it), `state`
    /// (`trashed` is soft: it stamps `trashed_at`, nothing is deleted). Emits `project_updated`.
    /// `not_found`; `bad_request` for a collection over 60 characters.
    #[serde(rename = "project.update")]
    ProjectUpdate {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        starred: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<ItemState>,
    },
    /// → the chat's root `Node`. Sets what is given on the ROOT node's content (`not_found`;
    /// `bad_request` when `node_id` is not a root). `by` says who writes `title` / `description`:
    /// an `agent` write never replaces an `owner` one (it succeeds and changes nothing); an
    /// `owner` write replaces anything; `""` clears (a cleared title falls back to the client's
    /// derived one). Only the owner may set `starred`, `collection` (`""` clears) or `state`.
    /// Emits `node_updated` when something changed.
    #[serde(rename = "chat.update")]
    ChatUpdate {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        by: Author,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        starred: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<ItemState>,
    },
    /// → the chat's root `Node`. Closes (`true`) or reopens (`false`) a chat on the canvas; a
    /// running turn keeps running. Emits `node_updated` when it changed. `bad_request` when
    /// `node_id` is not a root, `not_found` if unknown.
    #[serde(rename = "chat.canvas")]
    ChatCanvas { node_id: NodeId, off_canvas: bool },
    /// → `Project`. Adding an existing path returns the existing project.
    #[serde(rename = "project.add")]
    ProjectAdd { path: String },
    /// → `Node[]` in tree preorder (see [`preorder`]). Deleted branches are left out.
    #[serde(rename = "node.list")]
    NodeList { project_id: ProjectId },
    /// → `null`. Deletes the branch that starts at `node_id` (soft: it and everything under it
    /// leave `node.list`; `node.restore` undoes). Emits `node_deleted`. `bad_request` for a root
    /// (trash a chat with `chat.update`) or while a turn runs in it; `not_found` if unknown or hidden.
    #[serde(rename = "node.delete")]
    NodeDelete { node_id: NodeId },
    /// → `Node[]`: what came back, in preorder (`[]` when `node_id` was not deleted). Emits
    /// `node_created` for each. `not_found` if unknown.
    #[serde(rename = "node.restore")]
    NodeRestore { node_id: NodeId },
    /// → `Node`: a new empty draft user node under `parent_id` (or a new root).
    #[serde(rename = "branch.create")]
    BranchCreate {
        project_id: ProjectId,
        #[serde(default)]
        parent_id: Option<NodeId>,
    },
    /// → [`TurnStarted`]. Fills `node_id` if it is a draft, else adds a user child to it.
    /// Progress arrives as events on `events.subscribe`. One turn per chat (root), at most
    /// `global/max_concurrent_turns` (default 2) across chats; otherwise `busy` (ADR 0008).
    #[serde(rename = "turn.send")]
    /// `model` / `effort` (all optional, see [`TurnOptions`]) ride beside `prompt`.
    TurnSend {
        node_id: NodeId,
        prompt: String,
        #[serde(flatten)]
        options: TurnOptions,
        /// Images and text the message carries (see [`AttachmentInput`]); limits in PROTOCOL.md.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentInput>,
    },
    /// → [`Aside`] (status `streaming`). Never `busy` because a turn runs; `busy` when two asides
    /// already run. `not_found` for an unknown node.
    #[serde(rename = "aside.ask")]
    AsideAsk { node_id: NodeId, prompt: String },
    /// → `Aside[]` of the project, newest first.
    #[serde(rename = "aside.list")]
    AsideList { project_id: ProjectId },
    /// → `null`. Kills that aside's process; it ends `error` "cancelled". No-op when not running.
    #[serde(rename = "aside.cancel")]
    AsideCancel { aside_id: AsideId },
    /// → `null`. Hides a finished aside (soft: `aside.restore` brings it back). Emits
    /// `aside_deleted`. `bad_request` while it streams, `not_found` if unknown or already deleted.
    #[serde(rename = "aside.delete")]
    AsideDelete { aside_id: AsideId },
    /// → [`Aside`]. Undoes `aside.delete`; emits `aside_updated` (no-op when not deleted).
    /// `not_found` if unknown.
    #[serde(rename = "aside.restore")]
    AsideRestore { aside_id: AsideId },
    /// → [`Aside`] with `branch_node_id`. Makes a branch under the reply the btw forked: a finished
    /// btw's question + answer, carrying its own session (no model call); without one, the
    /// question asked again as a turn. A btw that already has a branch returns it unchanged.
    /// Emits `aside_updated`. `bad_request` before the chat's first reply, `busy` like
    /// `turn.send` (re-ask only), `not_found`.
    #[serde(rename = "aside.branch")]
    AsideBranch { aside_id: AsideId },
    /// → [`CanvasLayout`] of the project (empty when none was saved). `not_found` for an
    /// unknown project.
    #[serde(rename = "canvas.get")]
    CanvasGet { project_id: ProjectId },
    /// → `null`. Replaces the project's canvas layout. `not_found` for an unknown project;
    /// `bad_request` for a non-finite number, a zoom <= 0, a negative size, an `unknown` kind or
    /// more than 4096 windows.
    #[serde(rename = "canvas.set")]
    CanvasSet {
        project_id: ProjectId,
        layout: CanvasLayout,
    },
    /// → `View[]` of the project, oldest first, deleted ones left out.
    #[serde(rename = "view.list")]
    ViewList { project_id: ProjectId },
    /// → [`View`]. Emits `view_updated`. `not_found` for an unknown project or a node (`node_id`,
    /// `linked_id`, a tab's `node_id`) not in it or deleted; `bad_request` for a bad tab.
    #[serde(rename = "view.create")]
    ViewCreate {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        linked_id: Option<NodeId>,
        #[serde(default)]
        state: ViewState,
        tabs: Vec<ViewTab>,
    },
    /// → [`View`]. Sets what is given: `state`, `tabs` (the whole list), `linked_id` (link) or
    /// `unlink: true` (not both). Emits `view_updated`. Errors as `view.create`; `not_found` for an
    /// unknown or deleted View.
    #[serde(rename = "view.update")]
    ViewUpdate {
        view_id: ViewId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<ViewState>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tabs: Option<Vec<ViewTab>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        linked_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unlink: bool,
    },
    /// → `null`. Hides a View (soft: `view.restore` brings it back). Emits `view_deleted`.
    /// `not_found` if unknown or already deleted.
    #[serde(rename = "view.delete")]
    ViewDelete { view_id: ViewId },
    /// → [`View`]. Undoes `view.delete`; emits `view_updated` (no-op when not deleted).
    #[serde(rename = "view.restore")]
    ViewRestore { view_id: ViewId },
    /// → [`Attachment`]. `not_found` for an unknown id.
    #[serde(rename = "attachment.get")]
    AttachmentGet { id: AttachmentId },
    /// → [`TurnStarted`]. Asks the sent user message `node_id` again as a NEW SIBLING turn: a new
    /// user node under the same parent (a new root if `node_id` is a root) with
    /// `content.resend_of = node_id` and the text `prompt` (default: the original text, i.e. a
    /// retry; given, i.e. edit-and-resend). The original turn is never changed (ADR 0005).
    /// Errors: `not_found`, `bad_request` (assistant node, draft, empty prompt), `busy`.
    #[serde(rename = "turn.resend")]
    TurnResend {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    /// → [`ContextUsage`] snapshot taken when assistant node `node_id`'s turn ended, or `null` when
    /// it has none (turn failed or cancelled, the CLI did not answer, node older than the feature,
    /// or not an assistant node). `not_found` for an unknown node.
    #[serde(rename = "context.usage")]
    ContextUsage { node_id: NodeId },
    /// → `PlanTask[]`: the plan of the branch as it stood at `node_id` (the plan of the nearest
    /// ancestor-or-self that has one; `[]` when none). `not_found` for an unknown node.
    #[serde(rename = "plan.get")]
    PlanGet { node_id: NodeId },
    /// → `null`. Stops the running turn of the chat `node_id` belongs to (kills the `claude`
    /// process group); its assistant node ends as Error "cancelled". Without `node_id`: every
    /// running turn (the old meaning, for clients that predate several chats). A chat with no
    /// running turn is a no-op; `not_found` for an unknown node.
    #[serde(rename = "turn.cancel")]
    TurnCancel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
    },
    /// → `PermissionRequest[]` still pending. Afterwards this connection receives the
    /// project's events. Replaces any earlier subscription on the same connection.
    #[serde(rename = "events.subscribe")]
    EventsSubscribe { project_id: ProjectId },
    /// → [`Inbox`]: pending requests across every project, and the decided ones resolved at or
    /// after `since` (unix ms; default 0), newest first, at most 200.
    #[serde(rename = "inbox.list")]
    InboxList {
        #[serde(default)]
        since: i64,
    },
    /// → `null`
    #[serde(rename = "permission.respond")]
    PermissionRespond {
        request_id: String,
        decision: Decision,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_input: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// → the stored JSON value, or `null`
    #[serde(rename = "settings.get")]
    SettingsGet { scope: String, key: String },
    /// → `null`
    #[serde(rename = "settings.set")]
    SettingsSet {
        scope: String,
        key: String,
        value: Value,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TurnStarted {
    pub user_node: Node,
    pub assistant_node: Node,
}

// ---------- responses & events ----------

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Response {
    pub id: u64,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Value),
    Error(RpcError),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct RpcError {
    /// One of: `bad_request`, `not_found`, `busy`, `internal`.
    pub code: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    NodeCreated {
        node: Node,
    },
    /// Status or content changed (turn finished, failed, draft filled).
    NodeUpdated {
        node: Node,
    },
    /// `node.delete` hid this node and everything under it; clients drop them.
    NodeDeleted {
        node_id: NodeId,
    },
    AssistantDelta {
        node_id: NodeId,
        text: String,
    },
    ToolUse {
        node_id: NodeId,
        id: String,
        name: String,
        input: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<i64>,
    },
    ToolResult {
        node_id: NodeId,
        tool_use_id: String,
        content: String,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        finished_at: Option<i64>,
    },
    ControlRequest(PermissionRequest),
    /// A pending request was answered (by any client) or timed out.
    PermissionResolved {
        request_id: String,
        allowed: bool,
        /// Display text only; clients branch on `outcome`.
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<PermissionOutcome>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resolved_at: Option<i64>,
    },
    Result {
        node_id: NodeId,
        text: String,
        /// This turn's cost (see `NodeContent.cost_usd`).
        cost_usd: Option<f64>,
        session_id: Option<String>,
        #[serde(default)]
        usage: Value,
        is_error: bool,
        /// Same as the node's `content.end`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<EndReason>,
    },
    /// A streamed piece of an aside's answer (not persisted into the aside until it finishes).
    AsideDelta {
        aside_id: AsideId,
        text: String,
    },
    /// An aside was created, finished or failed (`status`).
    AsideUpdated {
        aside: Aside,
    },
    /// A workspace changed (`project.update`). Sent to every connection, like permission events,
    /// because every window lists all workspaces.
    ProjectUpdated {
        project: Project,
    },
    /// `aside.delete` hid this aside; every connection drops it (not only the caller).
    AsideDeleted {
        aside_id: AsideId,
    },
    /// A finished turn's context snapshot is stored; fetch the breakdown with `context.usage`.
    /// Small on purpose: every event is also a database row.
    ContextUsage {
        node_id: NodeId,
        total_tokens: u64,
        max_tokens: u64,
    },
    /// The plan stored at `node_id` changed (a turn's or a btw's `TaskCreate` / `TaskUpdate`
    /// succeeded). `tasks` is the whole plan, as `plan.get` would return it for that node.
    PlanUpdated {
        node_id: NodeId,
        tasks: Vec<PlanTask>,
    },
    /// A View was created, changed or restored; carries the whole [`View`].
    ViewUpdated {
        view: View,
    },
    /// `view.delete` hid this View; clients drop it.
    ViewDeleted {
        view_id: ViewId,
    },
    Error {
        node_id: Option<NodeId>,
        message: String,
        /// Same as the node's `content.end`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<EndReason>,
    },
}

/// Anything the daemon writes to a client.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(untagged)]
pub enum ServerMsg {
    Response(Response),
    /// Boxed: `Event` is much bigger than `Response` (clippy `large_enum_variant`).
    Event(Box<Event>),
}

impl ServerMsg {
    pub fn event(e: Event) -> Self {
        ServerMsg::Event(Box::new(e))
    }
}

/// Serialize one message as a single NDJSON line (trailing `\n` included).
pub fn encode<T: Serialize>(msg: &T) -> String {
    // serde_json escapes newlines inside strings, so one message is always one line.
    let mut s = serde_json::to_string(msg).expect("protocol types always serialize");
    s.push('\n');
    s
}

// ---------- shared helpers ----------

/// Tree preorder of `nodes`: `(index into nodes, depth)`. Siblings and roots sort by id
/// (creation order). A node whose parent is missing is treated as a root.
/// Daemon uses it to order `node.list`; clients use it to keep order after events.
pub fn preorder(nodes: &[Node]) -> Vec<(usize, usize)> {
    use std::collections::{HashMap, HashSet};
    let ids: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    let mut children: HashMap<Option<NodeId>, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let parent = n.parent_id.filter(|p| ids.contains(p));
        children.entry(parent).or_default().push(i);
    }
    for list in children.values_mut() {
        list.sort_by_key(|&i| nodes[i].id);
    }
    let mut out = Vec::with_capacity(nodes.len());
    let mut stack: Vec<(usize, usize)> = children
        .get(&None)
        .into_iter()
        .flatten()
        .rev()
        .map(|&i| (i, 0))
        .collect();
    while let Some((i, depth)) = stack.pop() {
        out.push((i, depth));
        if let Some(kids) = children.get(&Some(nodes[i].id)) {
            stack.extend(kids.iter().rev().map(|&k| (k, depth + 1)));
        }
    }
    out
}

/// Socket path: `$CLERSE_SOCKET`, else the per-user runtime dir, else the data dir.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_SOCKET") {
        return p.into();
    }
    let dirs = project_dirs();
    dirs.runtime_dir()
        .unwrap_or_else(|| dirs.data_local_dir())
        .join("clerse.sock")
}

/// Data dir (SQLite lives here): `$CLERSE_DATA_DIR`, else the OS data dir.
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_DATA_DIR") {
        return p.into();
    }
    project_dirs().data_dir().to_path_buf()
}

fn project_dirs() -> directories::ProjectDirs {
    directories::ProjectDirs::from("dev", "clerse", "clerse")
        .expect("no home directory; set CLERSE_DATA_DIR and CLERSE_SOCKET")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: Value) -> Request {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn an_unknown_state_or_author_reads_instead_of_failing() {
        // Review-6 #7: a newer daemon's value must not fail a whole list.
        let s: ItemState = serde_json::from_value(json!("pinned")).unwrap();
        assert_eq!(s, ItemState::Unknown);
        assert!(s.is_active(), "listed like active");
        let a: Author = serde_json::from_value(json!("robot")).unwrap();
        assert_eq!(a, Author::Unknown);
        let p: Project = serde_json::from_value(
            json!({"id": 1, "path": "/p", "name": "p", "created_at": 1, "state": "pinned"}),
        )
        .unwrap();
        assert_eq!(p.state, ItemState::Unknown);
    }

    #[test]
    fn turn_cancel_with_and_without_a_node_round_trips() {
        let r = parse(json!({"id": 1, "method": "turn.cancel", "params": {"node_id": 7}}));
        assert!(matches!(r.call, Call::TurnCancel { node_id: Some(7) }));
        let r = parse(json!({"id": 2, "method": "turn.cancel", "params": {}}));
        assert!(matches!(r.call, Call::TurnCancel { node_id: None }));
    }

    #[test]
    fn requests_parse_from_hand_written_json() {
        // What a human types into socat must work, with or without empty params.
        let r = parse(json!({"id": 1, "method": "project.list", "params": {}}));
        assert_eq!(
            r.call,
            Call::ProjectList {
                include_trashed: false
            }
        );
        let r = parse(json!({"id": 2, "method": "branch.create", "params": {"project_id": 1}}));
        assert_eq!(
            r.call,
            Call::BranchCreate {
                project_id: 1,
                parent_id: None
            }
        );
        let r = parse(json!({"id": 3, "method": "permission.respond",
            "params": {"request_id": "r", "decision": "allow_always"}}));
        assert!(matches!(
            r.call,
            Call::PermissionRespond {
                decision: Decision::AllowAlways,
                ..
            }
        ));
    }

    #[test]
    fn unknown_method_is_an_error() {
        let r: Result<Request, _> = serde_json::from_value(json!({"id": 1, "method": "nope"}));
        assert!(r.is_err());
    }

    #[test]
    fn request_round_trips() {
        let r = Request {
            id: 7,
            call: Call::TurnSend {
                node_id: 3,
                prompt: "hi".into(),
                options: TurnOptions::default(),
                attachments: vec![],
            },
        };
        let line = encode(&r);
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), r);
        assert!(line.contains(r#""method":"turn.send""#));
    }

    #[test]
    fn server_messages_are_told_apart() {
        let ok: ServerMsg = serde_json::from_str(r#"{"id":1,"result":[]}"#).unwrap();
        assert!(matches!(
            ok,
            ServerMsg::Response(Response {
                id: 1,
                outcome: Outcome::Result(_)
            })
        ));
        let err: ServerMsg =
            serde_json::from_str(r#"{"id":2,"error":{"code":"busy","message":"x"}}"#).unwrap();
        assert!(matches!(
            err,
            ServerMsg::Response(Response {
                outcome: Outcome::Error(_),
                ..
            })
        ));
        let ev: ServerMsg =
            serde_json::from_str(r#"{"event":"assistant_delta","node_id":4,"text":"hi"}"#).unwrap();
        assert_eq!(
            ev,
            ServerMsg::event(Event::AssistantDelta {
                node_id: 4,
                text: "hi".into()
            })
        );
    }

    #[test]
    fn control_request_event_is_flat() {
        let ev = Event::ControlRequest(PermissionRequest {
            request_id: "r1".into(),
            project_id: 1,
            node_id: 2,
            tool_name: "Write".into(),
            input: json!({"file_path": "a"}),
            description: None,
            decision_reason: None,
            deadline_ms: 5,
            tool_use_id: None,
        });
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "control_request");
        assert_eq!(v["tool_name"], "Write");
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    fn node(id: NodeId, parent: Option<NodeId>) -> Node {
        Node {
            id,
            project_id: 1,
            parent_id: parent,
            role: Role::User,
            status: NodeStatus::Done,
            content: NodeContent::default(),
            claude_session_id: None,
            x: 0.0,
            y: 0.0,
            created_at: 0,
        }
    }

    #[test]
    fn preorder_walks_branches_depth_first() {
        // 1 ─ 2 ─ 4
        //       └ 3      5 (root)   9 (orphan → root)
        let nodes = vec![
            node(4, Some(2)),
            node(1, None),
            node(3, Some(2)),
            node(2, Some(1)),
            node(5, None),
            node(9, Some(77)),
        ];
        let order: Vec<(NodeId, usize)> = preorder(&nodes)
            .into_iter()
            .map(|(i, d)| (nodes[i].id, d))
            .collect();
        assert_eq!(order, vec![(1, 0), (2, 1), (3, 2), (4, 2), (5, 0), (9, 0)]);
    }

    #[test]
    fn timing_fields_are_optional_and_omitted_when_unset() {
        // Rows and tapes written before the fields existed still parse...
        let old: NodeContent = serde_json::from_str(
            r#"{"text":"a","tools":[{"id":"t","name":"Bash","input":{},"is_error":false}]}"#,
        )
        .unwrap();
        assert_eq!(old.finished_at, None);
        assert_eq!(old.tools[0].started_at, None);
        // ...and unset times never appear on the wire.
        let v = serde_json::to_value(&old).unwrap();
        assert!(v.get("finished_at").is_none() && v["tools"][0].get("started_at").is_none());
        let t = ToolCall {
            started_at: Some(5),
            finished_at: Some(9),
            ..Default::default()
        };
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(
            (v["started_at"].as_i64(), v["finished_at"].as_i64()),
            (Some(5), Some(9))
        );
        let ev: Event = serde_json::from_str(
            r#"{"event":"tool_result","node_id":1,"tool_use_id":"t","content":"","is_error":false}"#,
        )
        .unwrap();
        assert!(matches!(
            ev,
            Event::ToolResult {
                finished_at: None,
                ..
            }
        ));
    }

    #[test]
    fn end_reason_unknown_values_do_not_break_a_node() {
        let c: NodeContent = serde_json::from_str(r#"{"end":"some_future_reason"}"#).unwrap();
        assert_eq!(c.end, Some(EndReason::Unknown));
        let c: NodeContent =
            serde_json::from_str(r#"{"end":"rate_limited","api_status":429}"#).unwrap();
        assert_eq!(
            (c.end, c.api_status),
            (Some(EndReason::RateLimited), Some(429))
        );
        assert!(
            !serde_json::to_string(&NodeContent::default())
                .unwrap()
                .contains("end")
        );
        let ev: Event =
            serde_json::from_str(r#"{"event":"error","node_id":1,"message":"x"}"#).unwrap();
        assert!(matches!(ev, Event::Error { reason: None, .. }));
    }

    #[test]
    fn permission_fields_are_optional_and_unknown_outcomes_parse() {
        let t: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
        assert_eq!(t.permission, None);
        let t: ToolCall = serde_json::from_str(
            r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"timed_out","requested_at":1,"resolved_at":2}}"#,
        )
        .unwrap();
        assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::TimedOut);
        let t: ToolCall = serde_json::from_str(
            r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"later","requested_at":1}}"#,
        )
        .unwrap();
        assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::Unknown);
        let ev: Event = serde_json::from_str(
            r#"{"event":"permission_resolved","request_id":"r","allowed":true,"reason":"x"}"#,
        )
        .unwrap();
        assert!(matches!(
            ev,
            Event::PermissionResolved {
                outcome: None,
                tool_use_id: None,
                ..
            }
        ));
    }

    #[test]
    fn turn_resend_parses_with_and_without_prompt() {
        let r = parse(json!({"id": 1, "method": "turn.resend", "params": {"node_id": 3}}));
        assert_eq!(
            r.call,
            Call::TurnResend {
                node_id: 3,
                prompt: None
            }
        );
        let r = parse(json!({"id": 2, "method": "turn.resend",
            "params": {"node_id": 3, "prompt": "again"}}));
        assert_eq!(
            r.call,
            Call::TurnResend {
                node_id: 3,
                prompt: Some("again".into())
            }
        );
        let line = encode(&Request {
            id: 3,
            call: Call::TurnResend {
                node_id: 3,
                prompt: None,
            },
        });
        assert!(!line.contains("prompt"), "{line}");
        let c: NodeContent = serde_json::from_str(r#"{"text":"x","resend_of":7}"#).unwrap();
        assert_eq!(c.resend_of, Some(7));
    }

    #[test]
    fn turn_send_options_are_flat_optional_and_closed() {
        // Without options (the old socat line) it still parses, with defaults.
        let r = parse(json!({"id": 1, "method": "turn.send",
            "params": {"node_id": 1, "prompt": "hi"}}));
        assert_eq!(
            r.call,
            Call::TurnSend {
                node_id: 1,
                prompt: "hi".into(),
                options: TurnOptions::default(),
                attachments: vec![],
            }
        );
        // With options they sit beside node_id/prompt and round-trip.
        let call = Call::TurnSend {
            node_id: 1,
            prompt: "hi".into(),
            options: TurnOptions {
                model: Some("opus".into()),
                effort: Some(Effort::Xhigh),
                permission_mode: Some(PermissionMode::Plan),
            },
            attachments: vec![],
        };
        let req = Request { id: 4, call };
        let line = encode(&req);
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            v["params"],
            json!({"node_id": 1, "prompt": "hi", "model": "opus", "effort": "xhigh", "permission_mode": "plan"})
        );
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), req);
        // The effort list is closed: an unknown level is a parse error, not a CLI argument.
        let bad: Result<Request, _> =
            serde_json::from_value(json!({"id": 1, "method": "turn.send",
            "params": {"node_id": 1, "prompt": "x", "effort": "ultra"}}));
        assert!(bad.is_err());
        // The mode list is closed too: plan parses, anything that skips the bridge does not.
        for (mode, ok) in [
            ("ask", true),
            ("plan", true),
            ("bypass", false),
            ("auto", false),
            ("bypassPermissions", false),
            ("acceptEdits", false),
            ("manual", false),
        ] {
            let r: Result<Request, _> = serde_json::from_value(json!({"id": 1,
                "method": "turn.send",
                "params": {"node_id": 1, "prompt": "x", "permission_mode": mode}}));
            assert_eq!(r.is_ok(), ok, "{mode}");
        }
        assert_eq!(PermissionMode::default().cli_flag(), "manual");
        assert_eq!(PermissionMode::Plan.cli_flag(), "plan");
        // Effort on a node row.
        let c: NodeContent = serde_json::from_str(r#"{"effort":"max"}"#).unwrap();
        assert_eq!(c.effort, Some(Effort::Max));
        let empty = serde_json::to_string(&NodeContent::default()).unwrap();
        assert!(
            !empty.contains("effort")
                && !empty.contains("resume_fallback")
                && !empty.contains("permission_mode")
        );
        let c: NodeContent = serde_json::from_str(r#"{"resume_fallback":true}"#).unwrap();
        assert!(c.resume_fallback);
    }

    #[test]
    fn attachments_ride_on_turn_send_and_refs_on_the_node() {
        // Without the field (an old client) it parses to empty and is not written back.
        let r =
            parse(json!({"id": 1, "method": "turn.send", "params": {"node_id": 1, "prompt": "x"}}));
        let Call::TurnSend { attachments, .. } = &r.call else {
            panic!()
        };
        assert!(attachments.is_empty());
        assert!(!encode(&r).contains("attachments"));
        // With attachments: flat beside the options, round-trips.
        let r = parse(
            json!({"id": 2, "method": "turn.send", "params": {"node_id": 1, "prompt": "x",
            "model": "haiku", "attachments": [
              {"kind": "image", "name": "a.png", "media_type": "image/png", "data": "AAAA"},
              {"kind": "note", "name": "Note: n", "data": "hello"}]}}),
        );
        let Call::TurnSend {
            attachments,
            options,
            ..
        } = &r.call
        else {
            panic!()
        };
        assert_eq!(
            (attachments.len(), attachments[1].media_type.clone()),
            (2, None)
        );
        assert_eq!(options.model.as_deref(), Some("haiku"));
        assert_eq!(serde_json::from_str::<Request>(&encode(&r)).unwrap(), r);
        assert!(serde_json::from_value::<Request>(json!({"id": 1, "method": "turn.send",
            "params": {"node_id": 1, "prompt": "x", "attachments": [{"kind": "video", "name": "n", "data": ""}]}})).is_err());
        let g = parse(json!({"id": 3, "method": "attachment.get", "params": {"id": 9}}));
        assert_eq!(g.call, Call::AttachmentGet { id: 9 });
        // An old node row has no `attachments`; refs round-trip and an empty list is not written.
        let c: NodeContent = serde_json::from_str(r#"{"text":"a"}"#).unwrap();
        assert!(c.attachments.is_empty());
        assert!(!serde_json::to_string(&c).unwrap().contains("attachments"));
        let a = Attachment {
            attachment: AttachmentRef {
                id: 1,
                kind: AttachmentKind::File,
                name: "f".into(),
                media_type: None,
                size: 3,
            },
            data: "abc".into(),
        };
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(
            v,
            json!({"id": 1, "kind": "file", "name": "f", "size": 3, "data": "abc"})
        );
        assert_eq!(serde_json::from_value::<Attachment>(v).unwrap(), a);
    }

    #[test]
    fn aside_calls_and_events_round_trip() {
        for (v, want) in [
            (
                json!({"id": 1, "method": "aside.ask", "params": {"node_id": 3, "prompt": "why?"}}),
                Call::AsideAsk {
                    node_id: 3,
                    prompt: "why?".into(),
                },
            ),
            (
                json!({"id": 2, "method": "aside.list", "params": {"project_id": 1}}),
                Call::AsideList { project_id: 1 },
            ),
            (
                json!({"id": 3, "method": "aside.cancel", "params": {"aside_id": 4}}),
                Call::AsideCancel { aside_id: 4 },
            ),
            (
                json!({"id": 4, "method": "aside.delete", "params": {"aside_id": 4}}),
                Call::AsideDelete { aside_id: 4 },
            ),
            (
                json!({"id": 5, "method": "aside.branch", "params": {"aside_id": 4}}),
                Call::AsideBranch { aside_id: 4 },
            ),
            (
                json!({"id": 6, "method": "aside.restore", "params": {"aside_id": 4}}),
                Call::AsideRestore { aside_id: 4 },
            ),
        ] {
            assert_eq!(parse(v).call, want);
        }
        let aside = Aside {
            id: 4,
            project_id: 1,
            node_id: Some(3),
            question: "q".into(),
            status: NodeStatus::Done,
            content: NodeContent {
                text: "a".into(),
                ..Default::default()
            },
            created_at: 7,
            branch_node_id: Some(9),
        };
        let v = serde_json::to_value(&aside).unwrap();
        assert_eq!(v["branch_node_id"], 9);
        assert_eq!(serde_json::from_value::<Aside>(v).unwrap(), aside);
        // Older daemons omit the link: no branch.
        let old: Aside = serde_json::from_value(json!({"id": 1, "project_id": 1,
            "question": "q", "status": "done", "content": {}, "created_at": 1}))
        .unwrap();
        assert_eq!(old.branch_node_id, None);
        for ev in [
            Event::AsideDelta {
                aside_id: 4,
                text: "x".into(),
            },
            Event::AsideUpdated { aside },
            Event::AsideDeleted { aside_id: 4 },
        ] {
            let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
            assert!(v["event"].as_str().unwrap().starts_with("aside_"));
            assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        }
    }

    #[test]
    fn view_calls_records_and_events_round_trip() {
        let tab = ViewTab {
            kind: ViewKind::Note,
            title: "idea".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some("try x".into()),
            media_type: None,
            data: None,
        };
        for (v, want) in [
            (
                json!({"id": 1, "method": "view.list", "params": {"project_id": 1}}),
                Call::ViewList { project_id: 1 },
            ),
            (
                json!({"id": 2, "method": "view.create", "params": {"project_id": 1, "node_id": 3, "state": "open",
                    "tabs": [{"kind": "note", "title": "idea", "text": "try x"}]}}),
                Call::ViewCreate {
                    project_id: 1,
                    node_id: Some(3),
                    linked_id: None,
                    state: ViewState::Open,
                    tabs: vec![tab.clone()],
                },
            ),
            (
                json!({"id": 3, "method": "view.update", "params": {"view_id": 2,
                    "state": "minimised", "unlink": true}}),
                Call::ViewUpdate {
                    view_id: 2,
                    state: Some(ViewState::Minimised),
                    tabs: None,
                    linked_id: None,
                    unlink: true,
                },
            ),
            (
                json!({"id": 4, "method": "view.delete", "params": {"view_id": 2}}),
                Call::ViewDelete { view_id: 2 },
            ),
            (
                json!({"id": 5, "method": "view.restore", "params": {"view_id": 2}}),
                Call::ViewRestore { view_id: 2 },
            ),
        ] {
            let r = parse(v.clone());
            assert_eq!(r.call, want);
            assert_eq!(serde_json::to_value(&r).unwrap(), v);
        }
        let view = View {
            id: 2,
            project_id: 1,
            node_id: Some(3),
            linked_id: Some(1),
            state: ViewState::Hidden,
            tabs: vec![tab],
            created_at: 5,
            updated_at: 6,
        };
        let v = serde_json::to_value(&view).unwrap();
        assert_eq!(v["state"], "hidden");
        assert_eq!(serde_json::from_value::<View>(v).unwrap(), view);
        // A newer daemon's kind or state reads as Unknown instead of failing the list.
        let t: ViewTab = serde_json::from_value(json!({"kind": "terminal", "title": "t"})).unwrap();
        assert_eq!(t.kind, ViewKind::Unknown);
        let s: ViewState = serde_json::from_value(json!("docked")).unwrap();
        assert_eq!(s, ViewState::Unknown);
        for ev in [
            Event::ViewUpdated { view },
            Event::ViewDeleted { view_id: 2 },
        ] {
            let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
            assert!(v["event"].as_str().unwrap().starts_with("view_"));
            assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        }
    }

    #[test]
    fn canvas_get_set_and_layout_round_trip() {
        let r = parse(json!({"id": 1, "method": "canvas.get", "params": {"project_id": 2}}));
        assert_eq!(r.call, Call::CanvasGet { project_id: 2 });
        let layout = CanvasLayout {
            camera: Some(Camera {
                x: -10.0,
                y: 4.5,
                zoom: 1.25,
            }),
            windows: vec![WindowPlacement {
                kind: WindowKind::View,
                id: 7,
                x: 1.0,
                y: 2.0,
                w: 300.0,
                h: 200.0,
            }],
        };
        let r = parse(
            json!({"id": 2, "method": "canvas.set", "params": {"project_id": 2,
            "layout": {"camera": {"x": -10.0, "y": 4.5, "zoom": 1.25},
                "windows": [{"kind": "view", "id": 7, "x": 1.0, "y": 2.0, "w": 300.0, "h": 200.0}]}}}),
        );
        assert_eq!(
            r.call,
            Call::CanvasSet {
                project_id: 2,
                layout: layout.clone()
            }
        );
        // Nothing saved yet reads as the empty layout; an unknown kind reads as `unknown`.
        assert_eq!(
            serde_json::from_value::<CanvasLayout>(json!({})).unwrap(),
            CanvasLayout::default()
        );
        let w: WindowPlacement = serde_json::from_value(
            json!({"kind": "terminal", "id": 1, "x": 0, "y": 0, "w": 1, "h": 1}),
        )
        .unwrap();
        assert_eq!(w.kind, WindowKind::Unknown);
        let v = serde_json::to_value(&layout).unwrap();
        assert_eq!(serde_json::from_value::<CanvasLayout>(v).unwrap(), layout);
    }

    #[test]
    fn inbox_list_and_its_result_round_trip() {
        let r = parse(json!({"id": 1, "method": "inbox.list", "params": {"since": 5}}));
        assert_eq!(r.call, Call::InboxList { since: 5 });
        let r = parse(json!({"id": 2, "method": "inbox.list", "params": {}}));
        assert_eq!(r.call, Call::InboxList { since: 0 });
        let req = PermissionRequest {
            request_id: "4:1".into(),
            project_id: 1,
            node_id: 4,
            tool_name: "Write".into(),
            input: json!({"file_path": "a"}),
            tool_use_id: None,
            description: None,
            decision_reason: None,
            deadline_ms: 9,
        };
        let inbox = Inbox {
            pending: vec![req.clone()],
            decided: vec![DecidedPermission {
                request: req,
                outcome: PermissionOutcome::Denied,
                reason: "denied".into(),
                resolved_at: 8,
            }],
        };
        let v = serde_json::to_value(&inbox).unwrap();
        assert_eq!(v["decided"][0]["outcome"], "denied");
        assert_eq!(v["decided"][0]["request"]["tool_name"], "Write");
        assert_eq!(serde_json::from_value::<Inbox>(v).unwrap(), inbox);
    }

    #[test]
    fn node_delete_restore_and_node_deleted_round_trip() {
        let r = parse(json!({"id": 1, "method": "node.delete", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::NodeDelete { node_id: 5 });
        let r = parse(json!({"id": 2, "method": "node.restore", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::NodeRestore { node_id: 5 });
        let ev = Event::NodeDeleted { node_id: 5 };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v, json!({"event": "node_deleted", "node_id": 5}));
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    #[test]
    fn chat_canvas_round_trips_and_off_canvas_is_omitted_when_false() {
        let r = parse(json!({"id": 1, "method": "chat.canvas",
            "params": {"node_id": 3, "off_canvas": true}}));
        assert_eq!(
            r.call,
            Call::ChatCanvas {
                node_id: 3,
                off_canvas: true
            }
        );
        let c = NodeContent {
            off_canvas: true,
            ..Default::default()
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["off_canvas"], true);
        assert_eq!(serde_json::from_value::<NodeContent>(v).unwrap(), c);
        let v = serde_json::to_value(NodeContent::default()).unwrap();
        assert!(v.get("off_canvas").is_none(), "{v}");
    }

    #[test]
    fn plan_call_event_and_task_round_trip() {
        let r = parse(json!({"id": 1, "method": "plan.get", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::PlanGet { node_id: 5 });
        let ev = Event::PlanUpdated {
            node_id: 5,
            tasks: vec![PlanTask {
                id: "1".into(),
                subject: "s".into(),
                description: String::new(),
                active_form: Some("Doing s".into()),
                status: TaskStatus::InProgress,
            }],
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "plan_updated");
        assert_eq!(v["tasks"][0]["status"], "in_progress");
        assert!(v["tasks"][0].get("description").is_none());
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        // A status a newer daemon adds is `unknown`, not a parse failure.
        let t: PlanTask =
            serde_json::from_str(r#"{"id":"2","subject":"x","status":"blocked"}"#).unwrap();
        assert_eq!(t.status, TaskStatus::Unknown);
    }

    #[test]
    fn context_usage_call_event_and_record_round_trip() {
        let r = parse(json!({"id": 1, "method": "context.usage", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::ContextUsage { node_id: 5 });
        let ev = Event::ContextUsage {
            node_id: 5,
            total_tokens: 42_000,
            max_tokens: 1_000_000,
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "context_usage");
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);

        let u = ContextUsage {
            node_id: 5,
            captured_at: 9,
            model: "m".into(),
            total_tokens: 10,
            max_tokens: 100,
            auto_compact_threshold: None,
            categories: vec![ContextCategory {
                id: Some("skills".into()),
                name: "Skills".into(),
                tokens: 4,
                kind: ContextKind::Used,
                items: vec![ContextItem {
                    name: "x".into(),
                    tokens: 4,
                }],
            }],
        };
        let v = serde_json::to_value(&u).unwrap();
        assert!(v.get("auto_compact_threshold").is_none());
        assert_eq!(serde_json::from_value::<ContextUsage>(v).unwrap(), u);
        // A kind a newer CLI adds is `other`, not a parse failure.
        let c: ContextCategory =
            serde_json::from_str(r#"{"name":"n","tokens":1,"kind":"someday"}"#).unwrap();
        assert_eq!((c.kind, c.id, c.items.len()), (ContextKind::Other, None, 0));
    }

    #[test]
    fn chat_and_project_updates_round_trip_and_old_rows_read() {
        let r = parse(json!({"id": 1, "method": "chat.update",
            "params": {"node_id": 3, "title": "T", "by": "owner", "state": "trashed"}}));
        assert_eq!(
            r.call,
            Call::ChatUpdate {
                node_id: 3,
                title: Some("T".into()),
                description: None,
                by: Author::Owner,
                starred: None,
                collection: None,
                state: Some(ItemState::Trashed),
            }
        );
        let r = parse(json!({"id": 2, "method": "project.update",
            "params": {"project_id": 1, "starred": true, "collection": ""}}));
        assert_eq!(
            r.call,
            Call::ProjectUpdate {
                project_id: 1,
                starred: Some(true),
                collection: Some(String::new()),
                state: None,
            }
        );
        // `include_trashed` defaults to false.
        let r = parse(json!({"id": 3, "method": "project.list", "params": {}}));
        assert_eq!(
            r.call,
            Call::ProjectList {
                include_trashed: false
            }
        );
        // A project from an old daemon (four fields) reads as active, unstarred.
        let p: Project =
            serde_json::from_value(json!({"id": 1, "path": "/p", "name": "p", "created_at": 5}))
                .unwrap();
        assert_eq!(
            (p.starred, p.state, p.collection.clone()),
            (false, ItemState::Active, None)
        );
        // New fields are omitted while default, so old clients see the old shape.
        assert_eq!(
            serde_json::to_value(&p).unwrap(),
            json!({"id": 1, "path": "/p", "name": "p", "created_at": 5})
        );
        let ev = Event::ProjectUpdated {
            project: Project {
                starred: true,
                state: ItemState::Archived,
                ..p
            },
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "project_updated");
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }
}
