//! The menu on live data: protocol records → [`MenuScene`], and the menu
//! keys as a pure reducer over [`MenuState`]. No gpui, no IO: the caller fills [`Live`]
//! from the daemon (`project.list`, `collection.list`, one `node.list` per project,
//! `events.subscribe` + `control_request`s, `settings.get`) and performs the [`Action`] a key
//! returns.
//!
//! Collections: the daemon stores them (H2a); the
//! sidebar lists them in order with their counts, adds one through its name field, and reorders
//! (`< <` / `> >`) and deletes (`d d`) the focused one (H2b). Recent, Archive and each
//! collection are the locations Home lists (opening an archived one does not restore it);
//! outside Archive the list marks Yazi-style ([`marks`], H4a): `space`, `v`, `x` and `p` move
//! canvases between collections and `dd` archives the marked ones, else the cursor's; dragging
//! rows onto a sidebar collection moves them too ([`drag`], H4b); New picks a folder and adds a
//! canvas in the viewed collection, or finds the one that folder has and opens it ([`added`],
//! H8a);
//! a row's mark is its newest reply's agent, the others show on the cursor row (P10);
//! "N live" chip → hidden (0); settings sheet → Daemon
//! (status, counts, the real paths), Permissions (H7b: the timeout, what a timeout does,
//! and the always-allowed tools the daemon stores, removable with `d d` / `x` and `u`;
//! misc-7's toggles and per-tool timeouts have no backend and are gone), Usage (H7c: each
//! account's plan limits) and Cost (H7d: 30-day Claude spend);
//! `global/claude_bin` is never shown. Gone with the H1 port batch (menu.js has none of them):
//! the command palette, Starred, Trash, the Suggested cards, the filter chips, the details card
//! and its chat list, and the `m` collection field. Gone with H3: sorting by a column (menu.js
//! keeps the list newest first). The filter matches chat titles too, which menu.js does not: a
//! canvas is named after its folder, and what one looks for is a chat.
//!
//! The list (H3): Recent groups its rows by local day ([`when`]); a running canvas
//! shows `running m:ss` from its streaming turn's start, a waiting one `waiting N s` to its
//! nearest request deadline (waiting wins), both moving with `now_ms` (the view's 1 s tick).
//!
//! Waiting (H6, docs/artifact/menu.js `makeWaiting`) is a sheet over the list ([`Layer::Waiting`]):
//! every pending request in one list, soonest deadline first, the selected one open in place
//! with its countdown, the whole request, and its buttons ([`waiting`]). A decision is held
//! for its undo window ([`Held`]) and said on the sheet's own line. Gone with it: misc-6's
//! inbox screen and request pane, its kind chips and "Decided today".

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use clerse_protocol::{
    Account, AccountId, AccountUsage, AllowRule, Call, Collection, CollectionId, CostReport,
    Decision, Driver, FilePatch, INBOX, ItemState, Node, NodeId, NodeStatus, PermissionRequest,
    Project, ProjectId, Role, ToolKind,
};
use serde_json::{Value, json};

use crate::canvas::scene::{CodeLang, DiffKind, DiffLine, Dot};
use crate::derive::{
    agent_name, always_covers, always_label, ask_details, ask_files, by_agent, file_count,
    input_beside, option_text, other_ask, plain_line, plain_text, str_of, target, threads,
    title_of,
};
use crate::hub::model::*;
use crate::state::questions;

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

/// The Cost page's agent tag: a `CostReport` does not say which account a cost is of.
pub const AGENT: &str = "Claude Code";
/// The daemon's default and clamp for `global/permission_timeout_secs` (`control/permissions.rs`).
pub const TIMEOUT_DEFAULT: u64 = 60;
pub const TIMEOUT_MAX: u64 = 86_400;
/// h / l on the timeout slider.
pub const TIMEOUT_STEP: u64 = 5;

