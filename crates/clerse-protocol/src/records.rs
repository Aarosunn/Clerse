//! Records and small shared types: what the daemon stores and both sides pass around.

use crate::accounts::{Driver, first_account};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod canvas;
mod permissions;
mod tools;
mod usage;
pub use canvas::*;
use permissions::some_mode;
pub use permissions::*;
pub use tools::*;
pub use usage::*;

pub type ProjectId = i64;

pub type CollectionId = i64;

pub type NodeId = i64;

pub type AttachmentId = i64;

pub type AsideId = i64;

pub type ViewId = i64;

pub type AccountId = i64;

pub type AgentId = i64;

pub type ShellId = i64;

/// Raised with every change of the protocol that a client or daemon of the other side of it would
/// get wrong (a renamed field, a call that means something else); not for an addition.
/// 1 was v0.1.0, which had no `daemon.version`.
pub const PROTOCOL: u32 = 2;

/// Answer to `daemon.version`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DaemonVersion {
    /// The daemon's release, `"0.2.0"`: for display.
    pub version: String,
    /// Its [`PROTOCOL`]: another number than the client's own = do not go on with this daemon.
    pub protocol: u32,
    /// When it started. Another one than before = another daemon.
    #[serde(default)]
    pub started_at: i64,
    #[serde(flatten)]
    pub work: Work,
    /// The daemon found a database it can't use (of a development build) and began an empty one:
    /// the path it keeps the old one at. Only in the first answer after that start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub put_aside: Option<String>,
    /// Its program file is another one by now: Clerse was installed again, maybe with the same
    /// release (a development build). An app that starts goes on with the new one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
}

/// What a daemon works on now, in every workspace: what a stop would cut off. While there is any,
/// `daemon.stop` is `busy`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Work {
    pub turns: u32,
    /// Side questions (btw).
    pub asides: u32,
    /// Chats Claude writes a description of.
    pub descriptions: u32,
    /// Commands in the background.
    pub shells: u32,
    /// Agents: of a turn, and those that work on in the background after theirs.
    pub agents: u32,
}

impl Work {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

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

/// Where a workspace or chat lives in the lists: Recent (active) or Archive. Archive is soft:
/// nothing is ever deleted.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    #[default]
    Active,
    /// `"trashed"` (Trash, before migration 0017) still reads as archived: a tape, an old client
    /// or a daemon not yet migrated must not bring a trashed item back as active.
    #[serde(alias = "trashed")]
    Archived,
    /// A value this build does not know (a newer daemon): listed like `Active`.
    #[serde(other)]
    Unknown,
}

