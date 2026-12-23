//! Server-pushed events (they never carry an `id`).

use crate::accounts::{Account, AccountUsage, Driver, first_account};
use crate::records::{
    AccountId, Agent, AgentId, AllowRule, Aside, AsideId, Collection, Compaction, EndReason,
    FilePatch, FolderAnswered, Node, NodeId, PermissionMode, PermissionOutcome, PermissionRequest,
    PlanTask, Project, ProjectId, Shell, SlashCommand, ToolKind, ToolStop, View, ViewId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// A piece of the reply's text: append to `content.text`.
    AssistantDelta {
        node_id: NodeId,
        text: String,
        /// Length of `content.text` before this piece, in bytes. A node read while the reply runs may
        /// have the piece already, whole or in part: the client leaves out what it has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    /// A piece of what the model thinks (append to `content.thinking[index].text`; an `index` one
    /// past the end starts a new stretch, after the text and tool calls the reply has so far).
    /// The stretch ends when anything else of the reply arrives; `node_updated` has its times.
    ThinkingDelta {
        node_id: NodeId,
        index: u32,
        text: String,
        /// As in [`Event::AssistantDelta`], of the stretch's text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
        /// The stretch's `started_at`, with its first piece.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<i64>,
    },
    /// `content.compactions[index]` as it is now: it began (an `index` one past the end), or it is
    /// over.
    Compaction {
        node_id: NodeId,
        index: u32,
        compaction: Compaction,
    },
    /// `content.context_tokens` of a running reply, after each call to the model.
    ContextFill {
        node_id: NodeId,
        tokens: u64,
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
        /// The call's [`ToolCall::text_offset`](crate::ToolCall).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_offset: Option<u32>,
    },
    ToolResult {
        node_id: NodeId,
        tool_use_id: String,
        content: String,
        is_error: bool,
        /// The call's [`ToolCall::stopped`](crate::ToolCall).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stopped: Option<ToolStop>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        finished_at: Option<i64>,
        /// The call's [`ToolCall::files`](crate::ToolCall).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<FilePatch>,
    },
    /// A piece of a running call's output (append): only from a CLI with
    /// `capabilities.live_output`. Not stored: the call's `result` has the output once it ended.
    ToolOutput {
        node_id: NodeId,
        /// The [`ToolCall::id`](crate::ToolCall).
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
    /// A pending request was answered (by any client) or timed out.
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
        /// Same as the tool's `permission.message`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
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
    /// A streamed piece of an aside's answer: append to `content.text`.
    AsideDelta {
        aside_id: AsideId,
        text: String,
        /// As in [`Event::AssistantDelta`]: an `aside.list` read meanwhile may have the piece.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    /// An aside was created, finished or failed (`status`).
    AsideUpdated {
        aside: Aside,
    },
    /// A workspace was added (`project.add` of a new folder) or changed (`project.update`, a
    /// restore, or a collection it was in was deleted or restored). Sent to every connection,
    /// subscribed or not, because every window lists all workspaces.
    ProjectUpdated {
        project: Project,
    },
    /// The collection list changed (`collection.add`, `.move`, `.delete`, `.restore`): the whole
    /// list, in order. Sent to every connection, like `project_updated`.
    CollectionsUpdated {
        collections: Vec<Collection>,
    },
    /// A workspace started or stopped running turns, or its oldest running turn changed:
    /// `running_since` is the `created_at` of its oldest `streaming` reply, `None` once none
    /// streams. Sent to every connection, subscribed or not, only when the value changes, so a
    /// Hub's status pills follow every workspace without loading its nodes.
    ProjectActivity {
        project_id: ProjectId,
        running_since: Option<i64>,
    },
    /// The always-allowed tools changed (`permission.respond allow_always` added one,
    /// `allow_rule.delete` / `.restore`): the whole list, newest first. Sent to every connection,
    /// like `collections_updated`.
    AllowRulesUpdated {
        rules: Vec<AllowRule>,
    },
    /// The user said whether a CLI starts with what a folder brings along for it, or changed the answer
    /// (`folder.answer`). Sent to every connection, like `allow_rules_updated`.
    FolderAnswered(FolderAnswered),
    /// An account was added or changed: every account, by id, as `account.list` answers. Sent to
    /// every connection, like `allow_rules_updated`.
    AccountsUpdated {
        accounts: Vec<Account>,
    },
    /// An account's CLI reported its limits: the whole record of that account, as `usage.limits`
    /// holds it. Sent to every connection, like `allow_rules_updated`.
    UsageUpdated {
        usage: AccountUsage,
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
    /// The slash commands reported by the CLI of account `account_id` for the chat rooted at
    /// `node_id` changed. `commands` is the whole list, as `chat.commands` returns it for that
    /// chat and account; what other accounts have there is unchanged.
    ChatCommandsUpdated {
        node_id: NodeId,
        #[serde(default = "first_account")]
        account_id: AccountId,
        commands: Vec<SlashCommand>,
    },
    /// A chat or branch window's permission mode changed (`chat.set_mode`), or a new branch
    /// started in another mode than `auto`. `node_id` is the window's head node (chat root or
    /// branch head).
    ChatModeUpdated {
        node_id: NodeId,
        #[serde(deserialize_with = "crate::records::mode_or_auto")]
        mode: PermissionMode,
        /// As [`ChatMode::bypass_cli`](crate::ChatMode::bypass_cli).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bypass_cli: Option<Driver>,
    },
    /// A chat or branch window was cleared (`chat.clear`, ADR 0015). `node_id` is the window's
    /// head node (chat root or branch head); `session_epoch` is the new epoch.
    ChatCleared {
        node_id: NodeId,
        session_epoch: u32,
    },
    /// An agent started, made progress or ended: the whole record.
    AgentUpdated {
        agent: Agent,
    },
    /// A background shell started, ended, was stopped or told: the whole record.
    ShellUpdated {
        shell: Shell,
    },
    Error {
        node_id: Option<NodeId>,
        message: String,
        /// Same as the node's `content.end`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<EndReason>,
    },
}