/// Everything the menu shows, as the daemon reported it. The caller keeps it current.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    /// Every workspace, archived ones included (the Home views filter on `state`).
    pub projects: Vec<Project>,
    /// `collection.list`, kept current by `collections_updated`: in list order, the Inbox first.
    /// Empty until the daemon answered.
    pub collections: Vec<Collection>,
    /// The last `node.list` of each project (ADR 0004 "Known limits": other projects are a snapshot refreshed
    /// when the menu opens). A missing entry reads as a project with no nodes.
    pub nodes: HashMap<ProjectId, Vec<Node>>,
    /// Pending requests across all projects.
    pub pending: Vec<PermissionRequest>,
    /// `global/permission_timeout_secs`; None = the daemon default.
    pub timeout_secs: Option<u64>,
    /// `global/model`; None or empty = claude's default.
    pub model: Option<String>,
    pub connected: bool,
    /// Why no daemon answers: an empty list says it, as the canvases are not gone.
    pub unreachable: Option<crate::state::NoDaemon>,
    pub now_ms: i64,
    /// The user's home folder: Waiting writes paths under it as `~/...` (menu.js shows them so).
    pub home: Option<String>,
    /// The workspace the canvas shows; None: there is no canvas to go back to.
    pub canvas: Option<ProjectId>,
    /// The time zone "Last active" and the day groups read in (UTC unless the app sets the
    /// system's).
    pub tz: when::Tz,
    /// The last `project_activity` per workspace since connecting: when its oldest running turn
    /// started, `None` once none runs. It beats the node snapshot, which is only as new as the
    /// Hub's opening; a workspace without one reads its snapshot.
    pub activity: HashMap<ProjectId, Option<i64>>,
    /// The daemon's socket and data directory as the Daemon page shows them (home as `~`).
    pub socket: String,
    pub data_dir: String,
    /// The always-allowed tools (`allow_rule.list`, kept current by `allow_rules_updated`),
    /// newest first.
    pub allow_rules: Vec<AllowRule>,
    /// Whether Claude uses each folder's own settings, where the user has said (by workspace).
    pub folders: Vec<clerse_protocol::FolderAnswered>,
    /// `global/questions_wait`; None = the daemon default, yes.
    pub questions_wait: Option<bool>,
    /// `global/permission_on_timeout` ("continue" or "stop"); None = the daemon default.
    pub on_timeout: Option<String>,
    /// Every account, by id (`account.list`, kept current by `accounts_updated`).
    pub accounts: Vec<Account>,
    /// The limits of each account that has reported any, as its CLI last did.
    pub usage: Vec<AccountUsage>,
    /// Which agents each workspace's replies came from, the main one first ([`agents_of`]): as
    /// fresh as its nodes were when the Hub opened. A missing or empty entry: no reply yet.
    pub agents: HashMap<ProjectId, Vec<Driver>>,
    /// `usage.cost`: aggregated 30-day per-turn spend and recorded token counts.
    pub cost_report: Option<CostReport>,
    /// Every background shell that runs, in any workspace (`shell.running`).
    pub shells: Vec<clerse_protocol::Shell>,
}

/// Where Home is, the location: the sidebar's Recent or Archive row (menu.js `NAV`),
/// or one collection. A workspace is in exactly one of Recent and Archive; a collection lists its
/// workspaces that are not archived (menu.js `rows`: a collection is Recent filtered to it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeView {
    #[default]
    Recent,
    Archive,
    Collection(CollectionId),
}

impl HomeView {
    /// The sidebar's nav rows, in order.
    pub const NAV: [HomeView; 2] = [HomeView::Recent, HomeView::Archive];

    /// Recent takes every state but Archived: `Unknown` (a newer daemon's state) lists like
    /// Active, as records.rs promises.
    pub(super) fn passes(self, p: &Project) -> bool {
        match self {
            HomeView::Recent => p.state.is_active(),
            HomeView::Archive => p.state == ItemState::Archived,
            HomeView::Collection(c) => p.state.is_active() && p.collection_id == c,
        }
    }
}

/// Which side has the keyboard (menu.js `S.zone`): the list, or the sidebar (ctrl-h, ctrl-l).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zone {
    #[default]
    List,
    Side,
}