impl ItemState {
    pub fn is_active(&self) -> bool {
        matches!(self, ItemState::Active | ItemState::Unknown)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Project {
    pub id: ProjectId,
    /// Absolute path of the working directory `claude` runs in.
    pub path: String,
    pub name: String,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
    /// The collection it is in: [`INBOX`] unless it was given another (`project.update`).
    /// Archived workspaces keep theirs. Omitted on the wire while it is the Inbox.
    #[serde(default = "inbox", skip_serializing_if = "is_inbox")]
    pub collection_id: CollectionId,
    #[serde(default, skip_serializing_if = "ItemState::is_active")]
    pub state: ItemState,
    /// Unix milliseconds, UTC: when adding its folder again or a message sent in it last brought
    /// it back from Archive (an undo of an archive does not count). The Hub's Recent counts it
    /// as activity, so a restored canvas goes to the top. Omitted on the wire while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_at: Option<i64>,
}

impl Default for Project {
    /// An empty record in the Inbox (a derived default would put it in collection 0, which
    /// never exists).
    fn default() -> Project {
        Project {
            id: 0,
            path: String::new(),
            name: String::new(),
            created_at: 0,
            collection_id: INBOX,
            state: ItemState::Active,
            restored_at: None,
        }
    }
}

/// The Inbox: always the first collection, never deleted or moved. A workspace that was given no
/// other collection is in it, and deleting a collection moves that collection's workspaces here.
/// Migration 0018 seeds it with this id.
pub const INBOX: CollectionId = 1;

fn inbox() -> CollectionId {
    INBOX
}

fn is_inbox(id: &CollectionId) -> bool {
    *id == INBOX
}

/// A named group of workspaces, in the Hub sidebar's order (`collection.*`). Every workspace is in
/// exactly one ([`Project::collection_id`]); a collection may be empty. How many workspaces it
/// holds is not stored: clients count their `project.list`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    /// Its place in the list: 0 is the Inbox, then 1, 2, ... with no gaps.
    pub position: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    /// A value this build does not know (a newer daemon): show nothing for the node.
    #[serde(other)]
    Unknown,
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
    /// A value this build does not know (a newer daemon): neither running nor failed.
    #[serde(other)]
    Unknown,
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
    /// The account that ran the turn (a user node: that was asked).
    #[serde(default = "first_account")]
    pub account_id: AccountId,
    /// The CLI's session id for this assistant turn, in that account; children resume from it.
    pub claude_session_id: Option<String>,
    /// Reserved for manual positioning; v0 clients auto-layout and ignore these.
    pub x: f64,
    pub y: f64,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
}

/// What a message is the start of. Ask them of its first attempt (`content.resend_of`): that one
/// keeps what belongs to the message's place.
impl Node {
    /// It heads a branch: a window made from a message or a reply of another one. `/clear` of that
    /// window makes it a chat of its own (`content.detached_from`).
    pub fn is_branch(&self) -> bool {
        self.content.branch_head && self.content.detached_from.is_none()
    }

    /// It heads a chat. Not every root does: a branch made at a chat's first message has nothing
    /// above it either.
    pub fn is_chat(&self) -> bool {
        self.parent_id.is_none() && !self.is_branch()
    }

    /// The next node on the way to the head of the chat this one is in; `None`: it is that head.
    pub fn toward_chat(&self) -> Option<NodeId> {
        (self.parent_id)
            .or(self.content.resend_of)
            .or(self.content.branch_of.filter(|_| self.is_branch()))
    }
}

/// The chat in whose section the window of chat `root` stands: the one it was cut from by `/clear`
/// (`content.detached_from`), again if that one was cut loose too, else `root` itself. Stops where
/// `node` finds nothing (deleted) and at a chat it has already been to.
pub fn section_chat<'a>(node: impl Fn(NodeId) -> Option<&'a Node>, root: NodeId) -> NodeId {
    let mut seen = vec![root];
    let mut at = root;
    while let Some(cut_from) = node(at).and_then(|n| n.content.detached_from) {
        let mut path = vec![];
        let mut next = Some(cut_from);
        while let Some(id) = next.filter(|id| !path.contains(id)) {
            let Some(n) = node(id) else { return at };
            path.push(id);
            next = n.toward_chat();
        }
        let Some(&chat) = path.last().filter(|c| !seen.contains(c)) else {
            return at;
        };
        seen.push(chat);
        at = chat;
    }
    at
}

