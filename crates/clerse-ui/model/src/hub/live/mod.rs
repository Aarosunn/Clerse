use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use clerse_protocol::{
    Account, AccountId, AccountUsage, Agent, AllowRule, Call, Collection, CollectionId, CostReport,
    Decision, Driver, FilePatch, INBOX, ItemState, Node, NodeId, NodeStatus, PermissionRequest,
    Project, ProjectId, Role, ToolKind,
};
use serde_json::{Value, json};

use crate::canvas::scene::{CodeLang, DiffKind, DiffLine, Dot};
use crate::derive::{
    agent_name, always_covers, always_label, ask_details, ask_files, by_agent, file_count,
    folder_title, input_beside, opening, opening_words, option_text, other_ask, plain_command,
    plain_line, plain_text, str_of, target, threads, title_of,
};
use crate::hub::model::*;
use crate::state::{AskingChat, Press, questions};

mod added;
mod ctx;
mod drag;
mod home;
mod keys;
mod marks;
mod parts;
mod settings;
mod shell;
mod sidebar;
mod ui;
mod waiting;
pub mod when;
pub use added::{
    Adding, OPEN_DELAY_MS, Opening, add_answered, added, begin_add, can_add, open_due, open_timer,
};
use ctx::*;
pub use home::agents_of;
use home::*;
use keys::*;
pub use keys::{key, paste_text};
use marks::*;
pub use marks::{update_answered, update_refused};
use parts::*;
use settings::*;
pub use settings::{
    AgentSetting, AgentSettings, SheetState, SheetZone, account_answered, agent_setting_answered,
    agent_setting_changed, agent_setting_refused, look_for_folder, open_settings, rename_refused,
    rules_answered, rules_changed, rules_refused,
};
pub use settings::{FIGURES, QUESTIONS, RULES_GO};
use sidebar::*;
pub use sidebar::{collection_deleted, collection_refused, name_refused};
pub use ui::*;
use waiting::*;
pub use waiting::{open_waiting, request_left, timed_out};

pub const AGENT: &str = "Claude Code";
pub const TIMEOUT_STEP: u64 = 5;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live<'a> {
    pub projects: Cow<'a, [Project]>,
    pub collections: Cow<'a, [Collection]>,
    pub nodes: Nodes<'a>,
    pub pending: Cow<'a, [PermissionRequest]>,
    pub folder_waits: Cow<'a, [Agent]>,
    pub asking_chats: Cow<'a, [AskingChat]>,
    pub timeout_secs: Option<u64>,
    pub connected: bool,
    pub unreachable: Option<Cow<'a, crate::state::NoDaemon>>,
    pub now_ms: i64,
    pub home: Option<Cow<'a, str>>,
    pub tz: when::Tz,
    pub activity: Cow<'a, HashMap<ProjectId, Option<i64>>>,
    pub socket: Cow<'a, str>,
    pub data_dir: Cow<'a, str>,
    pub allow_rules: Cow<'a, [AllowRule]>,
    pub folders: Cow<'a, [clerse_protocol::FolderAnswered]>,
    pub questions_wait: Option<bool>,
    pub figures: Option<bool>,
    pub agent_talk: Option<crate::chat::agents::AgentTalk>,
    pub agent_settings: Cow<'a, AgentSettings>,
    pub not_linked: Cow<'a, HashMap<ProjectId, Vec<(String, String)>>>,
    pub on_timeout: Option<Cow<'a, str>>,
    pub accounts: Cow<'a, [Account]>,
    pub usage: Cow<'a, [AccountUsage]>,
    pub agents: Cow<'a, HashMap<ProjectId, Vec<Driver>>>,
    pub cost_report: Option<Cow<'a, CostReport>>,
    pub shells: Cow<'a, [clerse_protocol::Shell]>,
    pub helpers: Helpers,
    pub schedules: Cow<'a, [clerse_protocol::Schedule]>,
    pub moment: crate::app::later::Moment,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Nodes<'a> {
    pub on_canvas: Option<(ProjectId, Cow<'a, [Node]>)>,
    pub snapshots: Cow<'a, HashMap<ProjectId, Vec<Node>>>,
}