/// A sidebar control the keyboard can be on (menu.js `sbItems`). A collection is held by its id
/// (`View(Collection(id))`), so the focus stays on its row when the list re-orders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideFocus {
    New,
    View(HomeView),
    AddCollection,
    Waiting,
    Canvas,
    Daemon,
}

/// A collection `d d` sent `collection.delete` for, until the daemon answers: the name for the
/// toast the answer brings ([`collection_deleted`]), and where the delete moved the sidebar's
/// focus, put back if the daemon refuses ([`collection_refused`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Deleting {
    pub id: CollectionId,
    pub name: String,
    pub focus: Option<SideFocus>,
}

/// The sheet over the Hub's list, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    #[default]
    None,
    Settings,
    /// The sidebar's Waiting row (or the rail's inbox button): the pending requests.
    Waiting,
}

/// Which text field takes typed characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Editing {
    #[default]
    None,
    /// `/` on a list.
    Filter,
    /// `N` in Waiting: the reason sent with the deny (the open row's reply box).
    Why,
    /// The request of that box left while it was typed in: what is typed on goes to its chat's text
    /// box ([`MenuState::spill`]), so it answers no other request. Any other key ends it.
    Spill,
    /// The sidebar's name field: a new collection's name.
    Collection,
    /// An account's name, in its header on Settings > Usage.
    Account(AccountId),
    /// A field of that page's "Add a Claude account"; its text is the sheet's
    /// ([`SheetState::adding`]).
    NewAccount(AccountField),
}

