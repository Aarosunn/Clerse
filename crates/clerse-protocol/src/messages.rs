use crate::accounts::Driver;
use crate::events::Event;
use crate::records::{
    AccountId, AgentId, AllowRuleId, AsideId, AttachmentId, AttachmentInput, Author, CanvasLayout,
    CollectionId, Decision, FolderChoice, ItemState, Node, NodeId, PermissionMode, ProjectId,
    ShellId, TurnOptions, ViewId, ViewItem, ViewPlace, ViewState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub call: Call,
}

/// Every method: what `result` holds. Params, errors and events: PROTOCOL.md.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "method", content = "params")]
pub enum Call {
    /// → `Project[]`, archived ones included.
    #[serde(rename = "project.list")]
    ProjectList {},
    /// → `Project`, with what is given set.
    #[serde(rename = "project.update")]
    ProjectUpdate {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection_id: Option<CollectionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<ItemState>,
    },
    /// → `Project[]`, one per update in the order given. When one is refused nothing changes.
    #[serde(rename = "project.update_many")]
    ProjectUpdateMany { updates: Vec<ProjectPatch> },
    /// → `Collection[]`, the Inbox first.
    #[serde(rename = "collection.list")]
    CollectionList {},
    /// → the new `Collection`, last in the list.
    #[serde(rename = "collection.add")]
    CollectionAdd { name: String },
    /// → the `Collection` at its new `position`; the ones in between shift over by one.
    #[serde(rename = "collection.move")]
    CollectionMove {
        collection_id: CollectionId,
        to: u32,
    },
    /// → `ProjectId[]`: the workspaces it held, now in the Inbox. Soft: `collection.restore` undoes it.
    #[serde(rename = "collection.delete")]
    CollectionDelete { collection_id: CollectionId },
    /// → the `Collection`. `project_ids`: the delete's answer; those still in the Inbox move back.
    #[serde(rename = "collection.restore")]
    CollectionRestore {
        collection_id: CollectionId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        project_ids: Vec<ProjectId>,
    },
    /// → the chat root or branch head `Node`. `""` clears a text. An `agent` write never replaces an
    /// `owner` one: it succeeds and changes nothing.
    #[serde(rename = "chat.update")]
    ChatUpdate {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The tab shows the title (`content.tab_named`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab_named: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        by: Author,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<ItemState>,
    },
    /// → the chat's root `Node`. Closes or reopens a chat on the canvas; a running turn keeps running.
    #[serde(rename = "chat.canvas")]
    ChatCanvas { node_id: NodeId, off_canvas: bool },
    /// → the assistant `Node`. Display only (ADR 0019): `content.text` and the CLI's history stay. `""`
    /// clears `display_text`.
    #[serde(rename = "reply.update")]
    ReplyUpdate {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_text: Option<String>,
    },
    /// → `Project`; the existing one for a known path, restored if it was archived. `collection_id`
    /// counts for a new one only.
    #[serde(rename = "project.add")]
    ProjectAdd {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection_id: Option<CollectionId>,
    },
    /// → `Node[]` in tree preorder ([`preorder`](crate::preorder)), without deleted branches.
    #[serde(rename = "node.list")]
    NodeList { project_id: ProjectId },
    /// → `null`, once the turns running in the branch are stopped and it is gone. Soft: `node.restore`
    /// undoes it.
    #[serde(rename = "node.delete")]
    NodeDelete { node_id: NodeId },
    /// → `Node[]`: what came back, in preorder.
    #[serde(rename = "node.restore")]
    NodeRestore { node_id: NodeId },
    /// → `Node`: an empty draft, the head of a branch window under the reply `parent_id` or beside the
    /// sent message `message_id`; with neither, of a new chat. The options are the picks its window
    /// starts with.
    #[serde(rename = "branch.create")]
    BranchCreate {
        project_id: ProjectId,
        #[serde(default)]
        parent_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<NodeId>,
        #[serde(flatten)]
        options: TurnOptions,
    },
    /// → the branch head `Node`, docked onto its parent message's version switcher or not.
    #[serde(rename = "branch.dock")]
    BranchDock { node_id: NodeId, docked: bool },
    /// → [`TurnStarted`]. Fills `node_id` if it is a draft, else adds a user child to it. One turn per
    /// window, at most `global/max_concurrent_turns` in all, else `busy` (ADR 0008).
    #[serde(rename = "turn.send")]
    TurnSend {
        node_id: NodeId,
        prompt: String,
        #[serde(flatten)]
        options: TurnOptions,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentInput>,
    },
    /// → [`Aside`](crate::Aside), `streaming`. A running turn never makes it `busy`.
    #[serde(rename = "aside.ask")]
    AsideAsk { node_id: NodeId, prompt: String },
    /// → `Aside[]` of the project, newest first.
    #[serde(rename = "aside.list")]
    AsideList { project_id: ProjectId },
    /// → `null`. It ends `error` "cancelled"; a no-op when it is not running.
    #[serde(rename = "aside.cancel")]
    AsideCancel { aside_id: AsideId },
    /// → `null`. A finished one only. Soft: `aside.restore` undoes it.
    #[serde(rename = "aside.delete")]
    AsideDelete { aside_id: AsideId },
    /// → [`Aside`](crate::Aside).
    #[serde(rename = "aside.restore")]
    AsideRestore { aside_id: AsideId },
    /// → [`Aside`](crate::Aside) with `branch_node_id`: a branch with its question and answer, which goes
    /// on in its session; without a finished answer the question is asked again as a turn.
    #[serde(rename = "aside.branch")]
    AsideBranch { aside_id: AsideId },
    /// → [`CanvasLayout`], empty when none was saved.
    #[serde(rename = "canvas.get")]
    CanvasGet { project_id: ProjectId },
    /// → `null`. `conflict` when another connection has stored one since this connection's last
    /// `canvas.get` or `canvas.set` of it.
    #[serde(rename = "canvas.set")]
    CanvasSet {
        project_id: ProjectId,
        layout: CanvasLayout,
    },
    /// → `View[]`, oldest first.
    #[serde(rename = "view.list")]
    ViewList { project_id: ProjectId },
    /// → [`View`](crate::View).
    #[serde(rename = "view.create")]
    ViewCreate {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        linked_id: Option<NodeId>,
        #[serde(default)]
        state: ViewState,
        item: ViewItem,
    },
    /// → [`View`](crate::View), with what is given set. Not both: `linked_id` and `unlink`, `place` and
    /// `tile`.
    #[serde(rename = "view.update")]
    ViewUpdate {
        view_id: ViewId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<ViewState>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<ViewItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        linked_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unlink: bool,
        /// Make the View loose at this rect.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<ViewPlace>,
        /// Put it back inside its chat's Views window.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        tile: bool,
    },
    /// → `null`. Soft: `view.restore` undoes it.
    #[serde(rename = "view.delete")]
    ViewDelete { view_id: ViewId },
    /// → [`View`](crate::View).
    #[serde(rename = "view.restore")]
    ViewRestore { view_id: ViewId },
    /// → [`Attachment`](crate::Attachment).
    #[serde(rename = "attachment.get")]
    AttachmentGet { id: AttachmentId },
    /// → [`TurnStarted`]. Asks a sent user message again in its place: a retry, or an edit with `prompt`
    /// (ADR 0024). Without any of `options`: on the message's account, model and effort.
    #[serde(rename = "turn.resend")]
    TurnResend {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        #[serde(flatten)]
        options: TurnOptions,
    },
    /// → `Node`: attempt `node_id`, now standing in its message's place (ADR 0024); `null` if it was
    /// deleted meanwhile. A turn running in the window is stopped first. Runs nothing.
    #[serde(rename = "turn.restore")]
    TurnRestore { node_id: NodeId },
    /// → [`ContextUsage`](crate::ContextUsage): the newest snapshot after assistant node `node_id`, or
    /// `null`.
    #[serde(rename = "context.usage")]
    ContextUsage { node_id: NodeId },
    /// → as [`Self::ContextUsage`], at once, and asks the CLI again if that costs nothing:
    /// `context_usage` tells a new answer. None is no error.
    #[serde(rename = "context.refresh")]
    ContextRefresh { node_id: NodeId },
    /// → `PlanTask[]`: the plan of the branch as it stood at `node_id`.
    #[serde(rename = "plan.get")]
    PlanGet { node_id: NodeId },
    /// → `null`. Stops the turn of `node_id`'s window alone; without `node_id` every running turn.
    #[serde(rename = "turn.cancel")]
    TurnCancel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
    },
    /// → `PermissionRequest[]` still pending. The connection gets this project's events from then on, in
    /// place of those of an earlier one.
    #[serde(rename = "events.subscribe")]
    EventsSubscribe { project_id: ProjectId },
    /// → [`Inbox`](crate::Inbox): pending requests of every project, and those decided at or after
    /// `since`, newest first, at most 200.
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
    /// → `AllowRule[]` of every workspace, newest first.
    #[serde(rename = "allow_rule.list")]
    AllowRuleList {},
    /// → `null`. Soft: `allow_rule.restore` undoes it.
    #[serde(rename = "allow_rule.delete")]
    AllowRuleDelete { rule_id: AllowRuleId },
    /// → `null`. A no-op when the tool was always-allowed again meanwhile: the newer rule stays.
    #[serde(rename = "allow_rule.restore")]
    AllowRuleRestore { rule_id: AllowRuleId },
    /// → [`FolderSettings`](crate::FolderSettings), read from the files now. Only Claude and Antigravity
    /// are asked about.
    #[serde(rename = "folder.get")]
    FolderGet {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Driver::is_claude")]
        driver: Driver,
    },
    /// → the same record. A yes to files that changed since the record `seen` is from is not taken: the
    /// record has no `answer`. Antigravity takes only a yes (ADR 0032, 0035).
    #[serde(rename = "folder.answer")]
    FolderAnswer {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Driver::is_claude")]
        driver: Driver,
        #[serde(alias = "claude")]
        answer: FolderChoice,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<String>,
    },
    /// → [`FolderAnswered`](crate::FolderAnswered)`[]`: every answer, by workspace.
    #[serde(rename = "folder.list")]
    FolderList {},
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
    /// → `Account[]`: every account by id; [`FIRST_ACCOUNT`](crate::FIRST_ACCOUNT) is always there.
    #[serde(rename = "account.list")]
    AccountList {},
    /// → [`Account`](crate::Account). `config_dir` (absolute): the CLI's own settings folder for this
    /// login, where the user signs in with the CLI itself. `bin`: a path or a name on `PATH`.
    #[serde(rename = "account.add")]
    AccountAdd {
        driver: Driver,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bin: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_dir: Option<String>,
    },
    /// → [`Account`](crate::Account). `""` clears `bin` or `config_dir`. A running turn is not touched.
    /// Another folder is another login: the account's limits are forgotten.
    #[serde(rename = "account.update")]
    AccountUpdate {
        account_id: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bin: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_dir: Option<String>,
    },
    /// → `null`, at once; `accounts_updated` has the models. It can start the CLI, but sends no message:
    /// ask when a picker opens.
    #[serde(rename = "account.models")]
    AccountModels { account_id: AccountId },
    /// → `AccountUsage[]`: the last limits each account's CLI reported. One that reported none is not in
    /// it.
    #[serde(rename = "usage.limits")]
    UsageLimits {},
    /// → as [`Self::UsageLimits`], at once, and asks the CLI (without `account_id`: of every account),
    /// which costs nothing: `usage_updated` has the answer, or says that there was none.
    #[serde(rename = "usage.refresh")]
    UsageRefresh {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// → [`CostReport`](crate::CostReport) of the last `days` (1 to 365) local days.
    #[serde(rename = "usage.cost")]
    UsageCost {
        #[serde(default = "default_cost_days")]
        days: u32,
        #[serde(default)]
        tz_offset_min: i32,
    },
    /// → `SlashCommand[]` of `node_id`'s chat on that account (absent: the node's own). Empty before any
    /// process of the account ran there.
    #[serde(rename = "chat.commands")]
    ChatCommands {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// → [`DaemonVersion`](crate::DaemonVersion). Asked first: a daemon older than the call answers
    /// `bad_request` (ADR 0027).
    #[serde(rename = "daemon.version")]
    DaemonVersion {},
    /// → `null`, then the daemon stops. `busy` while anything runs ([`Work`](crate::Work)), unless
    /// `force`.
    #[serde(rename = "daemon.stop")]
    DaemonStop {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    /// → `Agent[]` of `node_id`'s chat, oldest first.
    #[serde(rename = "agent.list")]
    AgentList { node_id: NodeId },
    /// → `Node[]`: the agent's own chat in tree preorder. Mid-turn the node events carry the rest.
    #[serde(rename = "agent.nodes")]
    AgentNodes { agent_id: AgentId },
    /// → [`Agent`](crate::Agent)`[]`: every one that waits for `folder.answer`, in any project, oldest
    /// first. `agent_updated` of such a one goes to every client until it waits no longer.
    #[serde(rename = "agent.waiting")]
    AgentWaiting {},
    /// → [`Shell`](crate::Shell)`[]` of `node_id`'s chat, oldest first, ended ones too.
    #[serde(rename = "shell.list")]
    ShellList { node_id: NodeId },
    /// → [`Shell`](crate::Shell)`[]`: every one that runs, in any project; also those whose chat or
    /// branch was deleted, which no other list has.
    #[serde(rename = "shell.running")]
    ShellRunning {},
    /// → [`ShellOutput`](crate::ShellOutput) after byte `from` (0, or the `end` of the last answer). No
    /// event tells of output: ask while somebody looks. `internal`: it cannot be read; an empty text means
    /// that the shell wrote nothing.
    #[serde(rename = "shell.output")]
    ShellOutput {
        shell_id: ShellId,
        #[serde(default)]
        from: u64,
    },
    /// → `null` when it has ended. `internal`: it was not ended and may still run.
    #[serde(rename = "shell.stop")]
    ShellStop { shell_id: ShellId },
    /// → [`Shell`](crate::Shell), `told` now: a turn tells the CLI how it ended, at once or after the
    /// running one. Once per shell. If that turn cannot start later, `told` goes back (`shell_updated`).
    #[serde(rename = "shell.tell")]
    ShellTell { shell_id: ShellId },
    /// → [`ChatDescribed`], stored on the chat's root as the agent's (ADR 0014). `busy`, too, when the
    /// owner edited the description meanwhile.
    #[serde(rename = "chat.describe")]
    ChatDescribe { node_id: NodeId },
    /// → [`ChatMode`] of `node_id`'s window (ADR 0023). `bypass` holds for one CLI: that of
    /// `account_id`, or without it that of the window's last message.
    #[serde(rename = "chat.set_mode")]
    ChatSetMode {
        node_id: NodeId,
        mode: PermissionMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// → [`ChatMode`].
    #[serde(rename = "chat.get_mode")]
    ChatGetMode { node_id: NodeId },
    /// → [`ChatCleared`]. The window's next turn starts a fresh CLI session; older messages stay in the
    /// DAG and are never sent again (ADR 0015).
    #[serde(rename = "chat.clear")]
    ChatClear { node_id: NodeId },
    /// → [`ProjectFiles`] that match `query`, best first. `limit`: 50 unless given, at most 500.
    #[serde(rename = "project.files")]
    ProjectFiles {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
}

fn default_cost_days() -> u32 {
    30
}

/// A field left out keeps its value.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ProjectPatch {
    pub project_id: ProjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection_id: Option<CollectionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ItemState>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TurnStarted {
    pub user_node: Node,
    pub assistant_node: Node,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatDescribed {
    pub description: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatMode {
    /// The window's head.
    pub node_id: NodeId,
    #[serde(deserialize_with = "crate::records::mode_or_auto")]
    pub mode: PermissionMode,
    /// The CLI that `bypass` was picked for: the next turn on any other one runs in `auto`. Absent
    /// with `auto`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bypass_cli: Option<Driver>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatCleared {
    /// The window's head.
    pub node_id: NodeId,
    /// The window's `session_epoch` after the call.
    pub session_epoch: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ProjectFiles {
    pub files: Vec<String>,
    #[serde(default)]
    pub truncated: bool,
}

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
    pub code: ErrorCode,
    /// Display text only: clients branch on `code`.
    pub message: String,
    /// With `folder_question`: the CLI that the turn would start, whose files the question is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<Driver>,
}

impl RpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
            driver: None,
        }
    }

    pub fn folder_question(driver: Driver, message: impl Into<String>) -> RpcError {
        RpcError {
            driver: Some(driver),
            ..RpcError::new(ErrorCode::FolderQuestion, message)
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed or invalid params, an unknown method, or a request the method refuses.
    BadRequest,
    NotFound,
    /// That chat already runs a turn, or `global/max_concurrent_turns` turns run (ADR 0008).
    Busy,
    Internal,
    /// The Inbox cannot be deleted or moved, and nothing moves before it.
    InboxLocked,
    /// Another collection already has that name, or another account that folder.
    AlreadyExists,
    /// The folder has files that the chat's CLI takes settings from, and the user has not said whether to
    /// start with them: nothing was started or stored. `folder.get` and `folder.answer` with the error's
    /// `driver`, then send again.
    FolderQuestion,
    /// Another connection has stored that canvas since this one last read or stored it: nothing was
    /// stored. `canvas.get`, then the change again on top of it.
    Conflict,
    /// A code this build does not know (a newer daemon): a failure; show `message`.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(untagged)]
pub enum ServerMsg {
    Response(Response),
    Event(Box<Event>),
}

impl ServerMsg {
    pub fn event(e: Event) -> Self {
        ServerMsg::Event(Box::new(e))
    }
}

/// One NDJSON line, trailing `\n` included.
pub fn encode<T: Serialize>(msg: &T) -> String {
    // serde_json escapes newlines inside strings: one message is one line.
    let mut s = serde_json::to_string(msg).expect("protocol types always serialize");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests;
