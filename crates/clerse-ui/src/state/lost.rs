//! What the user did while the connection broke, or without a daemon.
//!
//! - Text goes its own ways: `state::notes`, `state::about`, `Model::lost_sends`, `state::unsent`.
//! - A value that was set ([`sets`]: a name, a setting, archive on or off, ...) shows at once, is
//!   laid over what the daemon lists, and goes out again once the daemon has said that it still has
//!   the old one. If another window has set another one meanwhile, that one stays and the status
//!   says so.
//! - Anything else ([`Model::once`]) is never sent again: the user meant that moment. The daemon's
//!   next list tells whether it was done; if not, or if no list can tell, the status says so.
//!
//! What a CLI may do (an answer to a request, a mode, an allowed tool, what a timeout does) is
//! always of the last kind.

use super::*;
use clerse_protocol::{Author, CollectionId, ItemState};
use serde::{Deserialize, Serialize};
use serde_json::json;

const WAITS: &str = "not connected — it goes out when the daemon is back";

/// The settings that go out again. None that lets a CLI do more may stand here.
const SETTINGS: [&str; 2] = ["permission_timeout_secs", "model"];

/// What a value is of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Of {
    Chat(NodeId, ChatField),
    Canvas(ProjectId, CanvasField),
    /// A global setting, by its key.
    Setting(String),
    /// The name of an account.
    Account(AccountId),
    /// That there is a collection with this name.
    Collection(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatField {
    /// Who wrote it, too.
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

/// A value the daemon has not confirmed.
#[derive(Debug, Clone)]
pub(super) struct Again {
    of: Of,
    value: Value,
    /// What the daemon has, as far as this app knows.
    theirs: Value,
    /// What the user changed, and what was sent of it since: with one of these the daemon is only
    /// behind. Any other is by another window.
    known: Vec<Value>,
    /// Nothing is on its way with it: it goes out when the daemon tells what it has.
    waits: bool,
    /// The undo step it is.
    entry: Option<u64>,
}

/// A call that is not sent again.
#[derive(Debug, Clone)]
pub(super) struct LostClick {
    call: Call,
    what: &'static str,
    /// The answer that tells whether it was done.
    told_by: Option<Call>,
    /// It may have got to the daemon.
    arrived: bool,
}

fn name(text: &str, by: Author) -> Value {
    match text.trim() {
        "" => json!([null, null]),
        t => json!([t, by]),
    }
}

/// The values `call` sets, if that is all it does and setting them twice is the same as once.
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

/// The calls that set `of` to `value`.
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
                // An agent's name never replaces the owner's: that one goes first.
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

impl Of {
    /// What the status line calls it.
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

    /// The user typed `value`.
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
    /// The daemon has `theirs`, and no other window did that.
    fn knew(&self, theirs: &Value) -> bool {
        self.known.contains(theirs)
            || match self.of {
                // The owner's name comes before one an agent gave meanwhile.
                Of::Chat(_, ChatField::Name) => theirs[1] == json!(Author::Agent),
                // It had not been read yet.
                Of::Setting(_) => self.known.contains(&Value::Null),
                _ => false,
            }
    }
}

impl Model {
    // ---------- values ----------

    /// The value of `of` as this app has it; `None`: what it is of is not loaded, or gone.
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

    /// `of` is `value` on screen.
    fn put(&mut self, of: &Of, value: &Value) {
        let yes = value == &json!(true);
        match of {
            Of::Chat(id, field) => {
                let others = self.menu_nodes.values_mut().flatten();
                let Some(n) = (self.nodes.iter_mut().chain(others)).find(|n| n.id == *id) else {
                    return;
                };
                let c = &mut n.content;
                match field {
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
            Of::Canvas(id, field) => {
                let Some(p) = self.projects.iter_mut().find(|p| p.id == *id) else {
                    return;
                };
                match field {
                    CanvasField::Collection => {
                        p.collection_id = value.as_i64().unwrap_or(p.collection_id)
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
            // It has no id to be listed with before the daemon has made it.
            Of::Collection(_) => {}
        }
    }

    /// `call` only sets values of things that are here.
    fn sets_known(&self, call: &Call) -> bool {
        let sets = sets(call);
        !sets.is_empty() && sets.iter().all(|(of, _)| self.now(of).is_some())
    }

    /// `call` is sent again when it gets lost: not as a part of undo step `entry` that does more than
    /// set values, or half of that step would be done.
    pub(super) fn goes_again(&self, call: &Call, entry: Option<u64>) -> bool {
        self.sets_known(call)
            && (entry.and_then(|id| self.undo.entry(id)))
                .is_none_or(|e| e.only_calls(|c| !sets(c).is_empty()))
    }

    /// Without a daemon `call` is taken all the same. Not what moves the windows of the canvas: its
    /// layout cannot be saved then.
    pub(super) fn waits_for_daemon(&self, call: &Call) -> bool {
        use ChatField::{Docked, OffCanvas};
        let moves = |(of, _): &(Of, Value)| matches!(of, Of::Chat(_, OffCanvas | Docked));
        self.sets_known(call) && !sets(call).iter().any(moves)
    }

    /// `call` ([`Self::goes_again`]) did not get to the daemon, or nobody knows. `entry`: its undo
    /// step.
    pub(super) fn set_again(&mut self, call: &Call, entry: Option<u64>) {
        if let Call::ProjectUpdateMany { .. } = call {
            menu_live::update_answered(&mut self.menu, call); // it is no refusal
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

    /// `calls` go out: a value they set is the newest one.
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

    /// The daemon has said what the things are that `which` names. Values it does not have yet are
    /// laid over that; what has to be sent for them is in `view_calls`.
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
                continue; // only the answer was lost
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

    /// The daemon did `call`.
    pub(super) fn set_answered(&mut self, call: &Call) {
        if !self.again.is_empty() {
            let done = sets(call);
            (self.again).retain(|a| a.waits || !done.contains(&(a.of.clone(), a.value.clone())));
        }
    }

    /// The daemon refused `call`: what it has shows again.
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

    /// The names the user typed that the daemon has not confirmed, for the next start of the app:
    /// what each is of, the value, and what the daemon may have. `wire`: the connection's calls
    /// without an answer, by request id.
    pub(crate) fn names_unsaved<'a>(
        &self,
        wire: impl Iterator<Item = (u64, &'a Call)>,
    ) -> Vec<(Of, Value, Vec<Value>)> {
        let mut wire: Vec<_> = wire.collect();
        wire.sort_by_key(|(request, _)| *request);
        let mut out: Vec<(Of, Value, Vec<Value>)> = vec![];
        for (of, value) in wire.into_iter().flat_map(|(_, call)| sets(call)) {
            if self.again.iter().any(|a| a.of == of) {
                continue; // `sending` has it there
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

    /// An app that ended left these ([`Self::names_unsaved`]). Returns the calls to send.
    pub(crate) fn name_again(&mut self, of: Of, value: Value, known: Vec<Value>) -> Vec<Call> {
        if self.again.iter().any(|a| a.of == of) {
            return vec![]; // named again since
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
            // Its messages are read.
            _ => {
                self.heard_of(|o| *o == of);
                std::mem::take(&mut self.view_calls)
            }
        }
    }

    // ---------- clicks ----------

    /// How the status line calls `call`, if nothing sends it again and nothing else tells what became
    /// of it. Every call is named here: a new one has to be sorted.
    fn once(&self, call: &Call) -> Option<&'static str> {
        let own = |id| self.unsaved.contains_key(id);
        Some(match call {
            // They change nothing.
            Call::ProjectList {}
            | Call::CollectionList {}
            | Call::NodeList { .. }
            | Call::AsideList { .. }
            | Call::CanvasGet { .. }
            | Call::ViewList { .. }
            | Call::AttachmentGet { .. }
            | Call::ContextUsage { .. }
            | Call::ContextRefresh { .. }
            | Call::PlanGet { .. }
            | Call::EventsSubscribe { .. }
            | Call::InboxList { .. }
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
            | Call::DaemonVersion {}
            | Call::AgentList { .. }
            | Call::AgentNodes { .. }
            | Call::ShellList { .. }
            | Call::ShellRunning {}
            | Call::ShellOutput { .. }
            | Call::ChatGetMode { .. }
            | Call::ProjectFiles { .. } => return None,
            // The words are kept (`lost_sends`, `abouts`, the form), or it is no click of the app.
            Call::TurnSend { .. }
            | Call::TurnResend { .. }
            | Call::AsideAsk { .. }
            | Call::ChatUpdate {
                description: Some(_),
                ..
            }
            | Call::AccountAdd { .. }
            | Call::DaemonStop { .. } => return None,
            Call::BranchCreate { .. } if self.first_message.is_some() => return None,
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
            Call::ViewCreate { .. } if self.other_texts.iter().any(|(c, _)| c == call) => {
                return None;
            }
            // It goes on top of what `canvas.get` brings (`layout_refused`).
            Call::CanvasSet { project_id, .. } if Some(*project_id) == self.project => return None,
            // Values: only those that cannot go again (`goes_again`) are named.
            Call::ChatUpdate { .. } => "rename a chat",
            Call::ChatCanvas { .. } => "close or open a chat",
            Call::BranchDock { .. } => "minimise or open a branch",
            Call::ProjectUpdate { .. } | Call::ProjectUpdateMany { .. } => "change a canvas",
            Call::CollectionAdd { .. } => "new collection",
            Call::AccountUpdate { .. } => "change an account",
            Call::SettingsSet { .. } => "change a setting",
            // What a CLI may do.
            Call::PermissionRespond { .. } => "your answer",
            Call::ChatSetMode { .. } => "the permission mode",
            Call::AllowRuleDelete { .. } => "remove an allowed tool",
            Call::AllowRuleRestore { .. } => "allow a tool again",
            Call::FolderAnswer { .. } => "your answer about the folder",
            // Meant for that moment, or it makes or takes away something.
            Call::TurnCancel { .. } => "stop",
            Call::TurnRestore { .. } => "bring back a message",
            Call::ChatClear { .. } => "/clear",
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
            Call::ProjectAdd { .. } => "add a canvas",
            // Its place in a list that others change too.
            Call::CollectionMove { .. } => "move a collection",
            Call::CollectionDelete { .. } => "delete a collection",
            Call::CollectionRestore { .. } => "bring back a collection",
            Call::ShellStop { .. } => "stop a shell",
            Call::ShellTell { .. } => "tell how a shell ended",
        })
    }

    /// The answer that tells whether `call` was done ([`Self::was_done`]), if there is one.
    fn told_by(&self, call: &Call) -> Option<Call> {
        let nodes_of = |id: &NodeId| {
            let project_id = self.any_node(*id).map(|n| n.project_id).or(self.project)?;
            Some(Call::NodeList { project_id })
        };
        let open = self.project;
        match call {
            Call::NodeDelete { node_id }
            | Call::NodeRestore { node_id }
            | Call::TurnRestore { node_id }
            | Call::ReplyUpdate { node_id, .. }
            | Call::TurnCancel {
                node_id: Some(node_id),
            } => nodes_of(node_id),
            Call::ViewCreate { .. }
            | Call::ViewUpdate { .. }
            | Call::ViewDelete { .. }
            | Call::ViewRestore { .. } => open.map(|project_id| Call::ViewList { project_id }),
            Call::AsideCancel { .. }
            | Call::AsideDelete { .. }
            | Call::AsideRestore { .. }
            | Call::AsideBranch { .. } => open.map(|project_id| Call::AsideList { project_id }),
            Call::PermissionRespond { .. } => {
                open.map(|project_id| Call::EventsSubscribe { project_id })
            }
            Call::CollectionMove { .. }
            | Call::CollectionDelete { .. }
            | Call::CollectionRestore { .. } => Some(Call::CollectionList {}),
            Call::AllowRuleDelete { .. } | Call::AllowRuleRestore { .. } => {
                Some(Call::AllowRuleList {})
            }
            Call::FolderAnswer { .. } => Some(Call::FolderList {}),
            Call::ProjectAdd { .. } => Some(Call::ProjectList {}),
            Call::SettingsSet { scope, key, .. }
                if [ON_TIMEOUT, QUESTIONS_WAIT].contains(&&**key) =>
            {
                Some(Call::SettingsGet {
                    scope: scope.clone(),
                    key: key.clone(),
                })
            }
            _ => None,
        }
    }

    /// `call` was done, as the answer to [`Self::told_by`] has it, which has just come.
    fn was_done(&self, call: &Call) -> bool {
        let view = |id: &clerse_protocol::ViewId| self.views.iter().find(|v| v.id == *id);
        let aside = |id: &AsideId| self.asides.iter().find(|a| a.id == *id);
        let at = |id: &CollectionId| self.collections.iter().position(|c| c.id == *id);
        let rule = |id| self.allow_rules.iter().any(|r| r.id == id);
        match call {
            Call::NodeDelete { node_id } => self.any_node(*node_id).is_none(),
            Call::NodeRestore { node_id } => self.any_node(*node_id).is_some(),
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
            Call::ViewCreate { item, .. } => self.views.iter().any(|v| v.item == *item),
            Call::ViewUpdate {
                view_id,
                state,
                item,
                linked_id,
                unlink,
                place,
                tile,
            } => view(view_id).is_none_or(|v| {
                state.is_none_or(|s| s == v.state)
                    && item.as_ref().is_none_or(|i| *i == v.item)
                    && linked_id.is_none_or(|l| Some(l) == v.linked_id)
                    && !(*unlink && v.linked_id.is_some())
                    && place.is_none_or(|p| Some(p) == v.place)
                    && !(*tile && v.place.is_some())
            }),
            Call::ViewDelete { view_id } => view(view_id).is_none(),
            Call::ViewRestore { view_id } => view(view_id).is_some(),
            Call::AsideCancel { aside_id } => {
                aside(aside_id).is_none_or(|a| a.status != NodeStatus::Streaming)
            }
            Call::AsideDelete { aside_id } => aside(aside_id).is_none(),
            Call::AsideRestore { aside_id } => aside(aside_id).is_some(),
            Call::AsideBranch { aside_id } => {
                aside(aside_id).is_none_or(|a| a.branch_node_id.is_some())
            }
            Call::PermissionRespond { request_id, .. } => {
                (self.permissions.iter()).all(|p| p.request_id != *request_id)
            }
            Call::CollectionMove { collection_id, to } => {
                at(collection_id).is_none_or(|i| i == *to as usize)
            }
            Call::CollectionDelete { collection_id } => at(collection_id).is_none(),
            Call::CollectionRestore { collection_id, .. } => at(collection_id).is_some(),
            Call::AllowRuleDelete { rule_id } => !rule(*rule_id),
            Call::AllowRuleRestore { rule_id } => rule(*rule_id),
            Call::FolderAnswer {
                project_id,
                driver,
                claude,
                ..
            } => (self.folders.iter())
                .any(|f| (f.project_id, f.driver, f.claude) == (*project_id, *driver, *claude)),
            Call::ProjectAdd { path, .. } => {
                (self.projects.iter()).any(|p| p.path == path.trim_end_matches('/'))
            }
            Call::SettingsSet { key, value, .. } if key == QUESTIONS_WAIT => {
                json!(self.questions_wait) == *value
            }
            Call::SettingsSet { value, .. } => json!(self.on_timeout) == *value,
            _ => false,
        }
    }

    /// `call` got no answer. If it is a click, the daemon's lists tell what became of it. `arrived`:
    /// it may have got there.
    pub fn lost_click(&mut self, call: &Call, arrived: bool) {
        if let Some(what) = self.once(call) {
            self.lost_clicks.push(LostClick {
                call: call.clone(),
                what,
                told_by: self.told_by(call),
                arrived,
            });
        }
    }

    /// `call` was answered: of the lost clicks it tells about, those that were not done are said.
    pub(super) fn tell_lost_clicks(&mut self, call: &Call) {
        if self.lost_clicks.is_empty() {
            return;
        }
        for c in std::mem::take(&mut self.lost_clicks) {
            match &c.told_by {
                Some(by) if by == call && !c.arrived => self.not_done(c.what, true),
                None if matches!(call, Call::ProjectList {}) => self.not_done(c.what, !c.arrived),
                Some(by) if by == call => {
                    // A request that waits no more was answered, or it ended with the daemon.
                    let unsure = matches!(c.call, Call::PermissionRespond { .. });
                    let done = self.was_done(&c.call);
                    if !done || unsure {
                        self.not_done(c.what, !done);
                    }
                }
                _ => self.lost_clicks.push(c),
            }
        }
    }

    /// Says that `what` was not done, with what else was not since the connection broke. Not `sure`:
    /// nothing tells.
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

    /// `call` could not go out: there is no daemon. `again`: it does when there is.
    pub fn not_connected(&mut self, call: &Call, again: bool) {
        match self.once(call) {
            _ if again => self.notice(WAITS.into()),
            Some(_) => self.notice("not connected".into()),
            None => self.set_error("not connected".into()),
        }
    }

    /// The lists that are not read on every connection and tell about what got lost.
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
            Of::Canvas(..) | Of::Account(_) => None, // always read
        });
        let clicks = self.lost_clicks.iter().filter_map(|c| c.told_by.clone());
        let mut out = vec![];
        for call in values.chain(clicks) {
            let read = match &call {
                Call::NodeList { project_id } => Some(*project_id) == self.project,
                // With the open workspace, and only then.
                Call::ViewList { .. } | Call::AsideList { .. } | Call::EventsSubscribe { .. } => {
                    true
                }
                Call::ProjectList {} => true,
                _ => false,
            };
            if !read && !out.contains(&call) {
                out.push(call);
            }
        }
        out
    }

    /// The typed path of a folder that did not get to the daemon is in its field again.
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
    /// The user set `value` after this one.
    fn newer(&mut self, value: Value) {
        if self.value != value {
            self.known.push(std::mem::replace(&mut self.value, value));
        }
    }
}
