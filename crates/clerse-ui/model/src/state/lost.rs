//! What the user did while the connection broke, or without a daemon (ADR 0036). A value that was
//! set ([`sets`]) shows at once and goes out again. Anything else ([`Model::once`]) is asked
//! about (`client/again.rs`), or the next list tells whether it was done.

use super::*;
use crate::chat::agents::AgentTalk;
use crate::hub::live::AgentSetting;
use crate::state::copy_cards::copy_shown_in;
use clerse_protocol::{Author, CollectionId, ItemState, NodeContent};
use serde::{Deserialize, Serialize};
use serde_json::json;

const WAITS: &str = "not connected — it goes out when the daemon is back";

/// None that lets a CLI do more may stand here.
const SETTINGS: [&str; 2] = ["permission_timeout_secs", "model"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Of {
    Chat(NodeId, ChatField),
    Canvas(ProjectId, CanvasField),
    Setting(String),
    Account(AccountId),
    Collection(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatField {
    Name,
    TabNamed,
    Collection,
    State,
    OffCanvas,
    Docked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasField {
    Collection,
    State,
}

#[derive(Debug, Clone)]
pub(super) struct Again {
    of: Of,
    value: Value,
    theirs: Value,
    known: Vec<Value>,
    waits: bool,
    entry: Option<u64>,
}

#[derive(Debug, Clone)]
pub(super) struct LostClick {
    call: Call,
    what: &'static str,
    told_by: Option<Call>,
    arrived: bool,
    adding: Option<menu_live::Adding>,
}

fn name(text: &str, by: Author) -> Value {
    match text.trim() {
        "" => json!([null, null]),
        t => json!([t, by]),
    }
}

pub(crate) fn sets_a_value(call: &Call) -> bool {
    !sets(call).is_empty()
}

fn sets(call: &Call) -> Vec<(Of, Value)> {
    let canvas = |id, to: &Option<CollectionId>, state: &Option<ItemState>| {
        let to = to.map(|c| (Of::Canvas(id, CanvasField::Collection), json!(c)));
        let state = state.map(|s| (Of::Canvas(id, CanvasField::State), json!(s)));
        to.into_iter().chain(state).collect::<Vec<_>>()
    };
    match call {
        Call::ChatUpdate {
            node_id,
            title,
            tab_named,
            description: None,
            by,
            collection,
            state,
        } => {
            let of = |f| Of::Chat(*node_id, f);
            let filed = collection.as_deref().map(str::trim);
            [
                title.as_ref().map(|t| (of(ChatField::Name), name(t, *by))),
                tab_named.map(|t| (of(ChatField::TabNamed), json!(t))),
                filed.map(|c| {
                    let c = Some(c).filter(|c| !c.is_empty());
                    (of(ChatField::Collection), json!(c))
                }),
                state.map(|s| (of(ChatField::State), json!(s))),
            ]
            .into_iter()
            .flatten()
            .collect()
        }
        Call::ChatCanvas {
            node_id,
            off_canvas,
        } => vec![(Of::Chat(*node_id, ChatField::OffCanvas), json!(off_canvas))],
        Call::BranchDock { node_id, docked } => {
            vec![(Of::Chat(*node_id, ChatField::Docked), json!(docked))]
        }
        Call::ProjectUpdate {
            project_id,
            collection_id,
            state,
            ..
        } => canvas(*project_id, collection_id, state),
        Call::ProjectUpdateMany { updates } => (updates.iter())
            .flat_map(|u| canvas(u.project_id, &u.collection_id, &u.state))
            .collect(),
        Call::SettingsSet { scope, key, value }
            if scope == "global" && SETTINGS.contains(&key.as_str()) =>
        {
            vec![(Of::Setting(key.clone()), value.clone())]
        }
        Call::AccountUpdate {
            account_id,
            name: Some(name),
            bin: None,
            config_dir: None,
        } => vec![(Of::Account(*account_id), json!(name.trim()))],
        Call::CollectionAdd { name } => vec![(Of::Collection(name.trim().into()), json!(true))],
        _ => vec![],
    }
}

fn calls(of: &Of, value: &Value) -> Vec<Call> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    match of {
        Of::Chat(node_id, ChatField::OffCanvas) => vec![Call::ChatCanvas {
            node_id: *node_id,
            off_canvas: value == &json!(true),
        }],
        Of::Chat(node_id, ChatField::Docked) => vec![Call::BranchDock {
            node_id: *node_id,
            docked: value == &json!(true),
        }],
        Of::Chat(node_id, field) => {
            let update = |title, by| Call::ChatUpdate {
                node_id: *node_id,
                title,
                tab_named: value.as_bool().filter(|_| *field == ChatField::TabNamed),
                description: None,
                by,
                collection: (*field == ChatField::Collection).then(|| text(value)),
                state: parse(value.clone()).filter(|_| *field == ChatField::State),
            };
            if *field != ChatField::Name {
                return vec![update(None, Author::Owner)];
            }
            let title = Some(text(&value[0]));
            match parse(value[1].clone()) {
                Some(Author::Agent) => vec![
                    update(Some(String::new()), Author::Owner),
                    update(title, Author::Agent),
                ],
                _ => vec![update(title, Author::Owner)],
            }
        }
        Of::Canvas(project_id, field) => vec![Call::ProjectUpdate {
            project_id: *project_id,
            collection_id: value.as_i64().filter(|_| *field == CanvasField::Collection),
            state: parse(value.clone()).filter(|_| *field == CanvasField::State),
            rules_go: None,
        }],
        Of::Setting(key) => vec![Call::SettingsSet {
            scope: "global".into(),
            key: key.clone(),
            value: value.clone(),
        }],
        Of::Account(id) => vec![Call::AccountUpdate {
            account_id: *id,
            name: Some(text(value)),
            bin: None,
            config_dir: None,
        }],
        Of::Collection(name) => vec![Call::CollectionAdd { name: name.clone() }],
    }
}

impl ChatField {
    fn put(self, c: &mut NodeContent, value: &Value) {
        let yes = value == &json!(true);
        match self {
            ChatField::Name => {
                c.title = parse(value[0].clone());
                c.title_by = parse(value[1].clone());
            }
            ChatField::TabNamed => c.tab_named = yes,
            ChatField::Collection => c.collection = parse(value.clone()),
            ChatField::State => c.state = parse(value.clone()).unwrap_or(c.state),
            ChatField::OffCanvas => c.off_canvas = yes,
            ChatField::Docked => c.docked = yes,
        }
    }
}

impl Of {
    fn word(&self) -> &'static str {
        match self {
            Of::Chat(_, ChatField::Name) => "the name of a chat",
            Of::Chat(..) => "a chat",
            Of::Canvas(..) => "a canvas",
            Of::Setting(_) => "a setting",
            Of::Account(_) => "the name of an account",
            Of::Collection(_) => "a collection",
        }
    }

    fn typed<'a>(&'a self, value: &'a Value) -> Option<&'a str> {
        match self {
            Of::Chat(_, ChatField::Name) if value[1] == json!(Author::Owner) => value[0].as_str(),
            Of::Account(_) => value.as_str(),
            Of::Collection(name) => Some(name),
            _ => None,
        }
    }
}

impl Again {
    fn knew(&self, theirs: &Value) -> bool {
        self.known.contains(theirs)
            || match self.of {
                Of::Chat(_, ChatField::Name) => theirs[1] == json!(Author::Agent),
                Of::Setting(_) => self.known.contains(&Value::Null),
                _ => false,
            }
    }
}

impl Model {
    fn now(&self, of: &Of) -> Option<Value> {
        Some(match of {
            Of::Chat(id, field) => {
                let c = &self.any_node(*id)?.content;
                match field {
                    ChatField::Name => name(
                        c.title.as_deref().unwrap_or_default(),
                        c.title_by.unwrap_or(Author::Owner),
                    ),
                    ChatField::TabNamed => json!(c.tab_named),
                    ChatField::Collection => json!(c.collection),
                    ChatField::State => json!(c.state),
                    ChatField::OffCanvas => json!(c.off_canvas),
                    ChatField::Docked => json!(c.docked),
                }
            }
            Of::Canvas(id, field) => {
                let p = self.projects.iter().find(|p| p.id == *id)?;
                match field {
                    CanvasField::Collection => json!(p.collection_id),
                    CanvasField::State => json!(p.state),
                }
            }
            Of::Setting(key) if key == MENU_SETTINGS[0] => json!(self.timeout_secs),
            Of::Setting(_) => json!(self.model_name),
            Of::Account(id) => json!(self.accounts.iter().find(|a| a.id == *id)?.name),
            Of::Collection(name) => json!(self.collections.iter().any(|c| c.name == *name)),
        })
    }

    fn put(&mut self, of: &Of, value: &Value) {
        match of {
            Of::Chat(id, field) => {
                let others = self.menu_nodes.values_mut().flatten();
                let Some(n) = (self.nodes.iter_mut().chain(others)).find(|n| n.id == *id) else {
                    return;
                };
                field.put(&mut n.content, value);
            }
            Of::Canvas(id, field) => {
                let Some(p) = self.projects.iter_mut().find(|p| p.id == *id) else {
                    return;
                };
                match field {
                    CanvasField::Collection => {
                        p.collection_id = value.as_i64().unwrap_or(p.collection_id);
                    }
                    CanvasField::State => p.state = parse(value.clone()).unwrap_or(p.state),
                }
            }
            Of::Setting(key) if key == MENU_SETTINGS[0] => self.timeout_secs = value.as_u64(),
            Of::Setting(_) => self.model_name = value.as_str().map(str::to_string),
            Of::Account(id) => {
                if let Some(a) = self.accounts.iter_mut().find(|a| a.id == *id) {
                    a.name = value.as_str().unwrap_or_default().into();
                }
            }
            Of::Collection(_) => {}
        }
    }

    fn sets_known(&self, call: &Call) -> bool {
        let sets = sets(call);
        !sets.is_empty() && sets.iter().all(|(of, _)| self.now(of).is_some())
    }

    pub(super) fn goes_again(&self, call: &Call, entry: Option<u64>) -> bool {
        self.sets_known(call)
            && (entry.and_then(|id| self.undo.entry(id)))
                .is_none_or(|e| e.only_calls(|c| !sets(c).is_empty()))
    }

    pub(crate) fn goes_out_anew(&self, req: u64, call: &Call) -> bool {
        self.goes_again(call, self.undo.entry_of(req))
            || self.is_for_a_docked_turn(call)
            || self.start_call().as_ref() == Some(call)
            || match call {
                Call::ChatUpdate {
                    description: Some(_),
                    ..
                } => true,
                Call::CanvasSet { project_id, .. } => Some(*project_id) == self.project,
                Call::ViewUpdate {
                    view_id,
                    item: Some(_),
                    ..
                } => self.unsaved.contains_key(view_id),
                _ => false,
            }
    }

    pub(crate) fn holds_words(&self, call: &Call) -> bool {
        match call {
            Call::BranchCreate { .. } => self.first_message.is_some() || self.sets_time_in_first(),
            Call::ViewCreate { .. } => self.is_other_text(call),
            _ => false,
        }
    }

    pub(super) fn waits_for_daemon(&self, call: &Call) -> bool {
        use ChatField::{Docked, OffCanvas};
        let moves = |(of, _): &(Of, Value)| matches!(of, Of::Chat(_, OffCanvas | Docked));
        self.sets_known(call) && !sets(call).iter().any(moves)
    }

    pub(super) fn set_again(&mut self, call: &Call, entry: Option<u64>) {
        if let Call::ProjectUpdateMany { .. } = call {
            menu_live::update_answered(&mut self.menu, call);
        }
        for (of, value) in sets(call) {
            let Some(now) = self.now(&of) else { continue };
            if let Some(a) = self.again.iter_mut().find(|a| a.of == of) {
                a.newer(value.clone());
                a.waits = true;
                a.entry = entry.or(a.entry);
            } else if now != value {
                self.again.push(Again {
                    of: of.clone(),
                    value: value.clone(),
                    known: vec![now.clone()],
                    theirs: now,
                    waits: true,
                    entry,
                });
            }
            self.put(&of, &value);
        }
    }

    pub(super) fn sending(&mut self, calls: &[Call]) {
        if self.again.is_empty() {
            return;
        }
        for (of, value) in calls.iter().flat_map(sets) {
            if let Some(a) = self.again.iter_mut().find(|a| a.of == of) {
                a.newer(value.clone());
                a.waits = false;
                self.put(&of, &value);
            }
        }
    }

    pub(super) fn heard_of(&mut self, which: impl Fn(&Of) -> bool) {
        if self.again.is_empty() {
            return;
        }
        for mut a in std::mem::take(&mut self.again) {
            let theirs = which(&a.of).then(|| self.now(&a.of)).flatten();
            let Some(theirs) = theirs else {
                self.again.push(a);
                continue;
            };
            if theirs == a.value {
                continue;
            }
            if !a.knew(&theirs) {
                if let Some(id) = a.entry {
                    self.undo.drop_entry(id);
                }
                let not = a.of.typed(&a.value).map(|t| format!(", not {t}"));
                self.notice(format!(
                    "{} was changed in another window too: that stays{}",
                    a.of.word(),
                    not.unwrap_or_default()
                ));
                continue;
            }
            a.theirs = theirs;
            self.put(&a.of, &a.value);
            if std::mem::take(&mut a.waits) {
                self.view_calls.extend(calls(&a.of, &a.value));
            }
            self.again.push(a);
        }
    }

    pub(super) fn as_last_heard(&self, nodes: &[Node]) -> Vec<Node> {
        let mut nodes = nodes.to_vec();
        for a in &self.again {
            if let Of::Chat(id, field) = &a.of
                && let Some(n) = nodes.iter_mut().find(|n| n.id == *id)
            {
                field.put(&mut n.content, &a.theirs);
            }
        }
        nodes
    }

    pub(super) fn show_theirs(&mut self, which: impl Fn(&Of) -> bool) {
        let all: Vec<_> = (self.again.iter().filter(|a| which(&a.of)))
            .map(|a| (a.of.clone(), a.theirs.clone()))
            .collect();
        for (of, theirs) in all {
            self.put(&of, &theirs);
        }
    }

    pub(super) fn forget_names(&mut self, gone: &erase::Parts) {
        (self.again).retain(|a| !matches!(&a.of, Of::Chat(id, _) if gone.has(*id)));
    }

    pub(crate) fn forgets_values_set(&mut self) {
        for entry in self.again.drain(..).filter_map(|a| a.entry) {
            self.undo.drop_entry(entry);
        }
    }

    pub(super) fn set_answered(&mut self, call: &Call) {
        if !self.again.is_empty() {
            let done = sets(call);
            (self.again).retain(|a| a.waits || !done.contains(&(a.of.clone(), a.value.clone())));
        }
    }

    pub(super) fn set_refused(&mut self, call: &Call) {
        if self.again.is_empty() {
            return;
        }
        for set in sets(call) {
            let its = |a: &Again| !a.waits && a.of == set.0 && a.value == set.1;
            if let Some(i) = self.again.iter().position(its) {
                let a = self.again.remove(i);
                self.put(&a.of, &a.theirs);
                if let Some(id) = a.entry {
                    self.undo.drop_entry(id);
                }
            }
        }
    }

    pub fn names_unsaved<'a>(
        &self,
        wire: impl Iterator<Item = (u64, &'a Call)>,
    ) -> Vec<(Of, Value, Vec<Value>)> {
        let mut wire: Vec<_> = wire.collect();
        wire.sort_by_key(|(request, _)| *request);
        let mut out: Vec<(Of, Value, Vec<Value>)> = vec![];
        for (of, value) in wire.into_iter().flat_map(|(_, call)| sets(call)) {
            if self.again.iter().any(|a| a.of == of) {
                continue;
            }
            if let Some((_, last, known)) = out.iter_mut().find(|o| o.0 == of) {
                known.push(std::mem::replace(last, value));
            } else if let Some(now) = self.now(&of) {
                out.push((of, value, vec![now]));
            }
        }
        let again = (self.again.iter()).map(|a| (a.of.clone(), a.value.clone(), a.known.clone()));
        let all: Vec<_> = again.chain(out).collect();
        let typed: Vec<bool> = (all.iter())
            .map(|(of, value, _)| match of {
                Of::Chat(id, ChatField::TabNamed) => {
                    let name = Of::Chat(*id, ChatField::Name);
                    (all.iter()).any(|(of, value, _)| *of == name && of.typed(value).is_some())
                }
                _ => of.typed(value).is_some(),
            })
            .collect();
        let typed = all.into_iter().zip(typed).filter(|(_, typed)| *typed);
        typed.map(|(name, _)| name).collect()
    }

    pub fn name_again(&mut self, of: Of, value: Value, known: Vec<Value>) -> Vec<Call> {
        if self.again.iter().any(|a| a.of == of) {
            return vec![];
        }
        self.again.push(Again {
            theirs: self.now(&of).unwrap_or_default(),
            of: of.clone(),
            value,
            known,
            waits: true,
            entry: None,
        });
        match of {
            Of::Account(_) => vec![Call::AccountList {}],
            Of::Collection(_) => vec![Call::CollectionList {}],
            _ => {
                self.heard_of(|o| *o == of);
                std::mem::take(&mut self.view_calls)
            }
        }
    }

    fn once(&self, call: &Call) -> Option<&'static str> {
        let own = |id| self.unsaved.contains_key(id);
        if self.is_for_a_docked_turn(call) {
            return None;
        }
        Some(match call {
            Call::ProjectList {}
            | Call::CollectionList {}
            | Call::NodeList { .. }
            | Call::ChatNodes { .. }
            | Call::AsideList { .. }
            | Call::CanvasGet { .. }
            | Call::CanvasChats { .. }
            | Call::RepoList { .. }
            | Call::MessageInbox { .. }
            | Call::MessageWaiting {}
            | Call::MessageSent { .. }
            | Call::ScheduleList {}
            | Call::ViewList { .. }
            | Call::AttachmentGet { .. }
            | Call::ContextUsage { .. }
            | Call::ContextRefresh { .. }
            | Call::PlanGet { .. }
            | Call::EventsSubscribe { .. }
            | Call::InboxList { .. }
            | Call::InboxListSaved { .. }
            | Call::AllowRuleList {}
            | Call::FolderGet { .. }
            | Call::FolderList {}
            | Call::SettingsGet { .. }
            | Call::AccountList {}
            | Call::AccountModels { .. }
            | Call::UsageLimits {}
            | Call::UsageRefresh { .. }
            | Call::UsageCost { .. }
            | Call::ChatCommands { .. }
            | Call::DaemonVersion { .. }
            | Call::AgentList { .. }
            | Call::AgentNodes { .. }
            | Call::AgentWaiting {}
            | Call::ShellList { .. }
            | Call::ShellRunning {}
            | Call::ShellOutput { .. }
            | Call::ToolOutput { .. }
            | Call::ChatGetMode { .. }
            | Call::ChatGetRemoteControl { .. }
            | Call::ProjectFiles { .. }
            | Call::CopyList { .. }
            | Call::CopyDiff { .. }
            | Call::SessionList { .. }
            | Call::SessionLine { .. }
            | Call::SessionElsewhere { .. }
            | Call::EventsResume { .. }
            | Call::PictureRead { .. }
            | Call::DirList { .. }
            | Call::FileRead { .. }
            | Call::UploadBegin { .. }
            | Call::UploadPiece { .. }
            | Call::UploadDrop { .. }
            | Call::WipeList {} => return None,
            Call::TurnSend { .. }
            | Call::TurnResend { .. }
            | Call::AsideAsk { .. }
            | Call::ChatUpdate {
                description: Some(_),
                ..
            }
            | Call::AccountAdd { .. }
            | Call::DaemonStop { .. } => return None,
            Call::TerminalList { .. }
            | Call::TerminalOpen { .. }
            | Call::TerminalStart { .. }
            | Call::TerminalRename { .. }
            | Call::TerminalClose { .. }
            | Call::TerminalRead { .. }
            | Call::TerminalWrite { .. }
            | Call::TerminalResize { .. } => return None,
            Call::BranchCreate { .. }
                if self.first_message.is_some() || self.sets_time_in_first() =>
            {
                return None;
            }
            Call::ReplyUpdate {
                node_id,
                display_text: Some(text),
                ..
            } if (self.shown_edits_out.iter()).any(|(n, t)| n == node_id && t == text) => {
                return None;
            }
            Call::ViewUpdate {
                view_id,
                item: Some(_),
                ..
            } if own(view_id) => return None,
            Call::ViewCreate { .. } if self.is_other_text(call) => return None,
            Call::CanvasSet { project_id, .. } if Some(*project_id) == self.project => return None,
            Call::ChatUpdate { .. } => "rename a chat",
            Call::ChatCanvas { .. } => "close or open a chat",
            Call::BranchDock { .. } => "minimise or open a branch",
            Call::CanvasShow { .. } => "put a chat on a canvas",
            Call::CanvasPin { .. } => "pin a chat",
            Call::RepoAdd { .. } => "add a folder",
            Call::RepoRemove { .. } => "remove a folder",
            Call::CopyMerge { .. } => "merge a copy",
            Call::FileSave { .. } => "save a file",
            Call::MessagePost { .. } => "keep a message for later",
            Call::MessageDelete { .. } => "remove a waiting message",
            Call::MessageGoOn { .. } => "go on with the waiting messages",
            Call::MessageReceive { .. } => "let other chats write here or not",
            Call::ScheduleAdd { .. } => "set a message with a time",
            Call::ScheduleChange { .. } => "change a message with a time",
            Call::ScheduleDelete { .. } => "remove a message with a time",
            Call::ScheduleSend { .. } => "send a message with a time",
            Call::ProjectUpdate { .. } | Call::ProjectUpdateMany { .. } => "change a canvas",
            Call::CollectionAdd { .. } => "new collection",
            Call::AccountUpdate { .. } => "change an account",
            Call::SettingsSet { .. } => "change a setting",
            Call::PermissionRespond { .. } => "your answer",
            Call::ChatSetMode { .. } => "the permission mode",
            Call::ChatRemoteControl { .. } => "remote control",
            Call::AllowRuleDelete { .. } => "remove an allowed tool",
            Call::AllowRuleRestore { .. } => "allow a tool again",
            Call::FolderAnswer { .. } => "your answer about the folder",
            Call::TurnCancel { .. } => "stop",
            Call::TurnRestore { .. } => "bring back a message",
            Call::ChatClear { .. } => "/clear",
            Call::ChatWipe { now: true, .. } => "erase a chat",
            Call::ChatWipe { .. } => "wipe a chat",
            Call::SessionOpen { .. } => "open a Claude Code session",
            Call::ChatUnwipe { .. } => "bring back a wiped chat",
            Call::ChatDescribe { .. } => "write a description",
            Call::ReplyUpdate { .. } => "change what a reply shows",
            Call::BranchCreate { .. } => "new branch",
            Call::NodeDelete { .. } => "delete a branch",
            Call::NodeRestore { .. } => "bring back a branch",
            Call::AsideCancel { .. } => "stop a btw",
            Call::AsideDelete { .. } => "delete a btw",
            Call::AsideRestore { .. } => "bring back a btw",
            Call::AsideBranch { .. } => "make a branch of a btw",
            Call::CanvasSet { .. } => "move a window",
            Call::ViewCreate { .. } => "new View",
            Call::ViewUpdate { .. } => "change a View",
            Call::ViewDelete { .. } => "delete a View",
            Call::ViewRestore { .. } => "bring back a View",
            Call::InboxSave { .. } => "save a prompt for later",
            Call::InboxUpdate { .. } => "change a saved prompt",
            Call::InboxMove { .. } => "move a saved prompt",
            Call::InboxDelete { .. } => "remove a saved prompt",
            Call::InboxRestore { .. } => "bring back a saved prompt",
            Call::InboxSend { .. } => "send a saved prompt",
            Call::ProjectAdd { .. } | Call::ProjectCreate { .. } => "add a canvas",
            Call::CollectionMove { .. } => "move a collection",
            Call::CollectionDelete { .. } => "delete a collection",
            Call::CollectionRestore { .. } => "bring back a collection",
            Call::ShellStop { .. } => "stop a shell",
            Call::ShellTell { .. } => "tell how a shell ended",
        })
    }

    fn told_by(&self, call: &Call) -> Option<Call> {
        let nodes_of = |id: &NodeId| {
            let project_id = self.any_node(*id).map(|n| n.project_id).or(self.project)?;
            Some(Call::NodeList { project_id })
        };
        let open = self.project;
        match Listed::after(call) {
            Some((Listed::Node(id), _)) => return nodes_of(&id),
            Some((Listed::Collection(_), _)) => return Some(Call::CollectionList {}),
            Some((thing, _)) => return open.map(|p| thing.list(p)),
            None => {}
        }
        match call {
            Call::TurnRestore { node_id }
            | Call::ReplyUpdate { node_id, .. }
            | Call::TurnCancel {
                node_id: Some(node_id),
            } => nodes_of(node_id),
            Call::ViewCreate { .. } | Call::ViewUpdate { .. } => {
                open.map(|project_id| Call::ViewList { project_id })
            }
            Call::AsideCancel { .. } | Call::AsideBranch { .. } => {
                open.map(|project_id| Call::AsideList { project_id })
            }
            Call::PermissionRespond { .. } => {
                open.map(|project_id| Call::EventsSubscribe { project_id })
            }
            Call::CollectionMove { .. } => Some(Call::CollectionList {}),
            Call::ScheduleAdd { .. }
            | Call::ScheduleChange { .. }
            | Call::ScheduleDelete { .. }
            | Call::ScheduleSend { .. } => Some(Call::ScheduleList {}),
            Call::ChatWipe { now: false, .. } | Call::ChatUnwipe { .. } => Some(Call::WipeList {}),
            Call::AllowRuleDelete { .. } | Call::AllowRuleRestore { .. } => {
                Some(Call::AllowRuleList {})
            }
            Call::FolderAnswer { .. } => Some(Call::FolderList {}),
            Call::ProjectAdd { .. } | Call::ProjectCreate { .. } => Some(Call::ProjectList {}),
            Call::SettingsSet { scope, key, .. }
                if [ON_TIMEOUT, QUESTIONS_WAIT, FIGURES, AGENT_TALK].contains(&&**key)
                    || AgentSetting::is_key(key) =>
            {
                Some(Call::SettingsGet {
                    scope: scope.clone(),
                    key: key.clone(),
                })
            }
            _ => None,
        }
    }

    pub(super) fn lists_that_tell(&self, call: &Call) -> Vec<Call> {
        let list = |of: Of| match of {
            Of::Chat(id, _) => Some(Call::NodeList {
                project_id: self.any_node(id)?.project_id,
            }),
            Of::Setting(key) => Some(Call::SettingsGet {
                scope: "global".into(),
                key,
            }),
            Of::Collection(_) => Some(Call::CollectionList {}),
            Of::Account(_) => Some(Call::AccountList {}),
            Of::Canvas(..) => Some(Call::ProjectList {}),
        };
        let mut lists: Vec<_> = sets(call)
            .into_iter()
            .filter_map(|(of, _)| list(of))
            .collect();
        lists.dedup();
        if lists.is_empty() {
            lists.push(self.told_by(call).unwrap_or(Call::ProjectList {}));
        }
        lists
    }

    pub(crate) fn asked_in(&self, call: &Call) -> Option<&PermissionRequest> {
        let Call::PermissionRespond { request_id, .. } = call else {
            return None;
        };
        (self.permissions.iter()).find(|p| p.request_id == *request_id)
    }

    pub(crate) fn answer_is_not_lost(&mut self, answer: &Call) {
        self.lost_clicks.retain(|lost| lost.call != *answer);
    }

    pub(crate) fn reply_to_stop(&self, call: &Call) -> Option<NodeId> {
        let Call::TurnCancel { node_id: Some(id) } = call else {
            return None;
        };
        let reply = self.any_node(self.own_line(*id)?.tip)?;
        (reply.status == NodeStatus::Streaming).then_some(reply.id)
    }

    pub(crate) fn reply_runs(&self, reply: NodeId) -> Option<bool> {
        let node = self.any_node(reply);
        let project_id = node.map(|n| n.project_id).or(self.project)?;
        (self.listed.contains(&Call::NodeList { project_id }))
            .then(|| node.is_some_and(|n| n.status == NodeStatus::Streaming))
    }

    pub(super) fn holds(&self, thing: Listed) -> bool {
        match thing {
            Listed::Node(id) => self.any_node(id).is_some(),
            Listed::View(id) => self.views.iter().any(|v| v.id == id),
            Listed::Aside(id) => self.asides.iter().any(|a| a.id == id),
            Listed::Collection(id) => self.collections.iter().any(|c| c.id == id),
        }
    }

    fn was_done(&self, lost: &LostClick) -> bool {
        let call = &lost.call;
        if let Some((thing, after)) = Listed::after(call) {
            return self.holds(thing) == after;
        }
        let view = |id: &clerse_protocol::ViewId| self.views.iter().find(|v| v.id == *id);
        let aside = |id: &AsideId| self.asides.iter().find(|a| a.id == *id);
        let at = |id: &CollectionId| self.collections.iter().position(|c| c.id == *id);
        let rule = |id| self.allow_rules.iter().any(|r| r.id == id);
        match call {
            Call::TurnRestore { node_id } => {
                (self.any_node(*node_id)).is_none_or(|n| !n.content.replaced)
            }
            Call::ReplyUpdate {
                node_id,
                hidden,
                display_text,
            } => (self.any_node(*node_id)).is_none_or(|n| {
                let c = &n.content;
                let text = c.display_text.as_deref().unwrap_or_default();
                hidden.is_none_or(|h| h == c.hidden)
                    && display_text.as_ref().is_none_or(|t| t == text)
            }),
            Call::TurnCancel {
                node_id: Some(node_id),
            } => {
                let tip = self.own_line(*node_id).and_then(|l| self.any_node(l.tip));
                tip.is_none_or(|n| n.status != NodeStatus::Streaming)
            }
            Call::ViewCreate { node_id, item, .. } => {
                let one_per_chat = copy_shown_in(item).is_some();
                let is_it = |v: &clerse_protocol::View| {
                    v.item == *item && (!one_per_chat || v.node_id == *node_id)
                };
                self.views.iter().any(is_it)
            }
            Call::ViewUpdate {
                view_id,
                state,
                item,
                linked_id,
                unlink,
                place,
                tile,
                seen: _,
            } => view(view_id).is_none_or(|v| {
                state.is_none_or(|s| s == v.state)
                    && item.as_ref().is_none_or(|i| *i == v.item)
                    && linked_id.is_none_or(|l| Some(l) == v.linked_id)
                    && !(*unlink && v.linked_id.is_some())
                    && place.is_none_or(|p| Some(p) == v.place)
                    && !(*tile && v.place.is_some())
            }),
            Call::AsideCancel { aside_id } => {
                aside(aside_id).is_none_or(|a| a.status != NodeStatus::Streaming)
            }
            Call::AsideBranch { aside_id } => {
                aside(aside_id).is_none_or(|a| a.branch_node_id.is_some())
            }
            Call::PermissionRespond { request_id, .. } => {
                (self.permissions.iter()).all(|p| p.request_id != *request_id)
            }
            Call::CollectionMove { collection_id, to } => {
                at(collection_id).is_none_or(|i| i == *to as usize)
            }
            Call::ChatWipe { .. } => self.listed_wipe(call),
            Call::ChatUnwipe { .. } => !self.listed_wipe(call),
            Call::AllowRuleDelete { rule_id } => !rule(*rule_id),
            Call::ScheduleAdd { .. } | Call::ScheduleChange { .. } => self.has_schedule_like(call),
            Call::ScheduleDelete { schedule_id } | Call::ScheduleSend { schedule_id } => {
                !self.schedule_listed(*schedule_id)
            }
            Call::AllowRuleRestore { rule_id } => rule(*rule_id),
            Call::FolderAnswer {
                project_id,
                path,
                driver,
                answer,
                ..
            } => (self.folders.iter())
                .filter(|f| match path {
                    Some(_) => f.path == *path,
                    None => f.project_id == *project_id,
                })
                .any(|f| (f.driver, f.answer) == (*driver, *answer)),
            Call::ProjectAdd { path, .. } => {
                (self.projects.iter()).any(|p| p.path == path.trim_end_matches('/'))
            }
            Call::ProjectCreate { name, .. } => {
                let made = |a: &menu_live::Adding| {
                    (self.projects.iter()).any(|p| a.made(p, name.as_deref()))
                };
                lost.adding.as_ref().is_some_and(made)
            }
            Call::SettingsSet { key, value, .. } if key == QUESTIONS_WAIT => {
                json!(self.questions_wait) == *value
            }
            Call::SettingsSet { key, value, .. } if key == FIGURES => json!(self.figures) == *value,
            Call::SettingsSet { key, value, .. } if key == AGENT_TALK => {
                self.agent_talk == AgentTalk::read(value)
            }
            Call::SettingsSet { .. } if let Some(setting) = AgentSetting::set_by(call) => {
                self.agent_settings.has(setting)
            }
            Call::SettingsSet { value, .. } => json!(self.on_timeout) == *value,
            _ => false,
        }
    }

    pub fn lost_click(&mut self, call: &Call, arrived: bool) {
        if self.schedule_call_lost(call, arrived) || self.copy_merge_lost(call) {
            return;
        }
        if let Some(what) = self.once(call) {
            self.lost_clicks.push(LostClick {
                call: call.clone(),
                what,
                told_by: self.told_by(call),
                arrived,
                adding: menu_live::add_answered(&mut self.menu, call),
            });
        }
    }

    pub(super) fn tell_lost_clicks(&mut self, call: &Call) {
        if self.lost_clicks.is_empty() {
            return;
        }
        for c in std::mem::take(&mut self.lost_clicks) {
            match &c.told_by {
                Some(by) if by == call && !c.arrived => self.not_done(c.what, true),
                None if matches!(call, Call::ProjectList {}) => self.not_done(c.what, !c.arrived),
                Some(by) if by == call => {
                    let unsure = matches!(c.call, Call::PermissionRespond { .. });
                    let done = self.was_done(&c);
                    let repeats = matches!(c.call, Call::ScheduleSend { schedule_id }
                        if self.schedule_repeats(schedule_id));
                    if !done || unsure {
                        self.not_done(c.what, !done && !repeats);
                    }
                    if !done {
                        self.project_name_back(&c.call);
                    }
                }
                _ => self.lost_clicks.push(c),
            }
        }
    }

    pub(crate) fn click_did_not_arrive(&mut self, call: &Call) {
        if self.schedule_call_lost(call, false) || self.copy_merge_lost(call) {
            return;
        }
        if let Some(what) = self.once(call) {
            menu_live::add_answered(&mut self.menu, call);
            if !self.not_arrived.contains(&what) {
                self.not_arrived.push(what);
            }
            self.say_not_arrived();
        }
    }

    pub(super) fn say_not_arrived(&mut self) {
        let all = self.not_arrived.join(", ");
        self.notice(format!("That did not arrive: {all}"));
    }

    pub(super) fn not_done(&mut self, what: &'static str, sure: bool) {
        if !self.lost_said.contains(&(what, sure)) {
            self.lost_said.push((what, sure));
        }
        let of = |sure| {
            let all = self.lost_said.iter().filter(|(_, s)| *s == sure);
            all.map(|(w, _)| *w).collect::<Vec<_>>().join(", ")
        };
        let parts = [("not done", of(true)), ("may not be done", of(false))];
        let parts = parts.iter().filter(|(_, all)| !all.is_empty());
        let parts: Vec<_> = parts.map(|(how, all)| format!("{how}: {all}")).collect();
        self.notice(format!("connection lost — {}", parts.join("; ")));
    }

    pub fn not_connected(&mut self, call: &Call, again: bool) {
        if self.schedule_call_lost(call, false) {
            return;
        }
        match self.once(call) {
            _ if again => self.notice(WAITS.into()),
            Some(_) => self.notice("not connected".into()),
            None => self.set_error("not connected".into()),
        }
    }

    pub(super) fn lists_of_lost(&self) -> Vec<Call> {
        let nodes_of = |id: &NodeId| {
            let project_id = self.any_node(*id)?.project_id;
            Some(Call::NodeList { project_id })
        };
        let values = self.again.iter().filter_map(|a| match &a.of {
            Of::Chat(id, _) => nodes_of(id),
            Of::Setting(key) => Some(Call::SettingsGet {
                scope: "global".into(),
                key: key.clone(),
            }),
            Of::Collection(_) => Some(Call::CollectionList {}),
            Of::Canvas(..) | Of::Account(_) => None,
        });
        let clicks = self.lost_clicks.iter().filter_map(|c| c.told_by.clone());
        let mut out = vec![];
        for call in values.chain(clicks) {
            let read = match &call {
                Call::NodeList { project_id } => Some(*project_id) == self.project,
                Call::ViewList { .. } | Call::AsideList { .. } | Call::EventsSubscribe { .. } => {
                    true
                }
                Call::ProjectList {} | Call::WipeList {} => true,
                _ => false,
            };
            if !read && !out.contains(&call) {
                out.push(call);
            }
        }
        out
    }

    pub(super) fn project_name_back(&mut self, call: &Call) {
        if let Call::ProjectCreate { name, .. } = call {
            let name = name.as_deref().unwrap_or_default();
            let shows = self.view == View::Menu;
            menu_live::name_refused(&mut self.menu, Editing::Project, name, shows);
        }
    }

    pub(super) fn path_back(&mut self, call: &Call) {
        if let Call::ProjectAdd { path, .. } = call
            && self.view != View::Menu
            && matches!(self.mode, Mode::Normal | Mode::Modal)
            && self.start_call().as_ref() != Some(call)
        {
            self.path_input.set(path);
            self.enter_mode(Mode::AddProject);
        }
    }
}

impl Again {
    fn newer(&mut self, value: Value) {
        if self.value != value {
            self.known.push(std::mem::replace(&mut self.value, value));
        }
    }
}
