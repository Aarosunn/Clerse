use crate::accounts::{Driver, first_account};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod canvas;
mod canvas_chats;
mod chat_inbox;
mod copies;
mod permissions;
mod remote;
mod repos;
mod schedules;
mod terminals;
mod tools;
mod usage;
pub use canvas::*;
pub use canvas_chats::*;
pub use chat_inbox::*;
pub use copies::*;
use permissions::some_mode;
pub use permissions::*;
pub use remote::*;
pub use repos::*;
pub use schedules::*;
pub use terminals::*;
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

pub type SavedPromptId = i64;

pub type WipeId = i64;

/// Raised with every change that a client or daemon of the other side would get wrong, not for an
/// addition. 1 was v0.1.0, which had no `daemon.version`.
pub const PROTOCOL: u32 = 6;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DaemonVersion {
    pub version: String,
    /// Its [`PROTOCOL`]: another number than the client's own = do not go on with this daemon.
    pub protocol: u32,
    /// When it started. Another one than before = another daemon.
    #[serde(default)]
    pub started_at: i64,
    #[serde(flatten)]
    pub work: Work,
    /// Where the daemon keeps a development build's database that it could not use (ADR 0027). Only in
    /// the first answer to a client that `tells_user`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub put_aside: Option<String>,
    /// Its program file is another one by now: Clerse was installed again (ADR 0027).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default)]
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub can: Vec<Can>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lean: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub session_id: String,
    pub account_id: AccountId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub last_used: i64,
    pub messages: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionOpened {
    pub chat_id: NodeId,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SessionLine {
    pub line: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionElsewhere {
    pub open: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Wiped {
    pub wipe_id: WipeId,
    pub heir_id: NodeId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub erased: Option<ErasedNow>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ErasedNow {
    pub log_emptied: bool,
    pub old_words_gone: bool,
    pub sessions_trashed: u32,
    pub sessions_left: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stays: Vec<SessionStays>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionStays {
    pub why: WhyStays,
    pub tried_again: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum WhyStays {
    Needed,
    TrashOnOtherDisk,
    InUse,
    OtherCli,
    #[serde(other)]
    Other,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WaitingWipe {
    pub wipe_id: WipeId,
    pub node_id: NodeId,
    pub heir_id: NodeId,
    pub project_id: ProjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub wiped_at: i64,
    pub erase_at: i64,
}

/// What a stop would cut off, in every workspace. While there is any, `daemon.stop` is `busy`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Work {
    pub turns: u32,
    pub asides: u32,
    pub descriptions: u32,
    pub shells: u32,
    /// Of a turn, and those that work on in the background after theirs.
    pub agents: u32,
}

impl Work {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RemoteControl {
    #[default]
    Off,
    Connecting,
    Connected {
        url: String,
    },
    Lost {
        reason: String,
        #[serde(default)]
        for_good: bool,
    },
    Failed {
        reason: String,
    },
    #[serde(other)]
    Unknown,
}

impl RemoteControl {
    pub fn is_on(&self) -> bool {
        match self {
            Self::Connecting | Self::Connected { .. } => true,
            Self::Lost { for_good, .. } => !for_good,
            Self::Off | Self::Failed { .. } | Self::Unknown => false,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatRemoteControl {
    pub node_id: NodeId,
    pub remote_control: RemoteControl,
}

/// The owner's text is never replaced by the agent's.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    Owner,
    Agent,
    #[serde(other)]
    Unknown,
}

/// Recent or Archive. Archive is soft: nothing is deleted.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    #[default]
    Active,
    Archived,
    #[serde(other)]
    Unknown,
}

impl ItemState {
    pub fn is_active(&self) -> bool {
        matches!(self, ItemState::Active | ItemState::Unknown)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RulesGo {
    Clerse,
    Linked,
    #[default]
    Repo,
    #[serde(other)]
    Unknown,
}

impl RulesGo {
    fn is_repo(&self) -> bool {
        *self == RulesGo::Repo
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Project {
    pub id: ProjectId,
    /// Absolute: where the CLI runs.
    pub path: String,
    pub name: String,
    pub created_at: i64,
    /// Omitted on the wire while it is the Inbox.
    #[serde(default = "inbox", skip_serializing_if = "is_inbox")]
    pub collection_id: CollectionId,
    #[serde(default, skip_serializing_if = "ItemState::is_active")]
    pub state: ItemState,
    /// When adding its folder again or a message sent in it last brought it back from Archive; an undo of
    /// an archive does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    #[serde(default, skip_serializing_if = "RulesGo::is_repo")]
    pub rules_go: RulesGo,
}

impl Default for Project {
    fn default() -> Project {
        Project {
            id: 0,
            path: String::new(),
            name: String::new(),
            created_at: 0,
            collection_id: INBOX,
            state: ItemState::Active,
            restored_at: None,
            home: None,
            rules_go: RulesGo::Repo,
        }
    }
}

/// Always the first collection, never deleted or moved. The migration seeds it with this id.
pub const INBOX: CollectionId = 1;

/// How long a request waits for its answer while `permission_timeout_secs` is not set.
pub const PERMISSION_TIMEOUT_DEFAULT_SECS: u32 = 60;
/// The longest `permission_timeout_secs`; the shortest is 1.
pub const PERMISSION_TIMEOUT_MAX_SECS: u32 = 86_400;

fn inbox() -> CollectionId {
    INBOX
}

fn is_inbox(id: &CollectionId) -> bool {
    *id == INBOX
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    /// 0 is the Inbox, then 1, 2, ... with no gaps.
    pub position: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    /// Empty user node from `branch.create`, waiting for a prompt.
    Draft,
    Streaming,
    Done,
    Error,
    #[serde(other)]
    Unknown,
}

/// A turn is a user node plus its assistant child.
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
    /// The CLI's, for this turn, in that account; children resume from it.
    pub claude_session_id: Option<String>,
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

    pub fn toward_chat(&self) -> Option<NodeId> {
        (self.parent_id)
            .or(self.content.resend_of)
            .or(self.content.branch_of.filter(|_| self.is_branch()))
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ChatNodes {
    pub chat_id: NodeId,
    pub nodes: Vec<Node>,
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

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Replayed {
    /// So many of the older messages did not fit: the session was not told them.
    #[serde(default)]
    pub left_out: u32,
    /// Linked Views that should have gone along again and did not: they go with the next message. What
    /// an earlier one brought of them is still told with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views_left_out: Vec<LeftOutView>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct LeftOutView {
    pub view_id: ViewId,
    pub name: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct NodeContent {
    /// The prompt, or all text of the reply. Where a tool call fell in it: [`ToolCall::text_offset`].
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thinking: Vec<Thinking>,
    /// Assistant node, in order: from each on the model knows only a summary of what was before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compactions: Vec<Compaction>,
    /// Assistant node: what filled the context window after its last call to the model so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    /// Assistant node that runs: the call whose input the model still writes. It is in no row of
    /// the store, and not in `tools` until the input is whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coming: Option<Box<ToolCall>>,
    /// Of THIS turn, not of the session (ADR 0009). `None`: not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Assistant node: the CLI's total for the session at the end of this turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TurnUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Assistant node: when it left `streaming`, whatever the reason. `None` after a daemon restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// Assistant node. Clients branch on this, never on the text of `error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<EndReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_status: Option<u16>,
    /// User node: a retry or an edit of a message, and here is the first attempt at it, never another
    /// retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resend_of: Option<NodeId>,
    /// User node: [`Request::id`](crate::Request) of the call that sent it. A client that picks ids no
    /// other one has finds its own message by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<u64>,
    /// User node: another attempt at the message stands in its place (ADR 0024). Exactly one attempt at a
    /// message is not replaced.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
    /// User node: nobody wrote this message, it tells the CLI how that background shell ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_id: Option<ShellId>,
    /// User node that nobody wrote: the CLI started a turn by itself, and `text` says what woke it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub woken: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_by: Option<WrittenBy>,
    /// On every node of an agent's own chat, its branches too. `node.list` leaves such a chat out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
    /// It was made as the head of a branch. Ask [`Node::is_branch`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub branch_head: bool,
    /// Branch head: the message (its first attempt) it was made at. Absent on a branch made at the end of
    /// a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_of: Option<NodeId>,
    /// User node: the effort asked for. `model` is the one asked for there, on an assistant node the one
    /// that answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some_mode"
    )]
    pub permission_mode: Option<PermissionMode>,
    /// Assistant node: the parent's session was gone, so the turn ran again in a new one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume_fallback: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_note: Option<SessionNote>,
    /// Assistant node: its session had nothing of the chat, so what was said before went along as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replayed: Option<Replayed>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_session_file: bool,
    /// User node. Refs, never the bytes (`attachment.get`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    /// Of a chat root or branch head. `None`: the client derives one from the first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_by: Option<Author>,
    /// The user named it in its own tab, which shows the title from then on.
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
    /// Of a chat's root, as `collection` and `state`. Closed: not drawn on the canvas, still in the lists.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off_canvas: bool,
    /// The `/clear` epoch of its window this node was created in (ADR 0015).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub session_epoch: u32,
    /// Of the head of a window that was cleared: its current epoch. Greater than the last message's: a
    /// "cleared" divider sits at the bottom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_session_epoch: Option<u32>,
    /// Assistant node, display only (ADR 0019).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Assistant node, display only: `text` is what the CLI has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_text: Option<String>,
    /// Branch head: shown in its parent message's version switcher, not as its own tile (ADR 0020).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub docked: bool,
    /// Root: `chat.clear` cut this chat loose, and here is the head of the window that was cleared. Its
    /// window stays where it was ([`section_chat`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached_from: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_files: Option<ChangedFiles>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repos: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionNote {
    Rewound,
    StillWorks,
    Unread,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangedFiles {
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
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
    #[serde(other)]
    Unknown,
}

pub const NOTE_OF_CLERSE: &str = "A note from Clerse";
pub const SPAWN_ROW: &str = "Start an agent";

/// What a client sends with `turn.send`. `data` is standard padded base64 for `image`, UTF-8 text
/// for every other kind. The client reads the bytes itself; the daemon never opens a user path.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentInput {
    #[serde(deserialize_with = "known_kind")]
    pub kind: AttachmentKind,
    pub name: String,
    /// Required for `image`: `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<UploadId>,
}

pub const MAX_ATTACHMENTS: usize = 20;
pub const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_TEXT_BYTES: u64 = 256 * 1024;
pub const MAX_FIGURE_VERSIONS: usize = 50;
pub const MAX_TEXT_TOTAL: u64 = 1024 * 1024;
pub const MAX_ATTACHMENT_TOTAL: u64 = 20 * 1024 * 1024;
pub const MAX_ATTACHMENT_NAME_CHARS: usize = 200;
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

fn known_kind<'de, D: serde::Deserializer<'de>>(d: D) -> Result<AttachmentKind, D::Error> {
    match AttachmentKind::deserialize(d)? {
        AttachmentKind::Unknown => Err(serde::de::Error::custom(
            "an attachment's kind is image, file, diff or note",
        )),
        kind => Ok(kind),
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentRef {
    pub id: AttachmentId,
    pub kind: AttachmentKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// Of the decoded image, or of the UTF-8 text.
    pub size: u64,
    /// The View it is a copy of: one linked to the chat, which the daemon added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_id: Option<ViewId>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Attachment {
    #[serde(flatten)]
    pub attachment: AttachmentRef,
    pub data: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SavedPrompt {
    pub id: SavedPromptId,
    pub node_id: NodeId,
    pub position: u32,
    /// Counts the edits of `text` and `attachments`: `inbox.update` names it.
    pub version: u32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A side question ("btw") and its answer (ADR 0007): no DAG node, never in `node.list`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Aside {
    pub id: AsideId,
    pub project_id: ProjectId,
    #[serde(default)]
    pub node_id: Option<NodeId>,
    pub question: String,
    /// The account it was asked on: the one of the chat's last turn.
    #[serde(default = "first_account")]
    pub account_id: AccountId,
    pub status: NodeStatus,
    pub content: NodeContent,
    pub created_at: i64,
    /// `aside.branch` made this btw a branch: the user node of that branch's first turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_node_id: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_id: Option<ViewId>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct TurnOptions {
    /// Who runs the turn. Absent = the account the chat last used, else [`FIRST_ACCOUNT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<AccountId>,
    /// Alias or full name. Overrides the `global/model` setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// One of the model's [`Model::efforts`]; absent = the CLI and the user's own settings decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    Completed,
    Cancelled,
    /// API status 529.
    Overloaded,
    /// API status 429.
    RateLimited,
    /// API status 401, or the CLI has no login.
    Auth,
    /// Any other API status.
    ApiError,
    /// No API status (for example max turns).
    CliError,
    SpawnFailed,
    /// The process exited without a result.
    Crashed,
    /// Found `streaming` when the daemon started.
    DaemonRestarted,
    /// The turn task panicked.
    Internal,
    NotSaved,
    /// Never written: without it a new reason makes an older client lose the whole node.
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
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
}

/// The CLI summarised the chat so far. Its place: as in [`Thinking`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Compaction {
    #[serde(default)]
    pub text_offset: u32,
    #[serde(default)]
    pub tools_before: u32,
    #[serde(default)]
    pub started_at: i64,
    /// Absent while it runs; on a reply that is over: it was cut off, and nothing was summarised.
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

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FolderChoice {
    Yes,
    No,
}

fn no_workspace_has_it(id: &ProjectId) -> bool {
    *id == 0
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FolderAnswered {
    #[serde(default, skip_serializing_if = "no_workspace_has_it")]
    pub project_id: ProjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Driver::is_claude")]
    pub driver: Driver,
    #[serde(alias = "claude")]
    pub answer: FolderChoice,
}

/// What a folder brings along for a CLI, as it is now. Which files: ADR 0032, 0035.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FolderSettings {
    pub project_id: ProjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Driver::is_claude")]
    pub driver: Driver,
    /// The answer that counts for the files as they are now. `None`: there is something to ask.
    #[serde(default, alias = "claude", skip_serializing_if = "Option::is_none")]
    pub answer: Option<FolderChoice>,
    /// Why it is asked again, a line each (`".mcp.json is new"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// Stands for all of this as it is now: `folder.answer` gives it back, and a yes counts for no other.
    #[serde(default)]
    pub seen: String,
    /// Relative to the folder, whole paths of those elsewhere. Empty: nothing to ask.
    pub files: Vec<String>,
    /// The files that those name: a change of one asks again too. What they hold is not in `found`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<String>,
    /// All they hold, whole. The text is the repo's, unchecked: a client shows it as plain text.
    pub found: Vec<FolderItem>,
    /// A line for each file or entry that could not be read or is too much to show, and for the folder
    /// if not all of it was looked at.
    pub problems: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FolderItem {
    pub kind: FolderItemKind,
    pub file: String,
    /// Hook: its event and matcher. Server, variable, other setting: its name. Allow rule, whole
    /// file: empty.
    pub name: String,
    /// What it holds: a command or address first, then the other settings, a line each. The values of
    /// variables are there, those of headers are not. Never for a log, an error text or a store.
    pub text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FolderItemKind {
    Hook,
    Server,
    Allow,
    Env,
    /// Of a skill, command, agent, workflow or plugin file: what runs or allows something by itself.
    Skill,
    /// A file as it stands, which the daemon cannot read as JSON.
    Whole,
    #[serde(other)]
    Other,
}

/// Built by the daemon from the CLI's tool calls (ADR 0010), never read from its files.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PlanTask {
    /// The CLI's own ("1", "2", ...). Unique per chat.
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
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SlashCommand {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argument_hint: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_skill: bool,
    /// The CLI listed it in `init.terminal_slash_commands`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal_only: bool,
}

/// `init.terminal_slash_commands` leaves out `config` and `mcp` (`dev/fixtures/claude/mode_auto.ndjson`).
pub const CLAUDE_TERMINAL_ONLY: [&str; 14] = [
    "login",
    "logout",
    "memory",
    "config",
    "doctor",
    "mcp",
    "permissions",
    "plan",
    "resume",
    "hooks",
    "ide",
    "terminal-setup",
    "vim",
    "exit",
];

impl SlashCommand {
    pub fn terminal_only(name: &str) -> Self {
        SlashCommand {
            name: name.into(),
            description: None,
            argument_hint: None,
            is_skill: false,
            terminal_only: true,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Running,
    Done,
    Failed,
    /// Ended from outside: by the user, with a stopped turn, or with the daemon.
    Stopped,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FolderAsked {
    pub driver: Driver,
    pub path: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_agent_id: Option<AgentId>,
    pub tool_call_id: String,
    /// First message of the agent's own chat (its nodes carry `content.agent_id`), when the daemon
    /// keeps its conversation; absent, this record is all there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_node_id: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_node_id: Option<NodeId>,
    pub description: String,
    /// The CLI's kind of agent (`"general-purpose"`, `"Explore"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    /// The model that answers; the one asked for until its first line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The account it runs on, when the daemon runs it (`spawn_agent`, ADR 0031); absent, it runs
    /// inside the CLI of the reply that started it, on that one's account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<AccountId>,
    /// The one asked for. No CLI reports that of its own agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub status: AgentStatus,
    /// Why it cannot go on by itself, while it runs; absent when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<String>,
    /// It waits for the user's answer about the folder's settings; its CLI is not started yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks_folder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks_about: Option<FolderAsked>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_since: Option<i64>,
}

impl Agent {
    pub fn started(
        project_id: ProjectId,
        parent_node_id: NodeId,
        tool_call_id: impl Into<String>,
        started_at: i64,
    ) -> Self {
        Self {
            id: 0,
            project_id,
            chat_id: 0,
            parent_node_id,
            parent_agent_id: None,
            tool_call_id: tool_call_id.into(),
            child_node_id: None,
            reply_node_id: None,
            description: String::new(),
            agent_type: None,
            model: None,
            account_id: None,
            effort: None,
            status: AgentStatus::Running,
            stuck: None,
            asks_folder: false,
            asks_about: None,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at,
            ended_at: None,
            quiet_since: None,
        }
    }
}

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
    /// Over, and its CLI did not say how. Also a value this build does not know.
    #[serde(other)]
    Unknown,
}

/// A command a reply left running in the background (ADR 0026). Its output is not in the record.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub id: ShellId,
    pub project_id: ProjectId,
    pub chat_id: NodeId,
    /// The reply that started it, by its tool call `tool_call_id` (kind `command`): it belongs to
    /// that reply's window.
    pub parent_node_id: NodeId,
    pub tool_call_id: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub status: ShellStatus,
    /// Absent while it runs, when it was stopped, and when the CLI did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// It ended while the turn that started it still ran.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waited: bool,
    /// The CLI has its result, or gets it when the running turn ends. Else one that ended by itself waits
    /// for Clerse's note about it, or for the user's click.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub told: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_since: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ShellOutput {
    /// Where `text` starts, in bytes. Later than asked: what is between was left out. Earlier: there
    /// is less output now than before, begin again with this.
    pub from: u64,
    pub end: u64,
    pub text: String,
}

/// `(index into nodes, depth)`. Siblings and roots by id; a node whose parent is missing is a root.
pub fn preorder(nodes: &[Node]) -> Vec<(usize, usize)> {
    let ids: Vec<_> = nodes.iter().map(|n| (n.id, n.parent_id)).collect();
    preorder_of(&ids)
}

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
            created_at: 0,
        }
    }

    #[test]
    fn preorder_walks_branches_depth_first() {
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
            cut(3, 1),
            cut(4, 2),
            cut(5, 3),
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