/// See `NodeContent.replayed`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Replayed {
    /// How many of the older messages did not fit, so the session was not told them.
    #[serde(default)]
    pub left_out: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct NodeContent {
    /// Prompt (user node) or all assistant text of the turn (assistant node). Where a tool call
    /// fell in it is [`ToolCall::text_offset`].
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolCall>,
    /// Assistant node: what the model thought, in the order it did (`capabilities.thinking`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thinking: Vec<Thinking>,
    /// Assistant node: where in the reply the CLI summarised the chat to make room, in order. From
    /// there on the model knows only the summary of what was before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compactions: Vec<Compaction>,
    /// Assistant node: what filled the context window after its last call to the model so far, in
    /// tokens, if the CLI says so while it works. Its full answer ([`ContextUsage`]) comes later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    /// Cost of THIS turn in USD: the CLI's `total_cost_usd` (cumulative per session, and a resumed
    /// session inherits its source's total) minus the total last seen for the source session.
    /// Rows written before the per-turn fix hold the cumulative total here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Assistant node: the CLI's cumulative `total_cost_usd` for the session at the end of this
    /// turn, as reported. The next turn that resumes from this node subtracts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_cost_usd: Option<f64>,
    /// Assistant node: this turn's token counts from the CLI's `result.usage`; absent on older
    /// rows and turns that reported no token counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TurnUsage>,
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
    /// User node only: this is a retry or an edit of a message, and here is the first attempt at
    /// it (never another retry). Set by `turn.resend`; absent on the first attempt itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resend_of: Option<NodeId>,
    /// User node only: [`Request::id`](crate::Request) of the `turn.send` or `turn.resend` that sent
    /// it. A client that picks ids no other one has finds its own message by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<u64>,
    /// User node only: another attempt at the same message stands in its place (ADR 0024). It and
    /// what follows it are out of the window's line until `turn.restore`. Exactly one attempt at
    /// a message is not replaced.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
    /// User node: nobody wrote this message, it tells the CLI how that background shell ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_id: Option<ShellId>,
    /// User node: nobody wrote this message. The CLI started a turn by itself, and `text` says what
    /// woke it ("Agent “x” finished").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub woken: bool,
    /// On every node of an agent's own chat, branches made in it too: that agent. Such a chat is no
    /// chat of the project: `node.list` leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
    /// It was made as the head of a branch: a window beside another one. Ask [`Node::is_branch`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub branch_head: bool,
    /// Head of a branch only: the message (its first attempt) it was made at, so that is one more
    /// version of it. Absent on a branch made at the end of a chat, before anything followed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_of: Option<NodeId>,
    /// User node only: the effort level the turn asked for (`TurnOptions.effort`); absent when the
    /// client sent none. `model` on a user node likewise holds the model asked for, on an
    /// assistant node the model the CLI reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// User node only: the permission mode the turn ran in; absent on a draft.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some_mode"
    )]
    pub permission_mode: Option<PermissionMode>,
    /// Assistant node: the CLI could not resume the parent's session ("No conversation found"), so
    /// the daemon ran the turn again once without `--resume`, replaying the history as text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume_fallback: bool,
    /// Assistant node: the turn began in a session that had nothing of the chat (another account
    /// goes on, the session was lost, or the last reply failed), so what was said before went along
    /// as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replayed: Option<Replayed>,
    /// User node only: what was attached to the message (refs, never the bytes; fetch with
    /// `attachment.get`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    // Chat and branch metadata (`chat.update`). Root nodes and branch heads carry `title` /
    // `description`; only a chat's root node carries `collection`, `state`, and `off_canvas`.
    /// The chat's title; `None` = the client derives one from the first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_by: Option<Author>,
    /// The user named this chat or branch in its own tab, which shows the title from then on
    /// (before: "Chat" or "Branch"). `chat.clear` resets it with the title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tab_named: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub described_by: Option<Author>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    #[serde(default, skip_serializing_if = "ItemState::is_active")]
    pub state: ItemState,
    /// The chat was closed: it is not drawn on the canvas but stays in the lists (`chat.canvas`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off_canvas: bool,
    /// Which `/clear` epoch of its window this node was created in (ADR 0015, migration 0021).
    /// Starts at 0 and increments on each `chat.clear`; omitted on the wire while 0.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub session_epoch: u32,
    /// Present only on a window head node (chat root or branch head) that has been cleared at
    /// least once: the window's current `session_epoch`. When greater than the last message's
    /// `session_epoch`, a "cleared" divider sits at the bottom of the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_session_epoch: Option<u32>,
    /// Assistant node only: whether the reply is hidden (collapsed to a line in the UI).
    /// Display-only: Claude's history / transcript is unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Assistant node only: owner's display-only replacement text for this reply.
    /// Original `text` stays unchanged and is what Claude has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_text: Option<String>,
    /// Branch head node only: whether the branch is docked onto its parent message's version
    /// switcher rather than shown as its own tile. Persisted in `content_json`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub docked: bool,
    /// Root node only: `chat.clear` cut this chat loose from the messages it cleared, and here is
    /// the head of the window that was cleared. The chat is on its own (session, sends, lists);
    /// its window stays where it was ([`section_chat`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached_from: Option<NodeId>,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Image,
    File,
    Diff,
    Note,
    /// A value this build does not know (a newer daemon): read as a file, refused when sent.
    #[serde(other)]
    Unknown,
}

