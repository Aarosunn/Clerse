//! The menu on live data: protocol records → [`MenuScene`] (SPEC §7.7 is the spec), and the menu
//! keys (SPEC §7.3) as a pure reducer over [`MenuState`]. No gpui, no IO: the caller fills [`Live`]
//! from the daemon (`project.list`, one `node.list` per project, `events.subscribe` +
//! `control_request`s, `settings.get`) and performs the [`Action`] a key returns.
//!
//! SPEC §7.7 "Missing from the backend", here: collections → the table's Collection column shows
//! the workspace's free-text collection and the sidebar lists workspaces, not collections;
//! Starred, Archive and Trash are sidebar rows that filter Home (`v` cycles the view; `*` stars,
//! `z` archives, `dd` trashes the cursor workspace; trash is soft); Recent, Running → not in the
//! sidebar; agent → "Claude Code" for every row; "N live" chip → hidden (0); allow rules → only
//! the timeout rule, which is real; settings sheet → the timeout and the model only (misc-7's
//! other pages, toggles, per-tool timeouts and allow rules have no backend and are not drawn);
//! `global/claude_bin` is never shown. Gone with the H1 port batch (menu.js has none of them):
//! the command palette, the Suggested cards, the filter chips, the details card and its chat
//! list, and the `m` collection field.

use std::collections::{BTreeSet, HashMap};

use clerse_protocol::{
    Author, Call, DecidedPermission, Decision, ItemState, Node, NodeId, NodeStatus,
    PermissionOutcome, PermissionRequest, Project, ProjectId, Role, ToolCall,
};
use serde_json::{Value, json};

use crate::canvas::scene::{Dot, Span, WinKind};
use crate::derive::{
    attach_kind, edit_strings, file_name, relative_time, str_of, target, threads, title_of,
};
use crate::hub::model::*;
use crate::markdown;
use crate::state::{is_question, questions};

mod ctx;
mod home;
mod inbox;
mod keys;
mod parts;
mod settings;
mod ui;
use ctx::*;
use home::*;
use inbox::*;
use keys::*;
pub use keys::{key, pin, restore_on_open};
use parts::*;
use settings::*;
pub use ui::*;

/// Agent column and tag: the daemon has no provider field (SPEC §7.7).
pub const AGENT: &str = "Claude Code";
/// The daemon's default and clamp for `global/permission_timeout_secs` (`control/permissions.rs`).
pub const TIMEOUT_DEFAULT: u64 = 60;
pub const TIMEOUT_MAX: u64 = 86_400;
/// h / l on the timeout slider.
pub const TIMEOUT_STEP: u64 = 5;
/// Characters of a reply excerpt.
const EXCERPT: usize = 160;

/// Everything the menu shows, as the daemon reported it. The caller keeps it current.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    /// Every workspace, trashed ones included (the Home views filter on `state`).
    pub projects: Vec<Project>,
    /// The last `node.list` of each project (ADR 0004 "Known limits": other projects are a snapshot refreshed
    /// when the menu opens). A missing entry reads as a project with no nodes.
    pub nodes: HashMap<ProjectId, Vec<Node>>,
    /// `settings.get project:<id> ui.fork_heads` per project (ADR 0004 D6).
    pub fork_heads: HashMap<ProjectId, BTreeSet<NodeId>>,
    /// Pending requests across all projects.
    pub pending: Vec<PermissionRequest>,
    /// `global/permission_timeout_secs`; None = the daemon default.
    pub timeout_secs: Option<u64>,
    /// `global/model`; None or empty = claude's default.
    pub model: Option<String>,
    pub connected: bool,
    pub now_ms: i64,
    /// Answered requests (`inbox.list` + `permission_resolved`), newest first.
    pub decided: Vec<DecidedPermission>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuScreen {
    #[default]
    Home,
    Inbox,
}

/// Which workspaces Home lists: the sidebar's Home, Starred, Archive and Trash rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeView {
    #[default]
    All,
    Starred,
    Archive,
    Trash,
}

impl HomeView {
    fn next(self) -> Self {
        match self {
            HomeView::All => HomeView::Starred,
            HomeView::Starred => HomeView::Archive,
            HomeView::Archive => HomeView::Trash,
            HomeView::Trash => HomeView::All,
        }
    }

