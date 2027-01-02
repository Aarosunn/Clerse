//! Server-pushed events. When each is sent, and to whom: PROTOCOL.md.

use crate::accounts::{Account, AccountUsage, Driver, first_account};
use crate::records::{
    AccountId, Agent, AgentId, AllowRule, Aside, AsideId, CanvasChats, ChatInbox,
    ChatRemoteControl, ChatRepos, Collection, Compaction, EndReason, FilePatch, FolderAnswered,
    Node, NodeId, PermissionMode, PermissionOutcome, PermissionRequest, PlanTask, Project,
    ProjectCopies, ProjectId, SavedPrompt, Schedule, Shell, SlashCommand, Terminal, TerminalId,
    ToolCall, ToolKind, ToolStop, View, ViewId, WipeId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct EventMsg {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_agent: Option<AgentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u64>,
    #[serde(flatten)]
    pub event: Event,
}

impl From<Event> for EventMsg {
    fn from(event: Event) -> Self {
        Self {
            from_agent: None,
            n: None,
            event,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    NodeCreated {
        node: Node,
    },
    NodeUpdated {
        node: Node,
    },
    /// It and everything under it: clients drop them.
    NodeDeleted {
        node_id: NodeId,
    },
    /// Append to `content.text`.
    AssistantDelta {
        node_id: NodeId,
        text: String,
        /// Length of `content.text` before this piece, in bytes. A node read while the reply runs may
        /// have the piece already, whole or in part: the client leaves out what it has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    /// Append to `content.thinking[index].text`; an `index` one past the end starts a new stretch.
    ThinkingDelta {
        node_id: NodeId,
        index: u32,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<i64>,
    },
    /// `content.compactions[index]` as it is now; an `index` one past the end is a new one.
    Compaction {
        node_id: NodeId,
        index: u32,
        compaction: Compaction,
    },
    /// `content.context_tokens`, after each call to the model.
    ContextFill {
        node_id: NodeId,
        tokens: u64,
    },
    /// `content.coming` as it is now. A `tool_use` of that node and the reply's end clear it too.
    ToolComing {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<Box<ToolCall>>,
    },
    ToolUse {
        node_id: NodeId,
        id: String,
        name: String,
        #[serde(default)]
        kind: ToolKind,
        input: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_offset: Option<u32>,
    },
    ToolResult {
        node_id: NodeId,
        tool_use_id: String,
        content: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        has_more: bool,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stopped: Option<ToolStop>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        finished_at: Option<i64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<FilePatch>,
    },
    /// Append. Not stored: the call's `result` has the output once it ended.
    ToolOutput {
        node_id: NodeId,
        id: String,
        text: String,
    },
    ControlRequest(PermissionRequest),
    /// The deadline of a pending request changed (`global/questions_wait`): its new `deadline_ms`
    /// and `counts_from`, both absent when it waits for the user from now on.
    PermissionDeadline {
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deadline_ms: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        counts_from: Option<i64>,
    },
    PermissionResolved {
        request_id: String,
        allowed: bool,
        /// Display text only; clients branch on `outcome`.
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
        /// Whose call `tool_use_id` is, as in the [`PermissionRequest`]: call ids are not unique.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<AgentId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<PermissionOutcome>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resolved_at: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    Result {
        node_id: NodeId,
        text: String,
        /// This turn's, not the session's.
        cost_usd: Option<f64>,
        #[serde(default)]
        usage: Value,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<EndReason>,
    },
    /// Append to `content.text`.
    AsideDelta {
        aside_id: AsideId,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    AsideUpdated {
        aside: Aside,
    },
    ProjectUpdated {
        project: Project,
    },
    /// The whole list, in order.
    CollectionsUpdated {
        collections: Vec<Collection>,
    },
    /// `running_since`: the `created_at` of the oldest `streaming` reply, `None` once none streams.
    ProjectActivity {
        project_id: ProjectId,
        running_since: Option<i64>,
    },
    /// The whole list, newest first.
    AllowRulesUpdated {
        rules: Vec<AllowRule>,
    },
    FolderAnswered(FolderAnswered),
    /// Every account, by id.
    AccountsUpdated {
        accounts: Vec<Account>,
    },
    UsageUpdated {
        usage: AccountUsage,
    },
    AsideDeleted {
        aside_id: AsideId,
    },
    /// Stored now: `context.usage` has the breakdown.
    ContextUsage {
        node_id: NodeId,
        total_tokens: u64,
        max_tokens: u64,
    },
    /// The whole plan, as `plan.get` returns it for that node.
    PlanUpdated {
        node_id: NodeId,
        tasks: Vec<PlanTask>,
    },
    ViewUpdated {
        view: View,
    },
    ViewDeleted {
        view_id: ViewId,
    },
    CanvasChatsUpdated {
        canvas: CanvasChats,
    },
    ChatReposUpdated {
        chat: ChatRepos,
    },
    ChatInboxUpdated {
        inbox: ChatInbox,
    },
    SchedulesUpdated {
        schedules: Vec<Schedule>,
    },
    CopiesUpdated(ProjectCopies),
    SavedPromptsUpdated {
        project_id: ProjectId,
        node_id: NodeId,
        prompts: Vec<SavedPrompt>,
    },
    /// The whole list of that account for the chat rooted at `node_id`; those of other accounts stay.
    ChatCommandsUpdated {
        node_id: NodeId,
        #[serde(default = "first_account")]
        account_id: AccountId,
        commands: Vec<SlashCommand>,
    },
    /// `node_id`: the window's head.
    ChatModeUpdated {
        node_id: NodeId,
        #[serde(deserialize_with = "crate::records::mode_or_auto")]
        mode: PermissionMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bypass_cli: Option<Driver>,
    },
    /// `node_id`: the window's head; `session_epoch`: the new one (ADR 0015).
    ChatCleared {
        node_id: NodeId,
        session_epoch: u32,
    },
    ChatWiped {
        wipe_id: WipeId,
        project_id: ProjectId,
        node_id: NodeId,
        heir_id: NodeId,
        undone: bool,
        chats: Vec<NodeId>,
        canvases: Vec<ProjectId>,
    },
    AgentUpdated {
        agent: Agent,
    },
    ShellUpdated {
        shell: Shell,
    },
    TerminalUpdated {
        terminal: Terminal,
    },
    TerminalClosed {
        project_id: ProjectId,
        terminal_id: TerminalId,
    },
    Error {
        node_id: Option<NodeId>,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<EndReason>,
    },
    ChatRemoteControlUpdated {
        chat: ChatRemoteControl,
    },
}