/// What a client sends with `turn.send`. `data` is standard padded base64 for `image`, UTF-8 text
/// for every other kind. The client reads the bytes itself; the daemon never opens a user path.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentInput {
    #[serde(deserialize_with = "known_kind")]
    pub kind: AttachmentKind,
    /// Display name: "shot.png", "src/store.rs", "Note: retry idea".
    pub name: String,
    /// Required for `image`: `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    pub data: String,
}

/// Reading a node takes a kind it does not know; sending one is refused.
fn known_kind<'de, D: serde::Deserializer<'de>>(d: D) -> Result<AttachmentKind, D::Error> {
    match AttachmentKind::deserialize(d)? {
        AttachmentKind::Unknown => Err(serde::de::Error::custom(
            "an attachment's kind is image, file, diff or note",
        )),
        kind => Ok(kind),
    }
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
    /// The View it is a copy of: one linked to the chat, which the daemon added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_id: Option<ViewId>,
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
    /// The account it was asked on: the one of the chat's last turn.
    #[serde(default = "first_account")]
    pub account_id: AccountId,
    /// `streaming`, `done` or `error` (never `draft`).
    pub status: NodeStatus,
    /// `text` = the answer; also `tools`, `cost_usd`, `model`, `error`, `end`.
    pub content: NodeContent,
    pub created_at: i64,
    /// `aside.branch` made this btw a branch: the user node of that branch's first turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_node_id: Option<NodeId>,
}

/// What the user chose for one turn. Every field is optional: a client that sends none gets the
/// old behaviour. Sits flat beside `node_id` and `prompt` in `turn.send`'s params.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct TurnOptions {
    /// Who runs the turn. Absent = the account the chat last used, else [`FIRST_ACCOUNT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<AccountId>,
    /// Model alias or full name for this turn. Overrides the `global/model` setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// One of the model's [`Model::efforts`]; absent = the CLI and the user's own settings decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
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
    /// Error result, `api_error_status` 401, or the CLI has no login.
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
    /// The reply could not be written to the database (the disk is full, say): `error` says why.
    NotSaved,
    /// Never written. What a client reads for a value added after it was built; without this,
    /// a new reason would make an older client fail to parse the whole Node.
    #[serde(other)]
    Unknown,
}

/// One stretch of thinking in a reply, and where it falls: after the first `text_offset` bytes of
/// `NodeContent.text` and the first `tools_before` tool calls.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Thinking {
    /// As the CLI gives it: for some models a summary, never the full reasoning.
    pub text: String,
    #[serde(default)]
    pub text_offset: u32,
    #[serde(default)]
    pub tools_before: u32,
    /// Unix ms (daemon clock): its first words.
    pub started_at: i64,
    /// Unix ms (daemon clock): the reply went on, or the turn ended. Absent while it thinks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
}

