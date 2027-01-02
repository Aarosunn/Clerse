use crate::accounts::Driver;
use crate::events::EventMsg;
use crate::records::{
    AccountId, AgentId, AllowRuleId, AsideId, AttachmentId, AttachmentInput, Author, CanvasFull,
    CanvasLayout, CollectionId, Decision, FolderChoice, ItemState, MessageId, Node, NodeId,
    PermissionMode, ProjectId, RulesGo, SavedPromptId, ScheduleId, ShellId, TurnOptions, ViewId,
    ViewItem, ViewPlace, ViewState, When, WipeId,
};
use crate::records::{Can, ClientId, Once, Place, ReadUpTo, UploadId};
use crate::records::{ShellName, TerminalBytes, TerminalId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub once: Option<Once>,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rules_go: Option<RulesGo>,
    },
    /// → `Project[]`, one per update in the order given.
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
    /// → `ProjectId[]`: the workspaces it held, now in the Inbox.
    #[serde(rename = "collection.delete")]
    CollectionDelete { collection_id: CollectionId },
    /// → the `Collection`.
    #[serde(rename = "collection.restore")]
    CollectionRestore {
        collection_id: CollectionId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        project_ids: Vec<ProjectId>,
    },
    /// → the chat root or branch head `Node`.
    #[serde(rename = "chat.update")]
    ChatUpdate {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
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
    /// → the chat's root `Node`.
    #[serde(rename = "chat.canvas")]
    ChatCanvas { node_id: NodeId, off_canvas: bool },
    /// → the assistant `Node`.
    #[serde(rename = "reply.update")]
    ReplyUpdate {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_text: Option<String>,
    },
    /// → `Project`; the existing one for a known path, restored if it was archived.
    #[serde(rename = "project.add")]
    ProjectAdd {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection_id: Option<CollectionId>,
    },
    #[serde(rename = "project.create")]
    ProjectCreate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection_id: Option<CollectionId>,
    },
    /// → `Node[]` in tree preorder ([`preorder`](crate::preorder)), without deleted branches.
    #[serde(rename = "node.list")]
    NodeList { project_id: ProjectId },
    #[serde(rename = "chat.nodes")]
    ChatNodes { node_id: NodeId },
    /// → `null`, once the turns running in the branch are stopped and it is gone.
    #[serde(rename = "node.delete")]
    NodeDelete { node_id: NodeId },
    /// → `Node[]`: what came back, in preorder.
    #[serde(rename = "node.restore")]
    NodeRestore { node_id: NodeId },
    /// → `Node`: an empty draft, the head of a branch window under the reply `parent_id` or beside the
    /// sent message `message_id`; with neither, of a new chat.
    #[serde(rename = "branch.create")]
    BranchCreate {
        project_id: ProjectId,
        #[serde(default)]
        parent_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<NodeId>,
        #[serde(flatten)]
        options: TurnOptions,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repos: Option<Vec<String>>,
    },
    /// → the branch head `Node`, docked onto its parent message's version switcher or not.
    #[serde(rename = "branch.dock")]
    BranchDock { node_id: NodeId, docked: bool },
    #[serde(rename = "repo.list")]
    RepoList { project_id: ProjectId },
    #[serde(rename = "repo.add")]
    RepoAdd { node_id: NodeId, path: String },
    #[serde(rename = "repo.remove")]
    RepoRemove { node_id: NodeId, path: String },
    #[serde(rename = "canvas.chats")]
    CanvasChats { project_id: ProjectId },
    #[serde(rename = "canvas.show")]
    CanvasShow {
        project_id: ProjectId,
        node_id: NodeId,
    },
    #[serde(rename = "canvas.pin")]
    CanvasPin { node_id: NodeId, pinned: bool },
    /// → [`TurnStarted`].
    #[serde(rename = "turn.send")]
    TurnSend {
        node_id: NodeId,
        prompt: String,
        #[serde(flatten)]
        options: TurnOptions,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentInput>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        goes_on: bool,
    },
    /// → [`Aside`](crate::Aside), `streaming`.
    #[serde(rename = "aside.ask")]
    AsideAsk {
        node_id: NodeId,
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view_id: Option<ViewId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        formula: Option<FormulaAsk>,
    },
    /// → `Aside[]` of the project, newest first.
    #[serde(rename = "aside.list")]
    AsideList { project_id: ProjectId },
    /// → `null`.
    #[serde(rename = "aside.cancel")]
    AsideCancel { aside_id: AsideId },
    /// → `null`.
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
    /// → `null`.
    #[serde(rename = "canvas.set")]
    CanvasSet {
        project_id: ProjectId,
        layout: CanvasLayout,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<Place>,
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
    /// → [`View`](crate::View), with what is given set.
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<Place>,
    },
    /// → `null`.
    #[serde(rename = "view.delete")]
    ViewDelete { view_id: ViewId },
    /// → [`View`](crate::View).
    #[serde(rename = "view.restore")]
    ViewRestore { view_id: ViewId },
    /// → [`Attachment`](crate::Attachment).
    #[serde(rename = "attachment.get")]
    AttachmentGet { id: AttachmentId },
    /// → [`TurnStarted`].
    #[serde(rename = "turn.resend")]
    TurnResend {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        #[serde(flatten)]
        options: TurnOptions,
    },
    /// → `Node`: attempt `node_id`, now standing in its message's place (ADR 0024); `null` if it was
    /// deleted meanwhile.
    #[serde(rename = "turn.restore")]
    TurnRestore { node_id: NodeId },
    /// → [`ContextUsage`](crate::ContextUsage): the newest snapshot after assistant node `node_id`, or
    /// `null`.
    #[serde(rename = "context.usage")]
    ContextUsage { node_id: NodeId },
    /// → as [`Self::ContextUsage`], at once, and asks the CLI again if that costs nothing:
    /// `context_usage` tells a new answer.
    #[serde(rename = "context.refresh")]
    ContextRefresh { node_id: NodeId },
    /// → `PlanTask[]`: the plan of the branch as it stood at `node_id`.
    #[serde(rename = "plan.get")]
    PlanGet { node_id: NodeId },
    /// → `null`.
    #[serde(rename = "turn.cancel")]
    TurnCancel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
    },
    /// → `PermissionRequest[]` still pending.
    #[serde(rename = "events.subscribe")]
    EventsSubscribe { project_id: ProjectId },
    /// → [`Inbox`](crate::Inbox): the requests of every project that wait for an answer.
    #[serde(rename = "inbox.list")]
    InboxList {},
    /// → [`SavedPrompt`](crate::SavedPrompt)`[]` of the project, by window, then in their order.
    #[serde(rename = "inbox.list_saved")]
    InboxListSaved { project_id: ProjectId },
    /// → `SavedPrompt`, as the calls below; `inbox.delete`: `null`; `inbox.send`: [`TurnStarted`].
    #[serde(rename = "inbox.save")]
    InboxSave {
        node_id: NodeId,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentInput>,
    },
    #[serde(rename = "inbox.update")]
    InboxUpdate {
        saved_prompt_id: SavedPromptId,
        version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachments: Option<Vec<AttachmentInput>>,
    },
    #[serde(rename = "inbox.move")]
    InboxMove {
        saved_prompt_id: SavedPromptId,
        to: u32,
    },
    #[serde(rename = "inbox.delete")]
    InboxDelete { saved_prompt_id: SavedPromptId },
    #[serde(rename = "inbox.restore")]
    InboxRestore { saved_prompt_id: SavedPromptId },
    #[serde(rename = "inbox.send")]
    InboxSend {
        saved_prompt_id: SavedPromptId,
        #[serde(flatten)]
        options: TurnOptions,
    },
    #[serde(rename = "message.inbox")]
    MessageInbox { node_id: NodeId },
    #[serde(rename = "message.waiting")]
    MessageWaiting {},
    #[serde(rename = "message.sent")]
    MessageSent { node_id: NodeId },
    #[serde(rename = "message.post")]
    MessagePost {
        node_id: NodeId,
        text: String,
        #[serde(flatten)]
        options: TurnOptions,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentInput>,
    },
    #[serde(rename = "message.delete")]
    MessageDelete { message_id: MessageId },
    #[serde(rename = "message.go_on")]
    MessageGoOn { node_id: NodeId },
    #[serde(rename = "message.receive")]
    MessageReceive { node_id: NodeId, on: bool },
    #[serde(rename = "schedule.list")]
    ScheduleList {},
    #[serde(rename = "schedule.add")]
    ScheduleAdd {
        node_id: NodeId,
        text: String,
        when: When,
    },
    #[serde(rename = "schedule.delete")]
    ScheduleDelete { schedule_id: ScheduleId },
    #[serde(rename = "schedule.send")]
    ScheduleSend { schedule_id: ScheduleId },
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
    /// → `null`.
    #[serde(rename = "allow_rule.delete")]
    AllowRuleDelete { rule_id: AllowRuleId },
    /// → `null`.
    #[serde(rename = "allow_rule.restore")]
    AllowRuleRestore { rule_id: AllowRuleId },
    /// → [`FolderSettings`](crate::FolderSettings), read from the files now.
    #[serde(rename = "folder.get")]
    FolderGet {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Driver::is_claude")]
        driver: Driver,
    },
    /// → the same record.
    #[serde(rename = "folder.answer")]
    FolderAnswer {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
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
    /// → [`Account`](crate::Account).
    #[serde(rename = "account.add")]
    AccountAdd {
        driver: Driver,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bin: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_dir: Option<String>,
    },
    /// → [`Account`](crate::Account).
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
    /// → `null`, at once; `accounts_updated` has the models.
    #[serde(rename = "account.models")]
    AccountModels { account_id: AccountId },
    /// → `AccountUsage[]`: the last limits each account's CLI reported.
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tz: Option<String>,
        #[serde(default)]
        tz_offset_min: i32,
    },
    /// → `SlashCommand[]` of `node_id`'s chat on that account (absent: the node's own).
    #[serde(rename = "chat.commands")]
    ChatCommands {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// → [`DaemonVersion`](crate::DaemonVersion).
    #[serde(rename = "daemon.version")]
    DaemonVersion {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        tells_user: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<ClientId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lean: bool,
    },
    /// → `null`, then the daemon stops.
    #[serde(rename = "daemon.stop")]
    DaemonStop {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    /// → `Agent[]` of `node_id`'s chat, oldest first.
    #[serde(rename = "agent.list")]
    AgentList { node_id: NodeId },
    /// → `Node[]`: the agent's own chat in tree preorder.
    #[serde(rename = "agent.nodes")]
    AgentNodes { agent_id: AgentId },
    /// → [`Agent`](crate::Agent)`[]`: every one that waits for `folder.answer`, in any project, oldest
    /// first.
    #[serde(rename = "agent.waiting")]
    AgentWaiting {},
    /// → [`Shell`](crate::Shell)`[]` of `node_id`'s chat, oldest first, ended ones too.
    #[serde(rename = "shell.list")]
    ShellList { node_id: NodeId },
    /// → [`Shell`](crate::Shell)`[]`: every one that runs, in any project; also those whose chat or
    /// branch was deleted, which no other list has.
    #[serde(rename = "shell.running")]
    ShellRunning {},
    /// → [`ShellOutput`](crate::ShellOutput) after byte `from` (0, or the `end` of the last answer).
    #[serde(rename = "shell.output")]
    ShellOutput {
        shell_id: ShellId,
        #[serde(default)]
        from: u64,
    },
    /// → [`ToolOutput`](crate::ToolOutput) of a call whose `has_more` is set.
    #[serde(rename = "tool.output")]
    ToolOutput {
        node_id: NodeId,
        tool_use_id: String,
    },
    /// → `null` when it has ended.
    #[serde(rename = "shell.stop")]
    ShellStop { shell_id: ShellId },
    /// → [`Shell`](crate::Shell), `told` now: a turn tells the CLI how it ended, at once or after the
    /// running one.
    #[serde(rename = "shell.tell")]
    ShellTell { shell_id: ShellId },

    #[serde(rename = "terminal.list")]
    TerminalList { project_id: ProjectId },
    #[serde(rename = "terminal.open")]
    TerminalOpen {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
        cols: u16,
        rows: u16,
    },
    #[serde(rename = "terminal.start")]
    TerminalStart {
        terminal_id: TerminalId,
        cols: u16,
        rows: u16,
    },
    #[serde(rename = "terminal.rename")]
    TerminalRename {
        terminal_id: TerminalId,
        name: String,
    },
    #[serde(rename = "terminal.close")]
    TerminalClose {
        terminal_id: TerminalId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        anyway: bool,
    },
    #[serde(rename = "terminal.read")]
    TerminalRead {
        shell: ShellName,
        #[serde(default)]
        from: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wait: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        most: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        skip: bool,
    },
    #[serde(rename = "terminal.write")]
    TerminalWrite {
        shell: ShellName,
        data: TerminalBytes,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        answer: bool,
    },
    #[serde(rename = "terminal.resize")]
    TerminalResize {
        shell: ShellName,
        cols: u16,
        rows: u16,
    },

    /// → [`ChatDescribed`], stored on the chat's root as the agent's (ADR 0014).
    #[serde(rename = "chat.describe")]
    ChatDescribe { node_id: NodeId },
    /// → [`ChatMode`] of `node_id`'s window (ADR 0023).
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
    /// → [`ChatCleared`].
    #[serde(rename = "chat.clear")]
    ChatClear { node_id: NodeId },
    #[serde(rename = "chat.wipe")]
    ChatWipe {
        node_id: NodeId,
        #[serde(default = "yes", skip_serializing_if = "is_yes")]
        keep_window: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        now: bool,
    },
    #[serde(rename = "chat.unwipe")]
    ChatUnwipe { wipe_id: WipeId },
    #[serde(rename = "wipe.list")]
    WipeList {},
    /// → [`ProjectFiles`] that match `query`, best first.
    #[serde(rename = "project.files")]
    ProjectFiles {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    #[serde(rename = "copy.list")]
    CopyList { project_id: ProjectId },
    #[serde(rename = "copy.diff")]
    CopyDiff { project_id: ProjectId, path: String },
    #[serde(rename = "copy.merge")]
    CopyMerge {
        project_id: ProjectId,
        path: String,
        head: String,
    },
    #[serde(rename = "session.list")]
    SessionList { project_id: ProjectId },
    #[serde(rename = "session.open")]
    SessionOpen {
        project_id: ProjectId,
        account_id: AccountId,
        session_id: String,
    },
    #[serde(rename = "session.line")]
    SessionLine { node_id: NodeId },
    #[serde(rename = "session.elsewhere")]
    SessionElsewhere { node_id: NodeId },
    #[serde(rename = "chat.remote_control")]
    ChatRemoteControl { node_id: NodeId, enabled: bool },
    #[serde(rename = "chat.get_remote_control")]
    ChatGetRemoteControl { node_id: NodeId },
    #[serde(rename = "schedule.change")]
    ScheduleChange {
        schedule_id: ScheduleId,
        text: String,
        when: When,
    },
    #[serde(rename = "events.resume")]
    EventsResume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        common: Option<Place>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        projects: Vec<ReadUpTo>,
    },
    #[serde(rename = "picture.read")]
    PictureRead {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view_id: Option<ViewId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachment_id: Option<AttachmentId>,
        from: u64,
        most: u32,
    },
    #[serde(rename = "dir.list")]
    DirList {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hidden: bool,
    },
    #[serde(rename = "file.read")]
    FileRead {
        project_id: ProjectId,
        path: String,
        from: u64,
        most: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unless: Option<String>,
    },
    #[serde(rename = "file.save")]
    FileSave {
        project_id: ProjectId,
        path: String,
        upload: UploadId,
        mark: String,
    },
    #[serde(rename = "upload.begin")]
    UploadBegin { upload: UploadId, bytes: u64 },
    #[serde(rename = "upload.piece")]
    UploadPiece {
        upload: UploadId,
        from: u64,
        data: String,
    },
    #[serde(rename = "upload.drop")]
    UploadDrop { upload: UploadId },
}

impl Request {
    pub fn needs(&self) -> Vec<Can> {
        let mut needs = self.call.needs();
        if self.once.is_some() && !(self.call.only_reads() || self.call.may_happen_twice()) {
            needs.push(Can::Once);
        }
        needs
    }
}

impl Call {
    fn only_reads(&self) -> bool {
        matches!(
            self,
            Call::ProjectList { .. }
                | Call::CollectionList { .. }
                | Call::NodeList { .. }
                | Call::ChatNodes { .. }
                | Call::AsideList { .. }
                | Call::CanvasGet { .. }
                | Call::CanvasChats { .. }
                | Call::RepoList { .. }
                | Call::ViewList { .. }
                | Call::AttachmentGet { .. }
                | Call::ContextUsage { .. }
                | Call::PlanGet { .. }
                | Call::InboxList { .. }
                | Call::InboxListSaved { .. }
                | Call::MessageInbox { .. }
                | Call::MessageWaiting { .. }
                | Call::MessageSent { .. }
                | Call::ScheduleList { .. }
                | Call::AllowRuleList { .. }
                | Call::FolderGet { .. }
                | Call::FolderList { .. }
                | Call::SettingsGet { .. }
                | Call::AccountList { .. }
                | Call::UsageLimits { .. }
                | Call::UsageCost { .. }
                | Call::AgentList { .. }
                | Call::AgentNodes { .. }
                | Call::AgentWaiting { .. }
                | Call::ShellList { .. }
                | Call::ShellRunning { .. }
                | Call::ShellOutput { .. }
                | Call::TerminalList { .. }
                | Call::TerminalRead { .. }
                | Call::ToolOutput { .. }
                | Call::ChatGetMode { .. }
                | Call::ChatGetRemoteControl { .. }
                | Call::ProjectFiles { .. }
                | Call::CopyList { .. }
                | Call::CopyDiff { .. }
                | Call::SessionList { .. }
                | Call::SessionLine { .. }
                | Call::SessionElsewhere { .. }
                | Call::WipeList { .. }
                | Call::PictureRead { .. }
                | Call::DirList { .. }
                | Call::FileRead { .. }
        )
    }

    fn may_happen_twice(&self) -> bool {
        matches!(
            self,
            Call::DaemonVersion { .. }
                | Call::DaemonStop { .. }
                | Call::EventsSubscribe { .. }
                | Call::EventsResume { .. }
                | Call::UploadBegin { .. }
                | Call::UploadPiece { .. }
                | Call::UploadDrop { .. }
                | Call::TerminalWrite { .. }
                | Call::TerminalResize { .. }
                | Call::CanvasShow { .. }
                | Call::AccountModels { .. }
                | Call::ChatCommands { .. }
                | Call::ContextRefresh { .. }
                | Call::UsageRefresh { .. }
        )
    }

    pub fn needs(&self) -> Vec<Can> {
        let uploaded = |files: &[AttachmentInput]| files.iter().any(|f| f.upload.is_some());
        let left_out = |item: &ViewItem| item.data_bytes.is_some();
        let (numbers, files) = match self {
            Call::EventsResume { .. } => (true, false),
            Call::CanvasSet { seen, .. } => (seen.is_some(), false),
            Call::ViewUpdate { seen, item, .. } => {
                (seen.is_some(), item.as_ref().is_some_and(left_out))
            }
            Call::ViewCreate { item, .. } => (false, left_out(item)),
            Call::TurnSend { attachments, .. }
            | Call::MessagePost { attachments, .. }
            | Call::InboxSave { attachments, .. } => (false, uploaded(attachments)),
            Call::InboxUpdate { attachments, .. } => {
                (false, attachments.as_deref().is_some_and(uploaded))
            }
            Call::PictureRead { .. }
            | Call::DirList { .. }
            | Call::FileRead { .. }
            | Call::FileSave { .. }
            | Call::UploadBegin { .. }
            | Call::UploadPiece { .. }
            | Call::UploadDrop { .. } => (false, true),
            _ => (false, false),
        };
        let needs = [(numbers, Can::Numbers), (files, Can::Files)];
        (needs.into_iter().filter_map(|(is, can)| is.then_some(can))).collect()
    }
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

fn default_cost_days() -> u32 {
    30
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FormulaAsk {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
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
    pub session_epoch: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFiles {
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub paths: BTreeMap<u32, String>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Response {
    pub id: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Value),
    Error(RpcError),
}

const NOT_SHOWN: &str = "Result(not shown)";

const TERMINAL_FIELDS: [&str; 8] = [
    "from", "end", "start", "pieces", "data", "answers", "skipped", "ended",
];

fn has_a_terminals_field(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            TERMINAL_FIELDS.contains(&name.as_str()) || has_a_terminals_field(value)
        }),
        Value::Array(all) => all.iter().any(has_a_terminals_field),
        _ => false,
    }
}

impl fmt::Debug for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Result(Value::String(_) | Value::Array(_)) => f.write_str(NOT_SHOWN),
            Self::Result(value) if has_a_terminals_field(value) => f.write_str(NOT_SHOWN),
            Self::Result(value) => f.debug_tuple("Result").field(value).finish(),
            Self::Error(error) => f.debug_tuple("Error").field(error).finish(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: ErrorCode,
    /// Display text only: clients branch on `code`.
    pub message: String,
    /// With `folder_question`: the CLI of the turn, and in `path` its folder. With `repo_missing`: only `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<Driver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full: Option<CanvasFull>,
}

impl RpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
            driver: None,
            path: None,
            full: None,
        }
    }

    pub fn canvas_full(full: CanvasFull, message: impl Into<String>) -> RpcError {
        RpcError {
            full: Some(full),
            ..RpcError::new(ErrorCode::CanvasFull, message)
        }
    }

    pub fn folder_question(
        driver: Driver,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> RpcError {
        RpcError {
            driver: Some(driver),
            path: Some(path.into()),
            ..RpcError::new(ErrorCode::FolderQuestion, message)
        }
    }

    pub fn repo_missing(path: impl Into<String>, message: impl Into<String>) -> RpcError {
        RpcError {
            path: Some(path.into()),
            ..RpcError::new(ErrorCode::RepoMissing, message)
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
    /// `driver` and `path`, then send again.
    FolderQuestion,
    RepoMissing,
    /// What was changed is not the newest any more: nothing was stored. Read it again first.
    Conflict,
    WentOn,
    NotAllowed,
    CanvasFull,
    UsedId,
    Dropped,
    Unsure,
    NoUpload,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(untagged)]
pub enum ServerMsg {
    Response(Response),
    Event(Box<EventMsg>),
}

impl ServerMsg {
    pub fn event(e: impl Into<EventMsg>) -> Self {
        ServerMsg::Event(Box::new(e.into()))
    }
}

pub fn encode<T: Serialize>(msg: &T) -> String {
    let mut s = serde_json::to_string(msg).expect("protocol types always serialize");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests;