impl Nodes<'_> {
    pub fn of(&self, project: ProjectId) -> Option<&[Node]> {
        match &self.on_canvas {
            Some((open, nodes)) if *open == project => Some(nodes),
            _ => self.snapshots.get(&project).map(Vec::as_slice),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeView {
    #[default]
    Recent,
    Archive,
    Collection(CollectionId),
}

impl HomeView {
    pub const NAV: [HomeView; 2] = [HomeView::Recent, HomeView::Archive];

    pub(super) fn passes(self, p: &Project) -> bool {
        match self {
            HomeView::Recent => p.state.is_active(),
            HomeView::Archive => p.state == ItemState::Archived,
            HomeView::Collection(c) => p.state.is_active() && p.collection_id == c,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zone {
    #[default]
    List,
    Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideFocus {
    New,
    View(HomeView),
    AddCollection,
    Waiting,
    Canvas,
    Daemon,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Deleting {
    pub id: CollectionId,
    pub name: String,
    pub focus: Option<SideFocus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    #[default]
    None,
    Settings,
    Waiting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Editing {
    #[default]
    None,
    Filter,
    Why,
    Spill,
    Project,
    Collection,
    Account(AccountId),
    NewAccount(AccountField),
    Limit(Limit),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuState {
    pub home_view: HomeView,
    pub layer: Layer,
    pub alone: bool,
    pub editing: Editing,
    pub ws: Option<ProjectId>,
    pub request: Option<String>,
    pub row: usize,
    pub sheet: SheetState,
    pub expanded: BTreeSet<String>,
    pub copied: Option<(String, u64)>,
    pub keys: bool,
    pub filter: Option<String>,
    pub text: String,
    pub names_back: Vec<(Editing, String)>,
    pub spill: Option<(clerse_protocol::NodeId, String)>,
    pub sidebar_collapsed: bool,
    pub narrow: bool,
    pub wide_anyway: bool,
    pub zone: Zone,
    pub side: Option<SideFocus>,
    pub mouse: bool,
    pub armed: Option<char>,
    pub ws_next: Option<ProjectId>,
    pub held: Vec<Held>,
    pub answered_anew: Vec<String>,
    pub unheld: Option<Held>,
    pub toast: Option<Toast>,
    pub deleting: Option<Deleting>,
    pub marked: BTreeSet<ProjectId>,
    pub range: Option<ProjectId>,
    pub cut: BTreeSet<ProjectId>,
    pub drag: Option<BTreeSet<ProjectId>>,
    pub taken: Option<(Call, marks::Picks)>,
    pub adding: VecDeque<(Call, Adding)>,
    pub opening: Option<Opening>,
    toasts: u64,
}

impl MenuState {
    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            serial: self.serial(),
        });
    }

    pub fn held_answers(&self) -> Option<String> {
        match &self.held[..] {
            [] => None,
            [h] => Some(format!("your answer to {}", name(&h.request, None))),
            all => Some(format!("{} answers", all.len())),
        }
    }

    pub fn take_spill(&mut self, shown: bool) -> Option<(clerse_protocol::NodeId, String)> {
        let typing = shown && self.layer == Layer::Waiting && self.editing == Editing::Spill;
        if typing {
            return None;
        }
        if self.editing == Editing::Spill {
            self.editing = Editing::None;
        }
        (self.spill.take()).filter(|(_, words)| !words.trim().is_empty())
    }

    pub fn forget_spill(&mut self, of: impl Fn(clerse_protocol::NodeId) -> bool) {
        if self.spill.take_if(|(node, _)| of(*node)).is_some() && self.editing == Editing::Spill {
            self.editing = Editing::None;
        }
    }

    fn serial(&mut self) -> u64 {
        self.toasts += 1;
        self.toasts
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.text.as_str())
    }

    pub fn drop_open_choice(&mut self) {
        self.sheet.when = None;
        self.sheet.rules_open = None;
        self.sheet.adding = None;
        if matches!(self.editing, Editing::Account(_) | Editing::NewAccount(_)) {
            self.editing = Editing::None;
            self.text.clear();
        }
        if let Editing::Limit(limit) = self.editing {
            self.editing = Editing::None;
            self.sheet.agents.forget_typed(limit);
        }
    }

    pub(super) fn cover_list(&mut self) {
        self.drop_open_choice();
        self.keys = false;
        self.editing = Editing::None;
        self.text.clear();
        self.opening = None;
    }

    pub fn opened(&mut self) {
        self.drop_open_choice();
        self.layer = Layer::None;
        self.alone = false;
        self.sheet.keys = false;
        self.editing = Editing::None;
        self.filter = None;
        self.text.clear();
        self.zone = Zone::List;
        self.side = None;
        self.mouse = false;
        self.armed = None;
        self.marked.clear();
        self.range = None;
        self.cut.clear();
        self.drag = None;
        self.taken = None;
        self.keys = false;
        if self.home_view == HomeView::Archive {
            self.home_view = HomeView::Recent;
        }
    }
}

pub const HOLD_TICKS: u8 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub request: PermissionRequest,
    pub call: Call,
    pub word: &'static str,
    pub ticks: u8,
}

pub fn due(st: &mut MenuState, pending: &[PermissionRequest], now_ms: i64) -> Vec<Call> {
    let mut out = vec![];
    st.held.retain_mut(|h| {
        let Some(r) = pending
            .iter()
            .find(|r| r.request_id == h.request.request_id)
        else {
            return false;
        };
        h.ticks = h.ticks.saturating_sub(1);
        if h.ticks == 0 || r.deadline_ms.is_some_and(|at| at - now_ms < 2000) {
            out.push(h.call.clone());
            return false;
        }
        true
    });
    out
}

pub fn waiting<'a>(
    pending: &'a [PermissionRequest],
    st: &'a MenuState,
) -> impl Iterator<Item = &'a PermissionRequest> {
    (pending.iter()).filter(|r| !st.held.iter().any(|h| h.request.request_id == r.request_id))
}

#[derive(Debug, Clone, Copy)]
pub enum FolderWaiter<'a> {
    Agent(&'a Agent),
    Chat(&'a AskingChat),
}

impl FolderWaiter<'_> {
    fn at(self) -> (ProjectId, NodeId) {
        match self {
            FolderWaiter::Agent(a) => (a.project_id, a.parent_node_id),
            FolderWaiter::Chat(c) => (c.project, c.chat),
        }
    }

    fn since(self) -> i64 {
        match self {
            FolderWaiter::Agent(a) => a.started_at,
            FolderWaiter::Chat(c) => c.since,
        }
    }

    fn driver(self) -> Driver {
        match self {
            FolderWaiter::Agent(a) => (a.asks_about.as_ref()).map_or(Driver::Claude, |f| f.driver),
            FolderWaiter::Chat(c) => c.about.driver,
        }
    }

    fn says(self) -> String {
        plain_line(match self {
            FolderWaiter::Agent(a) => &a.description,
            FolderWaiter::Chat(c) => &c.says,
        })
    }
}

impl Live<'_> {
    fn folder_waiters_in(&self, project: ProjectId) -> impl Iterator<Item = FolderWaiter<'_>> {
        let all = folder_waiters(&self.folder_waits, &self.asking_chats);
        all.filter(move |w| w.at().0 == project)
    }
}