/// The CLI summarised the chat so far, by itself or because the user sent `/compact`, and where in
/// the reply that falls: as in [`Thinking`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Compaction {
    #[serde(default)]
    pub text_offset: u32,
    #[serde(default)]
    pub tools_before: u32,
    /// Unix ms (daemon clock).
    #[serde(default)]
    pub started_at: i64,
    /// Unix ms (daemon clock). Absent while it runs; on a reply that is over: it was cut off, and
    /// nothing was summarised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// It did not work: the model still has the whole chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// What filled the context window before, in tokens, if the CLI says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_tokens: Option<u64>,
    /// What the chat takes of it from here on (the summary and what was kept beside it, without the
    /// system prompt and the tools), if the CLI says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_tokens: Option<u64>,
}

/// Whether Claude uses the settings a folder brings along.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FolderChoice {
    Yes,
    No,
}

/// The user's answer for one workspace's folder (`folder.list`, `folder_answered`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderAnswered {
    pub project_id: ProjectId,
    #[serde(default, skip_serializing_if = "Driver::is_claude")]
    pub driver: Driver,
    /// The answer, whichever CLI it is for.
    pub claude: FolderChoice,
}

/// What a workspace's folder brings along for Claude (`folder.get`), as it is now: its
/// `.claude/settings.json`, `.claude/settings.local.json`, `.mcp.json` and scheduled tasks, those of the
/// folders above that the CLI uses here too, and the files these name (a hook's script). For Antigravity:
/// `AGENTS.md`, `GEMINI.md`, all in `.agents/`, `.agent/`, `_agents/` and `_agent/`, `.gemini/settings.json`
/// and `.mcp.json`, of the folder and those above up to the root of the repository.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FolderSettings {
    pub project_id: ProjectId,
    #[serde(default, skip_serializing_if = "Driver::is_claude")]
    pub driver: Driver,
    /// The answer that counts for the files as they are now. `None`: there is something to ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<FolderChoice>,
    /// What is different since the last yes, or since the record that a yes was just given to, a line each
    /// (`".mcp.json is new"`): why it is asked again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// Stands for all of this as it is now; what it holds is the daemon's affair. `folder.answer` gives it
    /// back: a yes counts for no other.
    #[serde(default)]
    pub seen: String,
    /// Those of the settings files that exist, and the skills, commands, agents and workflows with rights of
    /// their own; relative to the folder, whole paths of those elsewhere.
    /// Empty: nothing to ask.
    pub files: Vec<String>,
    /// The files that those name, in the same way: a change of one asks again too. What they hold is
    /// not in `found`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<String>,
    /// All they hold, whole. The text is the repo's, unchecked: a client shows it as plain text.
    pub found: Vec<FolderItem>,
    /// A line for each file or entry that could not be read or is too much to show, and for the folder
    /// if not all of it was looked at.
    pub problems: Vec<String>,
}

/// One thing in a folder's own settings.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FolderItem {
    pub kind: FolderItemKind,
    /// The file it is in, as in [`FolderSettings::files`].
    pub file: String,
    /// Hook: its event and matcher. Server, variable, other setting: its name. Allow rule, whole
    /// file: empty.
    pub name: String,
    /// Hook: its command with its arguments, then its other settings, a line each (one that is no
    /// command: as JSON). Server: its command or address, then its other settings. Allow rule: the
    /// rule. Other setting: its value as JSON. Variable: its value. The values of a server's variables are
    /// there too, those of headers are not. Never for a log, an error text or a store.
    pub text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FolderItemKind {
    Hook,
    Server,
    Allow,
    Env,
    /// A skill, command, agent or workflow file that runs or allows something by itself, or one of a plugin
    /// that lies among the skills. Name: which (`Command t`). Text: the front matter if it gives a
    /// right, then the commands that run when the file is opened, as they stand; a plugin's file whole.
    Skill,
    /// A file as it stands: one the daemon cannot read as JSON (the CLI may read it all the same), or
    /// one of Antigravity's that is no JSON.
    Whole,
    /// Any other setting, also one this build does not know.
    #[serde(other)]
    Other,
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

/// One slash command or skill reported by Claude's CLI (`system:init` / `system:commands_changed`)
/// for a chat (`chat.commands`, `chat_commands_updated`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SlashCommand {
    /// Command name without the leading `/` (e.g. `"compact"`, `"simplify"`).
    pub name: String,
    /// Short one-line description from `commands_changed` (`menuDescription`, or first line of
    /// `description`), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Argument hint from `commands_changed` (`argumentHint`), when non-empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argument_hint: Option<String>,
    /// True when the CLI listed this name in `init.skills`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_skill: bool,
    /// True when the CLI listed this name in `init.terminal_slash_commands` (terminal-only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal_only: bool,
}