/// Where the menu cursor is. Workspaces and requests are held by id, so a row stays under the
/// cursor while live data re-sorts; settings rows by index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuState {
    /// Where Home is: the sidebar's Recent / Archive row or a collection.
    pub home_view: HomeView,
    pub layer: Layer,
    /// The sheet (`layer`) was opened from the canvas's rail and shows alone over the canvas, with
    /// no Hub list behind it; closing it closes the Hub (menu.js `S.only`). Cleared by
    /// [`MenuState::opened`].
    pub alone: bool,
    pub editing: Editing,
    pub ws: Option<ProjectId>,
    /// Waiting's selected request. Decisions answer only this one ([`pin`]).
    pub request: Option<String>,
    /// Cursor on the settings sheet's Permissions page (0 timeout, 1 choice, 2+ rules);
    /// in Waiting, the selected row's index, where the selection falls when its request leaves the
    /// list (menu.js `leave`: the next one slides into place).
    pub row: usize,
    /// The settings sheet's section, focus and keys sheet; the section outlives the sheet, which
    /// reopens on it.
    pub sheet: SheetState,
    /// Waiting's requests shown whole (`e`), by id.
    pub expanded: BTreeSet<String>,
    /// The request whose Copy button reads "Copied", and that copy's serial (from the toast
    /// counter, so a second copy shows again).
    pub copied: Option<(String, u64)>,
    /// The list's or Waiting's `?` keys sheet is up: only `?` and Esc work under it (menu.js
    /// 1044). The settings sheet keeps its own ([`SheetState::keys`]).
    pub keys: bool,
    /// The filter (menu.js `S.search`): None while closed; open, even empty, it is the top
    /// bar's field and Recent shows no day groups. Typed into while `editing` is `Filter`.
    pub filter: Option<String>,
    /// Deny-reason, model, collection-name or account-name text.
    pub text: String,
    /// The name of a new collection that the daemon refused while nothing could show it: for the
    /// field when it opens next.
    pub name_back: Option<String>,
    /// What was typed for a request that left, and the message that asked ([`Editing::Spill`]).
    pub spill: Option<(clerse_protocol::NodeId, String)>,
    /// The sidebar shows icons only (`[`, the chevron). A UI pref: persisted by the caller.
    pub sidebar_collapsed: bool,
    /// The window is under the 960 px break, where the sidebar shows icons unless the user opens
    /// it. Not the reducer's to change: the caller sets it from the window before a key or click.
    pub narrow: bool,
    /// The user opened the sidebar in a narrow window (menu.js `wideAnyway`): it shows labels
    /// there all the same, until it is collapsed again. Not persisted.
    pub wide_anyway: bool,
    /// Which side has the keyboard: the list or the sidebar.
    pub zone: Zone,
    /// The sidebar item the keyboard is on. None: the row of the location, where ctrl-h starts.
    pub side: Option<SideFocus>,
    /// The pointer moved since the last key (menu.js `!S.kbd`): the sidebar's focus mark hides
    /// until the next key.
    pub mouse: bool,
    /// The first key of a doubled command (`d d`, `< <`, `> >`) was pressed; any other key
    /// clears it.
    pub armed: Option<char>,
    /// The row next to the workspace `dd` archived: the cursor once that one leaves the list
    /// (not the first row).
    pub ws_next: Option<ProjectId>,
    /// Waiting's answers waiting out their undo window, oldest first (see [`Held`]).
    pub held: Vec<Held>,
    /// The answer `u` took back, for `ctrl-r`; any other Hub action clears it.
    pub unheld: Option<Held>,
    /// The toast ("undid archive clerse", "Inbox can't be deleted"); set it with [`MenuState::say`].
    /// The view shows it for its `TOAST_MS`; a key does not clear it.
    pub toast: Option<Toast>,
    /// A `d d` on a collection the daemon has not answered yet (see [`Deleting`]).
    pub deleting: Option<Deleting>,
    /// `space` marks and ended `v` ranges: canvases, so they outlive a filter and
    /// a change of location. Only canvases that are listed and not archived count ([`marks`]).
    pub marked: BTreeSet<ProjectId>,
    /// The live `v` range: the canvas it started on. Its rows run from there to the cursor in
    /// the list on screen; the status bar says "Range".
    pub range: Option<ProjectId>,
    /// `x`: the canvases waiting for `p`. Kept across locations (cut in Recent, paste in a
    /// collection); drawn faded.
    pub cut: BTreeSet<ProjectId>,
    /// The canvases a row drag is carrying, from [`Click::DragStart`] until its drop ([`drag`]).
    /// A drag released anywhere else leaves it set; the next drag start replaces it.
    pub drag: Option<BTreeSet<ProjectId>>,
    /// The `project.update_many` a move or an archive sent, with the marks and the cut it took:
    /// until the daemon answers, to give them back on a refusal ([`update_refused`]).
    pub taken: Option<(Call, marks::Picks)>,
    /// The Hub's `project.add`s (its New) waiting for the daemon's answer, oldest first, each
    /// with what the Hub knew when it sent it ([`begin_add`], [`add_answered`]).
    pub adding: VecDeque<(Call, Adding)>,
    /// The existing canvas a New found, opening once its toast has shown a while ([`added`]).
    pub opening: Option<Opening>,
    /// Toasts said so far: the next toast's serial.
    toasts: u64,
}

impl MenuState {
    /// Show `text` as the toast; it replaces the one showing (one toast at a time). Over
    /// Waiting it shows on the sheet's say line instead.
    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            serial: self.serial(),
        });
    }

    /// The answers that wait for their undo window to pass, in words.
    pub fn held_answers(&self) -> Option<String> {
        match &self.held[..] {
            [] => None,
            [h] => Some(format!("your answer to {}", name(&h.request, None))),
            all => Some(format!("{} answers", all.len())),
        }
    }

    /// The words of [`Self::spill`] once nobody types on; `shown`: the Hub is.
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

    /// A new serial for a toast or a copy.
    fn serial(&mut self) -> u64 {
        self.toasts += 1;
        self.toasts
    }

    #[cfg(test)]
    pub fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.text.as_str())
    }

    /// Close the timeout's choice and the Usage page's fields: what a key could still be going to
    /// while the keys have moved elsewhere (to the section list, under the keys sheet, off a
    /// closed sheet).
    pub fn drop_open_choice(&mut self) {
        self.sheet.when = None;
        self.sheet.adding = None;
        if matches!(self.editing, Editing::Account(_) | Editing::NewAccount(_)) {
            self.editing = Editing::None;
            self.text.clear();
        }
    }

    /// A sheet (Waiting, Settings) opens over the list: nothing under it keeps the keys (an open
    /// dropdown, the list's `?` sheet, a text field and its text), and an existing canvas still
    /// waiting out its toast stays shut (its open would close the sheet).
    pub(super) fn cover_list(&mut self) {
        self.drop_open_choice();
        self.keys = false;
        self.editing = Editing::None;
        self.text.clear();
        self.opening = None;
    }

    /// The Hub opened (menu.js `open()`): no half-typed filter or name, no sheet or open dropdown,
    /// no marks, range or cut, the list has the keyboard and the keyboard is in use. Archive goes
    /// back to Recent; a viewed collection stays (menu.js keeps `S.coll`).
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

