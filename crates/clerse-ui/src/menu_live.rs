//! The menu on live data: protocol records → [`MenuScene`] (SPEC §7.7 is the spec), and the menu
//! keys (SPEC §7.3) as a pure reducer over [`MenuState`]. No gpui, no IO: the caller fills [`Live`]
//! from the daemon (`project.list`, one `node.list` per project, `events.subscribe` +
//! `control_request`s, `settings.get`) and performs the [`Action`] a key returns.
//!
//! SPEC §7.7 "Missing from the backend", here: collections → the table's Collection column shows
//! the workspace's free-text collection (`m` sets it) and the sidebar lists workspaces, not
//! collections; Starred, Archive and Trash are sidebar rows that filter Home (`v` cycles the view;
//! `*` stars, `z` archives, `D` trashes the cursor workspace, or the chat under the cursor in the
//! chats column; `m` sets a workspace's collection; trash is soft); Recent, Running → not in the
//! sidebar; agent → "Claude Code" for every row; "N live" chip →
//! hidden (0); decision history ("Decided today", "Earlier in this thread") → empty; allow rules
//! → only the timeout rule, which is real; notes, PDFs, diagrams, Notes/Archive folders,
//! CLAUDE.md rows → omitted; home filter chips → omitted (no behaviour); settings sheet → the
//! timeout and the model only (misc-7's other pages, toggles, per-tool timeouts and allow rules
//! have no backend and are not drawn); `global/claude_bin` is never shown.

use std::collections::{BTreeSet, HashMap};

use clerse_protocol::{
    Author, Call, DecidedPermission, Decision, ItemState, Node, NodeId, NodeStatus,
    PermissionOutcome, PermissionRequest, Project, ProjectId, Role, ToolCall,
};
use serde_json::{Value, json};

use crate::derive::{
    attach_kind, edit_strings, file_name, format_duration, relative_time, str_of, target, threads,
    title_of,
};
use crate::markdown;
use crate::menu::*;
use crate::scene::{Dot, Span, WinKind};
use crate::state::{is_question, questions};

mod ctx;
mod home;
mod inbox;
mod keys;
mod palette;
mod parts;
mod settings;
mod ui;
use ctx::*;
use home::*;
use inbox::*;
use keys::*;
pub use keys::{key, pin, restore_on_open};
use palette::*;
use parts::*;
use settings::*;
pub use ui::*;

/// Agent column and tag: the daemon has no provider field (SPEC §7.7).
pub const AGENT: &str = "Claude Code";
/// The daemon's default and clamp for `global/permission_timeout_secs` (`permissions.rs`).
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
    /// The workspace whose canvas is behind the Hub (its chat list reads "Chats on this canvas").
    pub current: Option<ProjectId>,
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
    Palette,
    Settings,
}

/// Which text field takes typed characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Editing {
    #[default]
    None,
    /// `/` on a list.
    Filter,
    /// The palette input (always on while the palette is open).
    Palette,
    /// `N` in the inbox: the reason sent with the deny.
    Why,
    /// Enter on the model row of the settings sheet.
    Model,
    /// `m` on a workspace: its collection (free text; empty clears).
    Collection,
}

/// Where the menu cursor is. Workspaces, threads and requests are held by id, so a row stays
/// under the cursor while live data re-sorts; file cards, palette rows and settings rows by index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuState {
    pub screen: MenuScreen,
    /// Which workspaces Home and the workspace column list (`v`).
    pub home_view: HomeView,
    pub layer: Layer,
    pub editing: Editing,
    pub ws: Option<ProjectId>,
    /// The cursor is in the details card's chat list (`l` in, `h` / Esc out), not the table.
    pub chats: bool,
    /// The chat (its root node) under the chat-list cursor.
    pub thread: Option<NodeId>,
    pub request: Option<String>,
    /// Cursor in the palette or the settings sheet (0 timeout, 1 model).
    pub row: usize,
    pub filter: String,
    /// Palette, deny-reason or model text.
    pub text: String,
    /// The sidebar shows icons only (`b`, the chevron). A UI pref: persisted by the caller.
    pub sidebar_collapsed: bool,
    /// The side card is a 40 px strip (`i`, its chevron). A UI pref, persisted like the sidebar's.
    pub details_collapsed: bool,
    /// The suggested cards on Home are hidden (`p`, the label). A UI pref.
    pub suggested_collapsed: bool,
    /// UI-only controls: sort, filter dropdowns, side-card tab, model pick (see `ui`).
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
    /// The palette was opened from another surface (the rail's Search): no Hub screen is drawn
    /// behind it, and Esc goes back to that surface. Running a command clears it.
    pub palette_only: bool,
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
/// deadline is near). Lead default, logged in docs/HUMAN.md.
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
    /// Leave the menu for this project's canvas (or reader), selecting `node` when given.
    Open {
        project: ProjectId,
        node: Option<NodeId>,
        reader: bool,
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
    /// Leave the menu, then run these canvas keys as if pressed there (palette canvas
    /// commands): some are model keys, some are the view's own (camera, minimap).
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
        Layer::Palette => Some(Overlay::Palette(palette(&cx))),
        Layer::Settings => Some(Overlay::Settings(Box::new(settings(live, s)))),
    };
    // The palette over another surface: no screen, so the view draws over the canvas behind.
    let over_surface = s.palette_only && s.layer == Layer::Palette;
    let screen = (!over_surface).then(|| screen(&cx, overlay.is_none()));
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