/// How an agent stands.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Running,
    Done,
    Failed,
    /// Ended from outside: by the user, with a stopped turn, or with the daemon.
    Stopped,
    /// A value this build does not know (a newer daemon).
    #[serde(other)]
    Unknown,
}

/// A child chat: an agent that a tool call of a reply started (ADR 0026).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Agent {
    pub id: AgentId,
    pub project_id: ProjectId,
    /// First message of the chat it was started in.
    pub chat_id: NodeId,
    /// The reply that started it, by its tool call `tool_call_id` (kind `agent`). Of an agent that
    /// another agent started: the reply in that one's own chat; `chat_id` is the outer chat.
    pub parent_node_id: NodeId,
    /// The agent whose reply that is, when another agent started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_agent_id: Option<AgentId>,
    pub tool_call_id: String,
    /// First message of the agent's own chat (its nodes carry `content.agent_id`), when the daemon
    /// keeps its conversation; absent, this record is all there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_node_id: Option<NodeId>,
    /// Its task in a few words; empty until known.
    pub description: String,
    /// The CLI's kind of agent (`"general-purpose"`, `"Explore"`), when it says one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    /// The model that answers; the one asked for until its first line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The account it runs on, when the daemon runs it (`spawn_agent`, ADR 0031); absent, it runs
    /// inside the CLI of the reply that started it, on that one's account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<AccountId>,
    /// The effort it was started with, if one was asked for. No CLI reports that of its own agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub status: AgentStatus,
    /// Why it cannot go on by itself, while it runs; absent when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<String>,
    /// Its CLI is not started yet: it waits for the user's answer about the folder's own settings
    /// (`folder.get`, `folder.answer`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks_folder: bool,
    #[serde(default)]
    pub tool_call_count: u32,
    /// Up to the last 3 tool calls, newest first, each a short line (`"Read a.txt"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_tools: Vec<String>,
    /// Its own plan, never mixed into the chat's (`plan.get`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PlanTask>,
    /// One short line. Of one that failed: why, when that is known. Else the first line of the last
    /// it said. Absent while it runs, and when it said nothing or its daemon ended before it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    pub started_at: i64,
    /// `None` while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
}

/// How a background shell stands.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShellStatus {
    Running,
    /// It ended by itself, exit 0.
    Done,
    /// It ended by itself with another exit code, or one nobody told us.
    Failed,
    /// Ended from outside: by the user, or with the process it ran in.
    Stopped,
    /// It is over, and its CLI did not say how. Also a value this build does not know (a newer
    /// daemon).
    #[serde(other)]
    Unknown,
}

/// A command a reply left running in the background (ADR 0026). It outlives its turn. Its output
/// is not in the record.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub id: ShellId,
    pub project_id: ProjectId,
    /// First message of the chat it is in.
    pub chat_id: NodeId,
    /// The reply that started it, by its tool call `tool_call_id` (kind `command`): it belongs to
    /// that reply's window.
    pub parent_node_id: NodeId,
    pub tool_call_id: String,
    pub command: String,
    /// The CLI's few words for it; may be empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub status: ShellStatus,
    /// Absent while it runs, when it was stopped, and when the CLI did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub started_at: i64,
    /// `None` while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// It ended while the turn that started it still ran.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waited: bool,
    /// The CLI has its result, or gets it as soon as the running turn ends. A shell that ended by
    /// itself and is not told waits for the user's word: no CLI reacts to one unasked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub told: bool,
}

