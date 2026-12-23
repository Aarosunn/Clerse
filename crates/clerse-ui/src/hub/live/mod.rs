use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use clerse_protocol::{
    Account, AccountId, AccountUsage, Agent, AllowRule, Call, Collection, CollectionId, CostReport,
    Decision, Driver, FilePatch, INBOX, ItemState, Node, NodeId, NodeStatus, PermissionRequest,
    Project, ProjectId, Role, ToolKind,
};
use serde_json::{Value, json};

use crate::canvas::scene::{CodeLang, DiffKind, DiffLine, Dot};
use crate::derive::{
    FOLDER_TITLE, agent_name, always_covers, always_label, ask_details, ask_files, by_agent,
    file_count, input_beside, option_text, other_ask, plain_line, plain_text, str_of, target,
    threads, title_of,
};
use crate::hub::model::*;
use crate::state::{Press, questions};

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
pub use settings::QUESTIONS;
use settings::*;
pub use settings::{
    SheetState, SheetZone, account_answered, look_for_folder, open_settings, rename_refused,
    rules_changed,
};
use sidebar::*;
pub use sidebar::{collection_deleted, collection_refused, name_refused};
pub use ui::*;
use waiting::*;
pub use waiting::{open_waiting, request_left, timed_out};

pub const AGENT: &str = "Claude Code";
pub const TIMEOUT_STEP: u64 = 5;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    pub projects: Vec<Project>,
    pub collections: Vec<Collection>,
    /// The last `node.list` of each project: of the others a snapshot from when the menu opened
    /// (ADR 0004, "Known limits").
    pub nodes: HashMap<ProjectId, Vec<Node>>,
    pub pending: Vec<PermissionRequest>,
    /// Agents that wait for the answer about their folder, oldest first.
    pub folder_waits: Vec<Agent>,
    /// `None`: the daemon's default.
    pub timeout_secs: Option<u64>,
    /// `None` or empty: the CLI's default.
    pub model: Option<String>,
    pub connected: bool,
    pub unreachable: Option<crate::state::NoDaemon>,
    pub now_ms: i64,
    pub home: Option<String>,
    pub canvas: Option<ProjectId>,
    pub tz: when::Tz,
    /// When the oldest running turn started, `None` once none runs. It beats [`Self::nodes`], which
    /// is as old as the menu's opening; a workspace that is not in here reads them.
    pub activity: HashMap<ProjectId, Option<i64>>,
    pub socket: String,
    pub data_dir: String,
    pub allow_rules: Vec<AllowRule>,
    pub folders: Vec<clerse_protocol::FolderAnswered>,
    /// `None`: the daemon's default, yes.
    pub questions_wait: Option<bool>,
    /// "continue" or "stop"; `None`: the daemon's default.
    pub on_timeout: Option<String>,
    pub accounts: Vec<Account>,
    pub usage: Vec<AccountUsage>,
    pub agents: HashMap<ProjectId, Vec<Driver>>,
    pub cost_report: Option<CostReport>,
    pub shells: Vec<clerse_protocol::Shell>,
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

    /// `Unknown`, a newer daemon's state, lists like active (`ItemState` in `clerse_protocol`).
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
    Collection,
    Account(AccountId),
    NewAccount(AccountField),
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
    pub name_back: Option<String>,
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

    fn serial(&mut self) -> u64 {
        self.toasts += 1;
        self.toasts
    }

    #[cfg(test)]
    pub fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.text.as_str())
    }

    pub fn drop_open_choice(&mut self) {
        self.sheet.when = None;
        self.sheet.adding = None;
        if matches!(self.editing, Editing::Account(_) | Editing::NewAccount(_)) {
            self.editing = Editing::None;
            self.text.clear();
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

/// An answer that waits [`HOLD_TICKS`] before it is sent: the daemon cannot take a
/// `permission.respond` back. Quitting drops it (docs/status/UNSETTLED.md).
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

fn waiting<'a>(live: &'a Live, st: &'a MenuState) -> impl Iterator<Item = &'a PermissionRequest> {
    live.pending
        .iter()
        .filter(|r| !st.held.iter().any(|h| h.request.request_id == r.request_id))
}

/// The oldest agent of each workspace whose folder is asked about: one answer is for all of them.
pub fn folders_asked(waits: &[Agent]) -> impl Iterator<Item = &Agent> {
    let first = |i: usize| (waits[..i].iter()).all(|b| b.project_id != waits[i].project_id);
    (0..waits.len())
        .filter(move |&i| first(i))
        .map(|i| &waits[i])
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Open {
        project: ProjectId,
        node: Option<NodeId>,
    },
    Send(Call),
    Do {
        label: String,
        undo: Vec<Call>,
        redo: Vec<Call>,
    },
    Undo,
    Redo,
    AddByPath,
    PickFolder,
    /// The button that was pressed: another may stand there by now.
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