fn folder_waiters<'a>(
    agents: &'a [Agent],
    chats: &'a [AskingChat],
) -> impl Iterator<Item = FolderWaiter<'a>> {
    let agents = agents.iter().map(FolderWaiter::Agent);
    agents.chain(chats.iter().map(FolderWaiter::Chat))
}

pub fn folders_asked<'a>(agents: &'a [Agent], chats: &'a [AskingChat]) -> Vec<FolderWaiter<'a>> {
    let mut projects = HashSet::new();
    let mut first = |w: &FolderWaiter| projects.insert(w.at().0);
    folder_waiters(agents, chats).filter(|w| first(w)).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Open {
        project: ProjectId,
        node: Option<NodeId>,
    },
    Send(Box<Call>),
    Do {
        label: String,
        undo: Vec<Call>,
        redo: Vec<Call>,
    },
    Undo,
    Redo,
    AddByPath,
    RestartDaemon(Press),
    Copy(String),
    Close,
}

pub fn scene(live: &Live, s: &MenuState) -> MenuScene {
    let cx = Ctx::new(live, s);
    let overlay = match s.layer {
        Layer::None => None,
        Layer::Settings => Some(Overlay::Settings(Box::new(settings(&cx)))),
        Layer::Waiting => Some(Overlay::Waiting(Box::new(waiting_sheet(&cx)))),
    };
    let keys = match s.layer {
        Layer::None => s.keys.then(list_keys),
        Layer::Waiting => s.keys.then(waiting_keys),
        Layer::Settings => s.sheet.keys.then(settings_keys),
    };
    let screen = (!s.alone).then(|| screen(&cx, overlay.is_none()));
    MenuScene {
        screen,
        overlay,
        keys,
        toast: s.toast.clone().filter(|_| s.layer != Layer::Waiting),
    }
}

#[cfg(test)]
mod tests;