    fn passes(self, p: &Project) -> bool {
        match self {
            HomeView::All => p.state == ItemState::Active,
            HomeView::Starred => p.starred && p.state != ItemState::Trashed,
            HomeView::Archive => p.state == ItemState::Archived,
            HomeView::Trash => p.state == ItemState::Trashed,
        }
    }

    fn label(self) -> &'static str {
        match self {
            HomeView::All => "Home",
            HomeView::Starred => "Starred",
            HomeView::Archive => "Archive",
            HomeView::Trash => "Trash",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    #[default]
    None,
    Settings,
}

/// Which text field takes typed characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Editing {
    #[default]
    None,
    /// `/` on a list.
    Filter,
    /// `N` in the inbox: the reason sent with the deny.
    Why,
    /// Enter on the model row of the settings sheet.
    Model,
}

/// Where the menu cursor is. Workspaces and requests are held by id, so a row stays under the
/// cursor while live data re-sorts; settings rows by index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuState {
    pub screen: MenuScreen,
    /// Which workspaces Home and the workspace column list (`v`).
    pub home_view: HomeView,
    pub layer: Layer,
    pub editing: Editing,
    pub ws: Option<ProjectId>,
    pub request: Option<String>,
    /// Cursor in the settings sheet (0 timeout, 1 model).
    pub row: usize,
    pub filter: String,
    /// Deny-reason or model text.
    pub text: String,
    /// The sidebar shows icons only (`b`, the chevron). A UI pref: persisted by the caller.
    pub sidebar_collapsed: bool,
    /// UI-only controls: sort, model pick (see `ui`).
    pub ui: MenuUi,
    /// The first `d` of `dd` (trash) was pressed; any other key clears it.
    pub pending_d: bool,
    /// The row next to the workspace `dd` / `z` acted on: the cursor once that one leaves the
    /// list (not the first row).
    pub ws_next: Option<ProjectId>,
    /// The inbox chip that filters the pending list: a request kind ("Command"), None = All.
    pub ikind: Option<&'static str>,
    /// "Decided today" is expanded.
    pub decided_open: bool,
    /// Inbox answers waiting out their undo window, oldest first (see [`Held`]).
    pub held: Vec<Held>,
    /// The answer `u` took back, for `ctrl-r`; any other Hub action clears it.
    pub unheld: Option<Held>,
    /// One-line notice in the status line ("undid trash clerse"); cleared by the next key.
    pub toast: Option<String>,
}

impl MenuState {
    pub fn new(screen: MenuScreen) -> Self {
        Self {
            screen,
            ..Self::default()
        }
    }
}

/// Ticks (the view's 1 s ticker, [`due`]) an inbox answer is held before it is sent.
pub const HOLD_TICKS: u8 = 5;

/// An inbox answer (y / a / n / N) held for its undo window. A sent `permission.respond`
/// cannot be taken back (the daemon has no undo for it), so the Hub keeps the answer for
/// [`HOLD_TICKS`] seconds: `u` drops it, [`due`] sends it (sooner when the request's own
/// deadline is near). Lead default, logged in docs/status/HUMAN.md.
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
        if h.ticks == 0 || r.deadline_ms - now_ms < 2000 {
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
    /// An undoable Hub action (V010-SPEC 3): send `redo` now and push the entry on the Hub's
    /// undo stack (`Model::act`).
    Do {
        label: String,
        undo: Vec<Call>,
        redo: Vec<Call>,
    },
    /// `u` / `ctrl-r` outside a text field: the Hub stack's undo / redo (`Model::undo/redo`).
    Undo,
    Redo,
    /// Leave the menu, then run these canvas keys as if pressed there (`ctrl-n` in the Hub).
    Run(&'static [&'static str]),
    /// The folder picker for a new workspace (the view's `ctrl-o`); the Hub stays open, as it
    /// does for `ctrl-o` pressed there.
    PickFolder,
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
        Layer::Settings => Some(Overlay::Settings(Box::new(settings(live, s)))),
    };
    let screen = Some(screen(&cx, overlay.is_none()));
    MenuScene {
        backdrop: if overlay.is_some() {
            Backdrop::Live
        } else {
            Backdrop::None
        },
        screen,
        overlay,
    }
}

#[cfg(test)]
mod tests;
