//! Requests, responses and the envelope the daemon writes to a client.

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

/// Every method. Each doc line says what `result` holds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "method", content = "params")]
pub enum Call {
    /// → `Project[]`: every project, archived ones included (their `state` says so). An old
    /// client's `include_trashed` is ignored.
    #[serde(rename = "project.list")]
    ProjectList {},
    /// → `Project`. Sets what is given: `collection_id` (the collection it moves to), `state`
    /// (`archived` is soft: nothing is deleted). Emits `project_updated` when something changed.
    /// `not_found` for an unknown workspace, or a collection that is unknown or deleted.
    #[serde(rename = "project.update")]
    ProjectUpdate {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection_id: Option<CollectionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<ItemState>,
    },
    /// → `Project[]`, one per update in the order given. Each update works as `project.update`,
    /// all in one transaction: when one is refused nothing changes, and the call answers that
    /// refusal (`not_found`). `bad_request` when a workspace is named twice. Emits
    /// `project_updated` for each workspace that changed, in order, once all are stored. The
    /// Hub's marked canvases move (`p`) and archive (`d d`) with it, and their undo too.
    #[serde(rename = "project.update_many")]
    ProjectUpdateMany { updates: Vec<ProjectPatch> },
    /// → `Collection[]`: every collection in list order, the Inbox first.
    #[serde(rename = "collection.list")]
    CollectionList {},
    /// → the new `Collection`, last in the list. `name` is trimmed: `bad_request` when it is
    /// then empty, over 60 characters or has a control character; `already_exists` when another
    /// collection has exactly that name (case counts). Emits `collections_updated`.
    #[serde(rename = "collection.add")]
    CollectionAdd { name: String },
    /// → the `Collection` at its new `position`: it moves to index `to`, and the ones in between
    /// shift over by one. `inbox_locked` for the Inbox or `to: 0`; `bad_request` for a `to` past
    /// the end; `not_found` for an unknown or deleted collection. Emits `collections_updated`
    /// when it moved.
    #[serde(rename = "collection.move")]
    CollectionMove {
        collection_id: CollectionId,
        to: u32,
    },
    /// → `ProjectId[]`: the workspaces it held (archived ones too), moved to the Inbox. Soft:
    /// `collection.restore` undoes it. Emits `project_updated` for each, then
    /// `collections_updated`. `inbox_locked` for the Inbox; `not_found` for an unknown or
    /// already deleted collection.
    #[serde(rename = "collection.delete")]
    CollectionDelete { collection_id: CollectionId },
    /// → the `Collection`. Undoes `collection.delete`: it comes back with its id at its old
    /// position (last, if the list is shorter now), and the workspaces `project_ids` (the
    /// delete's answer) move back into it. A no-op when it is not deleted. `already_exists`
    /// when another collection took its name meanwhile; `not_found` for an unknown collection or
    /// workspace. Emits `project_updated` for each workspace that moved, then
    /// `collections_updated`.
    #[serde(rename = "collection.restore")]
    CollectionRestore {
        collection_id: CollectionId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        project_ids: Vec<ProjectId>,
    },
    /// → the chat root or branch head `Node`. Sets what is given on the node's content
    /// (`not_found`; `bad_request` when `node_id` is neither a root nor a branch head). `by` says
    /// who writes `title` / `description`: an `agent` write never replaces an `owner` one (it
    /// succeeds and changes nothing); an `owner` write replaces anything; `""` clears (a cleared
    /// title falls back to the client's derived one). Only the owner may set `tab_named`,
    /// `collection` (`""` clears) or `state`; the last two require the chat's root node. Emits
    /// `node_updated` when something changed.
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
    /// → the chat's root `Node`. Closes (`true`) or reopens (`false`) a chat on the canvas; a
    /// running turn keeps running. Emits `node_updated` when it changed. `bad_request` when
    /// `node_id` is not a root, `not_found` if unknown.
    #[serde(rename = "chat.canvas")]
    ChatCanvas { node_id: NodeId, off_canvas: bool },
    /// → the assistant `Node`. Sets display-only fields on a finished assistant reply: `hidden`
    /// (hide/unhide in the UI) and `display_text` (`""` clears back to original; non-empty sets
    /// the owner's display edit). Original `content.text` and Claude's history are unchanged.
    /// Emits `node_updated` when something changed. `not_found` for an unknown or deleted node;
    /// `bad_request` for a user node, a streaming reply, or overlong `display_text`.
    #[serde(rename = "reply.update")]
    ReplyUpdate {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_text: Option<String>,
    },
    /// → `Project`. A new one emits `project_updated`. Adding an existing path returns the
    /// existing project (an archived one is restored to active, with `project_updated`). `collection_id` puts a new workspace in that
    /// collection (default: the Inbox; `not_found` when it is unknown or deleted); for an
    /// existing path it is ignored, so the Hub's New never moves a canvas.
    #[serde(rename = "project.add")]
    ProjectAdd {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collection_id: Option<CollectionId>,
    },
    /// → `Node[]` in tree preorder (see [`preorder`](crate::preorder)). Deleted branches are left out.
    #[serde(rename = "node.list")]
    NodeList { project_id: ProjectId },
    /// → `null`. Deletes the branch that starts at `node_id` (soft: it and everything under it
    /// leave `node.list`; `node.restore` undoes). Turns running in it are stopped first, as by
    /// `turn.cancel`; the answer comes when it is gone. Emits `view_updated` for the cards made in
    /// it (`View::call`), then `node_deleted`. `bad_request` for a chat (archive it with
    /// `chat.update`), `not_found` if unknown or hidden, `busy` if a turn does not stop.
    #[serde(rename = "node.delete")]
    NodeDelete { node_id: NodeId },
    /// → `Node[]`: what came back, in preorder (`[]` when `node_id` was not deleted). Emits
    /// `node_created` for each. `not_found` if unknown.
    #[serde(rename = "node.restore")]
    NodeRestore { node_id: NodeId },
    /// → `Node`: a new empty draft user node, the head of a branch window: under the reply
    /// `parent_id`, or beside the sent user message `message_id` (same context as it had; for a
    /// chat's first message that is none, so the branch is a root node, but no chat:
    /// [`Node::is_branch`](crate::Node::is_branch)). With neither, a new chat. Its
    /// `content.branch_of` names the message it stands beside. The options are kept on the draft
    /// (`account_id`, `content.model`, `content.effort`) for the client to send its first message
    /// with; without `account_id` it is on the account of the message or reply. Errors:
    /// `not_found` (an account too), `bad_request` for both ids, a `message_id` that is not a sent
    /// user message, or a bad option.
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
    /// → the branch head `Node`. Docks (`true`) or undocks (`false`) the branch window `node_id`
    /// belongs to onto its parent message's version switcher. Persisted on the branch head's
    /// `content.docked`; emits `node_updated` when changed. `bad_request` for a root chat;
    /// `not_found` for an unknown or deleted node.
    #[serde(rename = "branch.dock")]
    BranchDock { node_id: NodeId, docked: bool },
    /// → [`TurnStarted`]. Fills `node_id` if it is a draft, else adds a user child to it.
    /// Progress arrives as events on `events.subscribe`. One turn per window (a chat, or a branch
    /// of it), at most `global/max_concurrent_turns` (default 2) in all; otherwise `busy`
    /// (ADR 0008).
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
    /// → [`Aside`](crate::Aside) (status `streaming`). Never `busy` because a turn runs; `busy` when two asides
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
    /// → [`Aside`](crate::Aside). Undoes `aside.delete`; emits `aside_updated` (no-op when not deleted).
    /// `not_found` if unknown.
    #[serde(rename = "aside.restore")]
    AsideRestore { aside_id: AsideId },
    /// → [`Aside`](crate::Aside) with `branch_node_id`. Makes a branch under the reply the btw forked: a finished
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
    /// → `null`. Replaces the project's canvas layout. `conflict` when another connection has
    /// stored one since this connection's last `canvas.get` or `canvas.set` of it (one that never
    /// did either replaces what is there). `not_found` for an unknown project;
    /// `bad_request` for a non-finite number, a zoom <= 0, a negative window size, an `unknown`
    /// kind, more than 4096 windows or sections, duplicate section roots, or a section that is
    /// not well formed (ADR 0028; every check: PROTOCOL.md).
    #[serde(rename = "canvas.set")]
    CanvasSet {
        project_id: ProjectId,
        layout: CanvasLayout,
    },
    /// → `View[]` of the project, oldest first, deleted ones left out.
    #[serde(rename = "view.list")]
    ViewList { project_id: ProjectId },
    /// → [`View`](crate::View). Emits `view_updated`. `not_found` for an unknown project or a node (`node_id`,
    /// `linked_id`, the item's `node_id`) not in it or deleted; `bad_request` for a bad item.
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
    /// → [`View`](crate::View). Sets what is given: `state`, `item`, `linked_id` (link) or
    /// `unlink: true` (not both), `place` (loose) or `tile: true` (back in the window; not both). Emits `view_updated`. Errors as `view.create`; `not_found` for an
    /// unknown or deleted View.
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
        /// Put a loose View back inside its chat's Views window (not with `place`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        tile: bool,
    },
    /// → `null`. Hides a View (soft: `view.restore` brings it back). Emits `view_deleted`.
    /// `not_found` if unknown or already deleted.
    #[serde(rename = "view.delete")]
    ViewDelete { view_id: ViewId },
    /// → [`View`](crate::View). Undoes `view.delete`; emits `view_updated` (no-op when not deleted).
    #[serde(rename = "view.restore")]
    ViewRestore { view_id: ViewId },
    /// → [`Attachment`](crate::Attachment). `not_found` for an unknown id.
    #[serde(rename = "attachment.get")]
    AttachmentGet { id: AttachmentId },
    /// → [`TurnStarted`]. Asks the sent user message `node_id` again in its own window: a retry, or
    /// an edit with `prompt`. A new user node, a sibling with `content.resend_of`, stands in the
    /// message's place; the old attempt and everything after it leave the window's line
    /// (`node_updated` with `content.replaced`) but stay stored: `turn.restore` brings them back
    /// (ADR 0024). Same account, model, effort and attachments as the message, and the window's
    /// permission mode. Errors: `not_found`, `bad_request` (not a sent user message, empty prompt,
    /// a message from before the window's last `/clear`, or one after a replaced message), `busy`.
    #[serde(rename = "turn.resend")]
    TurnResend {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    /// → `Node`: attempt `node_id`, now standing in its message's place: undo of a retry or an edit
    /// with the old attempt, redo with the new one (ADR 0024). A turn running in that window is
    /// stopped first, as by `turn.cancel`; the answer comes when it is done, and is `null` if the
    /// attempt was deleted by then. Runs nothing. Emits
    /// `node_updated` for the attempt it replaces and for itself; no-op when it already stands.
    /// Errors: `not_found`, `bad_request` (not a sent user message, or one from before the window's
    /// last `/clear`), `busy` (the turn does not stop).
    #[serde(rename = "turn.restore")]
    TurnRestore { node_id: NodeId },
    /// → [`ContextUsage`](crate::ContextUsage): the newest snapshot of the window after assistant node
    /// `node_id`, taken when its turn ended or asked for since; `null` when it has none (its process
    /// was gone, the CLI did not answer, node older than the feature, or not an assistant node). `not_found` for an unknown node.
    #[serde(rename = "context.usage")]
    ContextUsage { node_id: NodeId },
    /// → as [`Self::ContextUsage`], at once, and asks the CLI again if that costs nothing: a new
    /// answer is stored and told by `context_usage`. No new answer is no error.
    #[serde(rename = "context.refresh")]
    ContextRefresh { node_id: NodeId },
    /// → `PlanTask[]`: the plan of the branch as it stood at `node_id` (the plan of the nearest
    /// ancestor-or-self that has one; `[]` when none). `not_found` for an unknown node.
    #[serde(rename = "plan.get")]
    PlanGet { node_id: NodeId },
    /// → `null`. Stops the running turn of the window `node_id` belongs to (kills the `claude`
    /// process group); its assistant node ends as Error "cancelled". The chat's other windows (its
    /// branches, or the chat of a branch) run on. Without `node_id`: every running turn (the old
    /// meaning, for clients that predate several chats). A window with no running turn is a no-op;
    /// `not_found` for an unknown node.
    #[serde(rename = "turn.cancel")]
    TurnCancel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<NodeId>,
    },
    /// → `PermissionRequest[]` still pending. Afterwards this connection receives the
    /// project's events. Replaces any earlier subscription on the same connection.
    #[serde(rename = "events.subscribe")]
    EventsSubscribe { project_id: ProjectId },
    /// → [`Inbox`](crate::Inbox): pending requests across every project, and the decided ones resolved at or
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
    /// → `AllowRule[]`: every always-allowed tool, any workspace, newest first.
    #[serde(rename = "allow_rule.list")]
    AllowRuleList {},
    /// → `null`. The tool asks again in that workspace. Soft: `allow_rule.restore` undoes it.
    /// Emits `allow_rules_updated`. `not_found` for an unknown or already removed rule.
    #[serde(rename = "allow_rule.delete")]
    AllowRuleDelete { rule_id: AllowRuleId },
    /// → `null`. Undoes `allow_rule.delete`: the rule comes back with its id and `created_at`,
    /// so at its old place in the list. A no-op when it is not removed, or when the tool was
    /// always-allowed again in that workspace meanwhile (that newer rule stays). Emits
    /// `allow_rules_updated` when it came back. `not_found` for an unknown rule.
    #[serde(rename = "allow_rule.restore")]
    AllowRuleRestore { rule_id: AllowRuleId },
    /// → [`FolderSettings`](crate::FolderSettings): what the workspace's folder brings along for the CLI
    /// `driver`, read from its files now, and the user's answer about it. `bad_request`: a CLI that is
    /// not asked about (only Claude and Antigravity are).
    #[serde(rename = "folder.get")]
    FolderGet {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Driver::is_claude")]
        driver: Driver,
    },
    /// → the same record. Whether Claude uses this folder's own settings, from the next start on;
    /// a later call changes the answer. `seen`: [`FolderSettings::seen`](crate::FolderSettings) of what
    /// the user was shown; a yes to files that changed meanwhile is not taken, and the record has no
    /// `claude`. Without `seen` it counts for the files of the last answer. Emits `folder_answered`.
    /// Each `driver` has an answer of its own. For Antigravity `claude` can only be `yes` (start all the
    /// same), else `bad_request`: it reads the files by itself and has no way to leave them out.
    #[serde(rename = "folder.answer")]
    FolderAnswer {
        project_id: ProjectId,
        #[serde(default, skip_serializing_if = "Driver::is_claude")]
        driver: Driver,
        claude: FolderChoice,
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
    /// → [`Account`](crate::Account): one more login of a CLI. `config_dir` (absolute) is the
    /// CLI's own settings folder for it: the user signs in there with the CLI itself. `bin`: a
    /// path or a name on `PATH`. `bad_request`: an unknown driver, an empty or too long name, a
    /// folder that is relative or has a `..`; `already_exists`: another account of that driver has
    /// the folder (without one: the CLI's default folder).
    #[serde(rename = "account.add")]
    AccountAdd {
        driver: Driver,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bin: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_dir: Option<String>,
    },
    /// → [`Account`](crate::Account). Sets what is given; `""` clears `bin` or `config_dir` (the
    /// default again). A running turn is not touched; the next one starts a new process. Another
    /// folder is another login: the account's limits are forgotten. Errors as `account.add`, and
    /// `not_found`.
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
    /// → `null`, at once: asks the CLI of this account for its models, if they are not known or may
    /// have changed; `accounts_updated` has them. Ask when a picker opens: it can start the CLI, but
    /// sends no message, so it costs nothing. A CLI that says its models only with a chat is not
    /// asked. `not_found`: account.
    #[serde(rename = "account.models")]
    AccountModels { account_id: AccountId },
    /// → `AccountUsage[]`: the last limits each account's CLI reported, by account id. An account
    /// that reported none is not in it.
    #[serde(rename = "usage.limits")]
    UsageLimits {},
    /// → as [`Self::UsageLimits`], at once, and asks the CLI of `account_id` (absent: of every
    /// account) what is used now, which costs nothing: `usage_updated` has the answer, or says that
    /// there was none. Limits younger than 30 s are not asked for again. `not_found`: account.
    #[serde(rename = "usage.refresh")]
    UsageRefresh {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// → [`CostReport`](crate::CostReport): aggregated per-turn `cost_usd` and recorded tokens
    /// over the last `days` (1–365, default 30) local calendar days using `tz_offset_min`
    /// (-840..=840, default 0 UTC). Archived canvases are included.
    #[serde(rename = "usage.cost")]
    UsageCost {
        #[serde(default = "default_cost_days")]
        days: u32,
        #[serde(default)]
        tz_offset_min: i32,
    },
    /// → `SlashCommand[]`: the slash commands and skills reported by the latest `system:init`
    /// (enriched by `commands_changed` when seen) of `node_id`'s chat on account `account_id`
    /// (absent: `node_id`'s own), since each login has its own commands. Empty before any process
    /// of that account has run for that chat. `not_found` for an unknown node or account.
    #[serde(rename = "chat.commands")]
    ChatCommands {
        node_id: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// → [`DaemonVersion`](crate::DaemonVersion). A client asks it first: a daemon older than the
    /// call answers `bad_request` (unknown method), which says the same as another `protocol`.
    #[serde(rename = "daemon.version")]
    DaemonVersion {},
    /// → `null`, then the daemon stops as on SIGTERM and its socket goes. `busy` while anything runs
    /// ([`Work`](crate::Work)), unless `force`: then it ends as when the daemon is killed.
    #[serde(rename = "daemon.stop")]
    DaemonStop {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    /// → `Agent[]`: every agent started in `node_id`'s chat, oldest first. `not_found` for an
    /// unknown node.
    #[serde(rename = "agent.list")]
    AgentList { node_id: NodeId },
    /// → `Node[]`: the agent's own chat in tree preorder, deleted branches left out. Mid-turn it
    /// has what the agent wrote so far; the node events carry the rest. `not_found` for an unknown
    /// agent.
    #[serde(rename = "agent.nodes")]
    AgentNodes { agent_id: AgentId },
    /// → [`Shell`](crate::Shell)`[]`: every command left running in the background in `node_id`'s
    /// chat, oldest first, ended ones too. `not_found` for an unknown node.
    #[serde(rename = "shell.list")]
    ShellList { node_id: NodeId },
    /// → [`Shell`](crate::Shell)`[]`: every one that runs, in any project, oldest first; also
    /// those whose chat or branch was deleted, which no other list has.
    #[serde(rename = "shell.running")]
    ShellRunning {},
    /// → [`ShellOutput`](crate::ShellOutput): what it wrote after byte `from` (0, or the `end` of the
    /// last answer). No event tells of output: ask while somebody looks. `not_found`.
    #[serde(rename = "shell.output")]
    ShellOutput {
        shell_id: ShellId,
        #[serde(default)]
        from: u64,
    },
    /// → `null` when it has ended; `shell_updated` comes first (`stopped`, or how it ended first).
    /// Nothing happens to one that is over. `not_found`; `internal`: it was not ended and may still
    /// run, the message says why.
    #[serde(rename = "shell.stop")]
    ShellStop { shell_id: ShellId },
    /// → [`Shell`](crate::Shell), `told` now. The user wants the model to know how it ended: a turn in
    /// its window whose user node nobody wrote (`content.shell_id`), at once, or when the running
    /// turn is over and no message of the user's comes first. Once per shell; `bad_request` for one
    /// that runs, was stopped or was told. If the turn can't start later, `told` goes back
    /// (`shell_updated`).
    #[serde(rename = "shell.tell")]
    ShellTell { shell_id: ShellId },
    /// → [`ChatDescribed`]. Runs a one-shot no-tools aside turn over `node_id`'s chat session to
    /// write a one-sentence description (at most 200 characters), stores it on the chat's root
    /// node with `described_by = agent` and emits `node_updated` when changed (ADR 0014).
    /// `node_id` may be any node in the chat (resolved to its root, including resends). Hidden
    /// from `aside.list`; costs are recorded like an aside's. `not_found` for an unknown or hidden
    /// node, `bad_request` when the chat has no finished session yet ("nothing to describe yet"),
    /// `busy` when already describing this chat, too many describes run, or the owner edited the
    /// description while `chat.describe` was running (leaving the owner's text intact), `internal`
    /// when the aside fails or returns an empty answer (leaving any existing description
    /// unchanged).
    #[serde(rename = "chat.describe")]
    ChatDescribe { node_id: NodeId },
    /// → [`ChatMode`]. Sets the permission mode for the chat or branch window `node_id` belongs
    /// to (ADR 0023). A new chat is in `auto`; a new branch keeps the mode of the chat window it
    /// is made from. No setting or turn option sets a mode. Changing it evicts any idle live
    /// process for that window so the next turn spawns with the new mode. Emits
    /// `chat_mode_updated` when changed. `not_found` for an unknown or hidden node.
    ///
    /// `bypass` holds for one CLI: that of `account_id`, the account the user is about to send to,
    /// or without it that of the window's last message. A turn on another CLI puts the window back
    /// in `auto`.
    #[serde(rename = "chat.set_mode")]
    ChatSetMode {
        node_id: NodeId,
        mode: PermissionMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<AccountId>,
    },
    /// → [`ChatMode`]. Returns the permission mode currently stored for the chat or branch window
    /// `node_id` belongs to (`auto` when never set). `not_found` for an unknown or
    /// hidden node.
    #[serde(rename = "chat.get_mode")]
    ChatGetMode { node_id: NodeId },
    /// → [`ChatCleared`]. Clears the chat or branch window `node_id` belongs to (ADR 0015):
    /// evicts any idle live process for that window, increments its `session_epoch`, records
    /// replaced sessions for 7-day retention cleanup, detaches visible branches hanging off the
    /// cleared epoch as standalone roots (`detached_from` = this window's head; a docked one is
    /// `off_canvas` from then on), resets the head's title and description, and makes the window's next turn start a fresh CLI session without
    /// `--resume`. Older messages stay in the DAG above the clear boundary and are never
    /// re-injected as context. Refused with `busy` while a turn runs in that window. Idempotent
    /// no-op (no event) when the current epoch has no messages yet. `not_found` for an unknown or
    /// hidden node.
    #[serde(rename = "chat.clear")]
    ChatClear { node_id: NodeId },
    /// → [`ProjectFiles`]. Lists workspace file paths (relative to the project's folder,
    /// `/`-separated, files only, `.gitignore`-aware, never listing `.git/` or following
    /// symlinks) matching `query`, sorted by match quality then path. `limit` defaults to 50
    /// (1–500; `bad_request` otherwise). `not_found` for an unknown project or when the project
    /// folder no longer exists on disk.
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

/// One workspace's change in `project.update_many`: what `project.update` sets, for one
/// workspace. Leaving a field out keeps its value.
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
    /// The window head node that owns this mode (the chat root, or the branch's head node).
    pub node_id: NodeId,
    #[serde(deserialize_with = "crate::records::mode_or_auto")]
    pub mode: PermissionMode,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatCleared {
    /// The window head node that was cleared (the chat root, or the branch's head node).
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
}

impl RpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
        }
    }
}

/// What kind of failure an [`RpcError`] is. On the wire: the snake_case name.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed or invalid params, an unknown method, or a request the method refuses.
    BadRequest,
    NotFound,
    /// That chat already runs a turn, or `global/max_concurrent_turns` turns run (ADR 0008).
    Busy,
    Internal,
    /// The Inbox stays first: it cannot be deleted or moved, and nothing moves before it.
    InboxLocked,
    /// Another collection already has that name, or another account that folder.
    AlreadyExists,
    /// The workspace's folder has files that the chat's CLI (Claude, Antigravity) takes settings from,
    /// and the user has not said whether to start with them: nothing was started or stored.
    /// `folder.get` and `folder.answer` with that `driver`, then send again.
    FolderQuestion,
    /// Another connection has stored that canvas since this one last read or stored it: nothing was
    /// stored. `canvas.get`, then the change again on top of it.
    Conflict,
    /// A code this build does not know (a newer daemon): a failure; show `message`.
    #[serde(other)]
    Unknown,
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn project_files_request_and_response_round_trip() {
        let minimal: Request = serde_json::from_value(json!({
            "id": 1,
            "method": "project.files",
            "params": {"project_id": 7}
        }))
        .unwrap();
        assert_eq!(
            minimal.call,
            Call::ProjectFiles {
                project_id: 7,
                query: String::new(),
                limit: None,
            }
        );
        assert_eq!(
            serde_json::to_value(&minimal).unwrap(),
            json!({"id": 1, "method": "project.files", "params": {"project_id": 7}})
        );

        let full = Request {
            id: 2,
            call: Call::ProjectFiles {
                project_id: 7,
                query: "input".into(),
                limit: Some(25),
            },
        };
        let encoded = encode(&full);
        assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), full);
        assert_eq!(
            serde_json::to_value(&full).unwrap(),
            json!({
                "id": 2,
                "method": "project.files",
                "params": {"project_id": 7, "query": "input", "limit": 25}
            })
        );

        let out = ProjectFiles {
            files: vec![
                "crates/clerse-ui/src/views/input.rs".into(),
                "docs/spec/PROTOCOL.md".into(),
            ],
            truncated: true,
        };
        let v = serde_json::to_value(&out).unwrap();
        assert_eq!(
            v,
            json!({
                "files": [
                    "crates/clerse-ui/src/views/input.rs",
                    "docs/spec/PROTOCOL.md"
                ],
                "truncated": true
            })
        );
        assert_eq!(serde_json::from_value::<ProjectFiles>(v).unwrap(), out);

        // `truncated` defaults to false if omitted by an older or hand-written payload.
        let bare: ProjectFiles = serde_json::from_value(json!({"files": ["a.rs"]})).unwrap();
        assert_eq!(
            bare,
            ProjectFiles {
                files: vec!["a.rs".into()],
                truncated: false,
            }
        );
    }

    #[test]
    fn chat_mode_rpc_and_event_round_trip() {
        for (wire, mode) in [
            ("auto", PermissionMode::Auto),
            ("bypass", PermissionMode::Bypass),
        ] {
            let req: Request = serde_json::from_value(json!({
                "id": 10,
                "method": "chat.set_mode",
                "params": {"node_id": 42, "mode": wire}
            }))
            .unwrap();
            let set = |account_id| Call::ChatSetMode {
                node_id: 42,
                mode,
                account_id,
            };
            assert_eq!(req.call, set(None));
            let encoded = encode(&req);
            assert!(!encoded.contains("account_id"), "{encoded}");
            assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), req);
            let params = json!({"node_id": 42, "mode": wire, "account_id": 4});
            let call = json!({"method": "chat.set_mode", "params": params});
            assert_eq!(serde_json::from_value::<Call>(call).unwrap(), set(Some(4)));

            let ev = Event::ChatModeUpdated { node_id: 42, mode };
            let ev_val: Value = serde_json::from_str(&encode(&ev)).unwrap();
            assert_eq!(
                ev_val,
                json!({"event": "chat_mode_updated", "node_id": 42, "mode": wire})
            );
            assert_eq!(serde_json::from_value::<Event>(ev_val).unwrap(), ev);
        }

        let get: Request = serde_json::from_value(json!({
            "id": 11,
            "method": "chat.get_mode",
            "params": {"node_id": 42}
        }))
        .unwrap();
        assert_eq!(get.call, Call::ChatGetMode { node_id: 42 });

        let resp = ChatMode {
            node_id: 42,
            mode: PermissionMode::Bypass,
        };
        let v = serde_json::to_value(&resp).unwrap();
        assert_eq!(v, json!({"node_id": 42, "mode": "bypass"}));
        assert_eq!(serde_json::from_value::<ChatMode>(v).unwrap(), resp);

        // Read from a newer daemon, an unknown mode is `auto`, never `bypass`; sent, it is refused.
        for unknown in ["ask", "bypassPermissions"] {
            let said = json!({"node_id": 42, "mode": unknown});
            let read: ChatMode = serde_json::from_value(said).unwrap();
            assert_eq!(read.mode, PermissionMode::Auto);
            let said = json!({"event": "chat_mode_updated", "node_id": 42, "mode": unknown});
            let mode = PermissionMode::Auto;
            assert_eq!(
                serde_json::from_value::<Event>(said).unwrap(),
                Event::ChatModeUpdated { node_id: 42, mode }
            );
        }
        for bad in ["ask", "plan", "bypassPermissions", "acceptEdits", "dontAsk"] {
            let err: Result<Request, _> = serde_json::from_value(json!({
                "id": 12,
                "method": "chat.set_mode",
                "params": {"node_id": 42, "mode": bad}
            }));
            assert!(err.is_err(), "{bad} must not parse");
        }
    }

    #[test]
    fn node_content_epoch_fields_default_and_round_trip() {
        let req: Request = serde_json::from_value(json!({
            "id": 20,
            "method": "chat.clear",
            "params": {"node_id": 42}
        }))
        .unwrap();
        assert_eq!(req.call, Call::ChatClear { node_id: 42 });
        let encoded = encode(&req);
        assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), req);

        let resp = ChatCleared {
            node_id: 42,
            session_epoch: 2,
        };
        let rv = serde_json::to_value(&resp).unwrap();
        assert_eq!(rv, json!({"node_id": 42, "session_epoch": 2}));
        assert_eq!(serde_json::from_value::<ChatCleared>(rv).unwrap(), resp);

        let ev = Event::ChatCleared {
            node_id: 42,
            session_epoch: 2,
        };
        let ev_val: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            ev_val,
            json!({"event": "chat_cleared", "node_id": 42, "session_epoch": 2})
        );
        assert_eq!(serde_json::from_value::<Event>(ev_val).unwrap(), ev);

        let empty = crate::NodeContent::default();
        let ev_empty = serde_json::to_value(&empty).unwrap();
        assert!(ev_empty.get("session_epoch").is_none());
        assert!(ev_empty.get("window_session_epoch").is_none());

        let old: crate::NodeContent = serde_json::from_str(r#"{"text":"hi"}"#).unwrap();
        assert_eq!(old.session_epoch, 0);
        assert_eq!(old.window_session_epoch, None);
        assert_eq!(old.detached_from, None);
        assert!(ev_empty.get("detached_from").is_none());

        let cleared = crate::NodeContent {
            text: "hi".into(),
            session_epoch: 1,
            window_session_epoch: Some(2),
            detached_from: Some(7),
            ..Default::default()
        };
        let cv = serde_json::to_value(&cleared).unwrap();
        assert_eq!(cv["session_epoch"], 1);
        assert_eq!(cv["window_session_epoch"], 2);
        assert_eq!(cv["detached_from"], 7);
        assert_eq!(
            serde_json::from_value::<crate::NodeContent>(cv).unwrap(),
            cleared
        );
    }

    #[test]
    fn reply_update_and_node_content_display_fields_round_trip() {
        let req: Request = serde_json::from_value(json!({
            "id": 30,
            "method": "reply.update",
            "params": {"node_id": 7, "hidden": true, "display_text": "edited"}
        }))
        .unwrap();
        assert_eq!(
            req.call,
            Call::ReplyUpdate {
                node_id: 7,
                hidden: Some(true),
                display_text: Some("edited".into()),
            }
        );
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

        let minimal: Request = serde_json::from_value(json!({
            "id": 31,
            "method": "reply.update",
            "params": {"node_id": 7, "hidden": false}
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_value(&minimal).unwrap(),
            json!({"id": 31, "method": "reply.update", "params": {"node_id": 7, "hidden": false}})
        );

        let old: crate::NodeContent = serde_json::from_str(r#"{"text":"original"}"#).unwrap();
        assert!(!old.hidden);
        assert_eq!(old.display_text, None);
        let v_old = serde_json::to_value(&old).unwrap();
        assert!(v_old.get("hidden").is_none());
        assert!(v_old.get("display_text").is_none());

        let edited = crate::NodeContent {
            text: "original".into(),
            hidden: true,
            display_text: Some("shortened".into()),
            ..Default::default()
        };
        let v = serde_json::to_value(&edited).unwrap();
        assert_eq!(v["hidden"], true);
        assert_eq!(v["display_text"], "shortened");
        assert_eq!(
            serde_json::from_value::<crate::NodeContent>(v).unwrap(),
            edited
        );
    }

    #[test]
    fn branch_dock_and_node_content_docked_round_trip() {
        let req: Request = serde_json::from_value(json!({
            "id": 32,
            "method": "branch.dock",
            "params": {"node_id": 12, "docked": true}
        }))
        .unwrap();
        assert_eq!(
            req.call,
            Call::BranchDock {
                node_id: 12,
                docked: true,
            }
        );
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

        let old: crate::NodeContent = serde_json::from_str(r#"{"text":"hi"}"#).unwrap();
        assert!(!old.docked);
        assert!(serde_json::to_value(&old).unwrap().get("docked").is_none());

        let docked = crate::NodeContent {
            text: "hi".into(),
            docked: true,
            ..Default::default()
        };
        let v = serde_json::to_value(&docked).unwrap();
        assert_eq!(v["docked"], true);
        assert_eq!(
            serde_json::from_value::<crate::NodeContent>(v).unwrap(),
            docked
        );
    }

    #[test]
    fn turn_restore_and_a_branch_beside_a_message_round_trip() {
        let req: Request = serde_json::from_value(json!({
            "id": 33,
            "method": "turn.restore",
            "params": {"node_id": 15}
        }))
        .unwrap();
        assert_eq!(req.call, Call::TurnRestore { node_id: 15 });
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
        let req: Request = serde_json::from_value(json!({
            "id": 34,
            "method": "branch.create",
            "params": {"project_id": 1, "message_id": 15, "account_id": 2, "model": "opus",
                "effort": "high"}
        }))
        .unwrap();
        assert_eq!(
            req.call,
            Call::BranchCreate {
                project_id: 1,
                parent_id: None,
                message_id: Some(15),
                options: crate::TurnOptions {
                    account_id: Some(2),
                    model: Some("opus".into()),
                    effort: Some("high".into()),
                },
            }
        );
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
    }
}