/// Ticks (the view's 1 s ticker, [`due`]) a Waiting answer is held before it is sent.
pub const HOLD_TICKS: u8 = 5;

/// A Waiting answer (y / a / n / N) held for its undo window. A sent `permission.respond`
/// cannot be taken back (the daemon has no undo for it), so the Hub keeps the answer for
/// [`HOLD_TICKS`] seconds: `u` drops it, [`due`] sends it (sooner when the request's own
/// deadline is near). Lead default, open in docs/status/UNSETTLED.md.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub request: PermissionRequest,
    pub call: Call,
    /// "Allowed once", "Allowed always", "Denied".
    pub word: &'static str,
    pub ticks: u8,
}

/// One tick of the held answers (the view calls this every second): the calls to send now.
/// An answer goes out when its window ends, or when its request's deadline is under 2 s
/// away; one whose request is gone (answered on the canvas, timed out) is dropped.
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

/// Waiting requests as the Hub shows them: the held ones read as decided already.
fn waiting<'a>(live: &'a Live, st: &'a MenuState) -> impl Iterator<Item = &'a PermissionRequest> {
    live.pending
        .iter()
        .filter(|r| !st.held.iter().any(|h| h.request.request_id == r.request_id))
}

/// What a key asks the caller to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Leave the menu for this project's canvas, selecting `node` when given.
    Open {
        project: ProjectId,
        node: Option<NodeId>,
    },
    /// Send this call: `permission.respond` or `settings.set`. After a `settings.set` succeeds
    /// the caller stores the value in [`Live`].
    Send(Call),
    /// An undoable Hub action: send `redo` now and push the entry on the Hub's
    /// undo stack (`Model::act`).
    Do {
        label: String,
        undo: Vec<Call>,
        redo: Vec<Call>,
    },
    /// `u` / `ctrl-r` outside a text field: the Hub stack's undo / redo (`Model::undo/redo`).
    Undo,
    Redo,
    /// `ctrl-n` in the Hub: leave the menu for the canvas's add-by-path field.
    AddByPath,
    /// The folder picker for a new workspace (the view's `ctrl-o`); the Hub stays open, as it
    /// does for `ctrl-o` pressed there.
    PickFolder,
    /// The button beside the reason there is no daemon: stop the old one with what it runs, or try
    /// to start ours again.
    RestartDaemon,
    /// Waiting's `c`: put this text on the clipboard (the request as asked, not as laid out).
    Copy(String),
    /// Leave the menu.
    Close,
}

// ---- the scene ------------------------------------------------------------------------------

/// The menu scene for this state. A screen with one cursor when there is something to point
/// at; with an overlay open, the overlay holds the cursor and the screen behind has none.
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
    // Alone, the sheet has the canvas behind it, not the list.
    let screen = (!s.alone).then(|| screen(&cx, overlay.is_none()));
    MenuScene {
        backdrop: if overlay.is_some() {
            Backdrop::Live
        } else {
            Backdrop::None
        },
        screen,
        overlay,
        keys,
        // Waiting says it on its own line.
        toast: s.toast.clone().filter(|_| s.layer != Layer::Waiting),
    }
}

#[cfg(test)]
mod tests;