/// Answer to `shell.output`: a piece of what a [`Shell`] wrote, whole characters only.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ShellOutput {
    /// Where `text` starts, in bytes. Later than asked: what is between was left out. Earlier: there
    /// is less output now than before, begin again with this.
    pub from: u64,
    /// Ask from here the next time.
    pub end: u64,
    pub text: String,
}

/// Tree preorder of `nodes`: `(index into nodes, depth)`. Siblings and roots sort by id
/// (creation order). A node whose parent is missing is treated as a root.
/// Daemon uses it to order `node.list`; clients use it to keep order after events.
pub fn preorder(nodes: &[Node]) -> Vec<(usize, usize)> {
    let ids: Vec<_> = nodes.iter().map(|n| (n.id, n.parent_id)).collect();
    preorder_of(&ids)
}

/// [`preorder`] of nodes given as `(id, parent)`.
pub fn preorder_of(nodes: &[(NodeId, Option<NodeId>)]) -> Vec<(usize, usize)> {
    use std::collections::{HashMap, HashSet};
    let ids: HashSet<NodeId> = nodes.iter().map(|n| n.0).collect();
    let mut children: HashMap<Option<NodeId>, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let parent = n.1.filter(|p| ids.contains(p));
        children.entry(parent).or_default().push(i);
    }
    for list in children.values_mut() {
        list.sort_by_key(|&i| nodes[i].0);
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
        if let Some(kids) = children.get(&Some(nodes[i].0)) {
            stack.extend(kids.iter().rev().map(|&k| (k, depth + 1)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: NodeId, parent: Option<NodeId>) -> Node {
        Node {
            id,
            project_id: 1,
            parent_id: parent,
            role: Role::User,
            status: NodeStatus::Done,
            content: NodeContent::default(),
            account_id: 1,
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
    fn a_root_made_as_a_branch_is_no_chat_until_a_clear_detaches_it() {
        let branch = |id, parent, of| {
            let mut n = node(id, parent);
            n.content.branch_head = true;
            n.content.branch_of = of;
            n
        };
        let mut retry = node(4, None);
        retry.content.resend_of = Some(3);
        let mut detached = branch(6, None, Some(3));
        detached.content.detached_from = Some(1);
        // (node, is_branch, is_chat, toward_chat)
        for (n, is_branch, is_chat, up) in [
            (node(1, None), false, true, None),
            (node(2, Some(1)), false, false, Some(1)),
            (branch(3, None, Some(1)), true, false, Some(1)),
            (retry, false, true, Some(3)),
            (branch(5, Some(2), None), true, false, Some(2)),
            (detached, false, true, None),
        ] {
            let got = (n.is_branch(), n.is_chat(), n.toward_chat());
            assert_eq!(got, (is_branch, is_chat, up), "node {}", n.id);
        }
    }

    #[test]
    fn a_detached_chat_stands_in_the_section_it_was_cut_from() {
        let cut = |id, from| {
            let mut n = node(id, None);
            n.content.branch_head = true;
            n.content.detached_from = Some(from);
            n
        };
        let nodes = [
            node(1, None),
            node(2, Some(1)),
            // Cut from chat 1; from the branch that starts at 2; from 3, itself cut loose.
            cut(3, 1),
            cut(4, 2),
            cut(5, 3),
            // Each cut from the other; cut from a deleted one.
            cut(6, 7),
            cut(7, 6),
            cut(8, 99),
        ];
        let section = |root| section_chat(|id| nodes.iter().find(|n| n.id == id), root);
        for (root, want, what) in [
            (1, 1, "never cut"),
            (3, 1, "one step"),
            (4, 1, "from a branch"),
            (5, 1, "two steps"),
            (6, 7, "a loop ends"),
            (8, 8, "from a missing node"),
        ] {
            assert_eq!(section(root), want, "{what}");
        }
    }
}
