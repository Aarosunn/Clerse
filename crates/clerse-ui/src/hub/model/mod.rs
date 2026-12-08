//! What the menu screens and the settings overlay show (menu-1, misc-6, misc-7; the misc-5
//! command palette and menu-4's Organize went in the H1 port batch: menu.js has neither; menu-1's
//! Suggested cards, filter chips and details card went with them). Pure data, no gpui:
//! plain structs, one per thing the mockups draw, shaped so a view maps them onto
//! `clerse_theme::components::{menu, list, controls, basic}` without logic. Text is transcribed
//! from design/menu/*.png and design/misc/*.png (menu-2, menu-3 and misc-5 removed 2026-12-07; in
//! git history).
//!
//! Accent rule (`clerse_theme` crate doc): solid accent appears once per screen. Every element that can carry it
//! has a `cursor` flag; [`MenuScene::validate`] checks exactly one is set across main, side and
//! overlay. The settings sheet is the exception in how it looks, not in count: its highlighted
//! card is a strong accent outline (`SliderSetting::focused`), counted as that screen's one.

use crate::canvas::scene::{Dot, Span};

/// Icon kinds the menu screens use. 1:1 with `clerse_theme::Icon` except where noted on the
/// variant (no theme icon yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Clock,
    /// Circle with "!": Waiting on you, Permissions.
    Alert,
    Archive,
    Folder,
    FolderOpen,
    /// Plain file (settings.toml).
    File,
    /// File with text lines (CLAUDE.md, PDFs).
    FileText,
    Diff,
    Terminal,
    Search,
    Check,
    /// Circle with "i" (rules, About). No theme icon yet.
    Info,
    Message,
    Note,
    /// Two linked boxes: Open branch map, Canvas, Fork DAG.
    Workflow,
    Gear,
    Server,
    List,
    PanelTop,
    /// "New collection".
    Plus,
}

/// What is behind an overlay. `None` for a full screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    None,
    /// misc-7: the menu-1 screen, dimmed.
    Menu1,
    /// Live data (`hub::live`): the overlay sits over the live `screen`.
    Live,
}

/// Button look: `Raised` is the grey filled one (focused primary), `Danger` red text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnStyle {
    Raised,
    Ghost,
    Danger,
}

/// A button with its keycap: "↵ Open", "m Move to".
#[derive(Debug, Clone, PartialEq)]
pub struct Btn {
    pub key: String,
    pub label: String,
    pub style: BtnStyle,
}

/// A key hint: `keys` holds space-separated keycaps ("j k"), `label` the action. Same shape as
/// `status_line`'s `(keys, action)` pairs.
#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub keys: String,
    pub label: String,
}

/// An inbox kind chip: All 4, Commands 2, Edits 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    pub label: String,
    pub count: Option<u32>,
    pub glyph: Option<Glyph>,
    pub selected: bool,
}

/// An open dropdown: its rows `(label, chosen)` and the cursor row.
#[derive(Debug, Clone, PartialEq)]
pub struct DropMenu {
    pub rows: Vec<(String, bool)>,
    pub cursor: usize,
}

/// A section label with an optional count and unit: "Recent chats 16", "Changes in this
/// chat 2 files".
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub label: String,
    pub count: Option<u32>,
    pub unit: Option<String>,
}

/// Right-hand part of a file row.
#[derive(Debug, Clone, PartialEq)]
pub enum RowMeta {
    None,
    Text(String),
    /// "+38 −12": additions, deletions.
    Delta(u32, u32),
}

/// A file in a list: diff, terminal run, PDF. `hint` is the dim text after the name (a path,
/// "14 passed").
#[derive(Debug, Clone, PartialEq)]
pub struct FileRow {
    pub glyph: Glyph,
    pub name: String,
    pub hint: Option<String>,
    pub meta: RowMeta,
}

// ---- shell ----------------------------------------------------------------------------------

/// One sidebar (or settings nav) row. `alert`: the count is drawn in the waiting colour.
#[derive(Debug, Clone, PartialEq)]
pub struct NavRow {
    pub glyph: Glyph,
    pub label: String,
    pub count: Option<u32>,
    pub alert: bool,
    /// The grey pill: the row of the location shown (menu.js `cur`); not the accent.
    pub current: bool,
}

/// A sidebar control the keyboard can focus (menu.js `sbItems`), top to bottom: New, the nav
/// rows, each collection, New collection, Waiting, Canvas, the daemon card. Indices are into
/// [`Sidebar::nav`] and [`Sidebar::collections`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SideItem {
    New,
    Nav(usize),
    Collection(usize),
    AddCollection,
    Waiting,
    Canvas,
    Daemon,
}

/// The Hub sidebar (hub-spec 2, menu.js `sidebarRaw`).
#[derive(Debug, Clone, PartialEq)]
pub struct Sidebar {
    /// The "New" button.
    pub new_label: String,
    /// Recent and Archive.
    pub nav: Vec<NavRow>,
    /// "Collections".
    pub collections_header: String,
    /// One row per collection, in list order (the Inbox first), each with its count.
    pub collections: Vec<NavRow>,
    /// "New collection": the last row of the list; it opens the name field.
    pub add_collection: String,
    /// The name field, slid in above "New collection" while it is open: the text typed so far.
    pub name_field: Option<String>,
    /// "Waiting": pinned under the scrolling rows; its count is a badge, not text.
    pub waiting: NavRow,
    /// "Canvas": the row under it, back to the canvas.
    pub canvas_label: String,
    /// There is no canvas to go back to: the Canvas row is dimmed and a click says so.
    pub canvas_off: bool,
    /// The user's collapse choice (`[` / the chevron); a narrow window collapses too, unless
    /// `wide_anyway`.
    pub collapsed: bool,
    /// The user opened the sidebar in a window narrow enough to force icons (menu.js
    /// `wideAnyway`): it shows labels there all the same.
    pub wide_anyway: bool,
    /// The sidebar's keyboard focus (ctrl-h), drawn only while the keyboard is in use.
    pub focus: Option<SideItem>,
    /// The daemon card: "Daemon running" and "{n} canvases, {m} chats".
    pub daemon: String,
    pub daemon_detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopBar {
    /// "Search Recent", "Search Clerse": the location, or the typed filter.
    pub search_placeholder: String,
    /// A keycap at the box's right end (the live Hub has none, as menu.js).
    pub search_key: Option<String>,
    /// "4 live" chip: the number of running sessions.
    pub live: u32,
}

/// Yazi-style status line: location, position, sort or extra text, key hints.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusLine {
    pub location: String,
    pub position: String,
    pub extra: String,
    pub hints: Vec<Hint>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shell {
    pub top: TopBar,
    pub sidebar: Sidebar,
    pub status: StatusLine,
}

// ---- tables ---------------------------------------------------------------------------------

/// Table cell, same variants as `menu::Cell` in the theme.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Mono(String),
    Status(Dot, String),
    TwoLine(String, String),
    Empty,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
}

/// A workspace row of the "All workspaces" table. `cursor`: solid accent; `marked`: left bar,
/// tint, filled checkbox.
#[derive(Debug, Clone, PartialEq)]
pub struct WsRow {
    pub name: String,
    pub collection: String,
    pub threads: u32,
    pub agent: String,
    pub last_active: String,
    /// Dot and word ("waiting on you", "running"); None for idle workspaces.
    pub status: Option<(Dot, String)>,
    pub marked: bool,
    pub cursor: bool,
}

impl WsRow {
    /// The cells after the name, in column order: collection, chats, last active, status.
    pub fn cells(&self) -> Vec<Cell> {
        vec![
            Cell::Text(self.collection.clone()),
            Cell::Mono(self.threads.to_string()),
            Cell::Mono(self.last_active.clone()),
            match &self.status {
                Some((d, w)) => Cell::Status(*d, w.clone()),
                None => Cell::Empty,
            },
        ]
    }
}

/// Rows under an optional header ("Today 6"). The Home table has one group without a header.
#[derive(Debug, Clone, PartialEq)]
pub struct WsGroup {
    pub header: Option<(String, u32)>,
    pub rows: Vec<WsRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsTable {
    pub columns: Vec<Column>,
    /// The column drawn bright with a chevron.
    pub sorted: usize,
    /// Chevron up: sorted smallest first.
    pub asc: bool,
    /// Leading checkbox column (marking rows; none on live data yet).
    pub checkbox: bool,
    /// The cursor row is drawn quiet (grey, not the accent): the sidebar has the keyboard focus
    /// (menu.js `.sbfoc .cm-tr.cur`). It is still the list's cursor.
    pub quiet: bool,
    pub groups: Vec<WsGroup>,
}

impl WsTable {
    pub fn rows(&self) -> impl Iterator<Item = &WsRow> {
        self.groups.iter().flat_map(|g| g.rows.iter())
    }
}

// ---- main bodies ------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Home {
    pub title: String,
    /// "All workspaces 13".
    pub table_head: Head,
    pub table: WsTable,
}

/// A pending approval row.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingRow {
    pub glyph: Glyph,
    /// Mono: the command, "Edit ~/.config/...", "Fetch wiki...".
    pub command: String,
    /// "clerse / Permission timeouts, Claude Code".
    pub sub: String,
    /// "0:41".
    pub left: String,
    pub cursor: bool,
}

/// How a request was decided. `Rule` is drawn quiet grey, the others green / red with a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    Rule,
    Denied,
}

/// A decided request: the "Decided today" rows (`workspace` set) and "Earlier in this chat"
/// rows (`workspace` None, word after the command).
#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub verdict: Verdict,
    pub word: String,
    pub command: String,
    pub workspace: Option<String>,
    pub time: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inbox {
    /// "Waiting on you 4".
    pub head: Head,
    /// All 4, Commands 2, Edits 1, Network 1.
    pub filters: Vec<Chip>,
    pub pending_label: String,
    pub pending: Vec<PendingRow>,
    /// "Decided today 6".
    pub decided_head: Head,
    pub decided: Vec<Decided>,
    /// The decided rows show; `decided_head` is a "Decided today · n ▸" line that toggles them.
    pub decided_open: bool,
    /// Title and line shown when no pending row is left ("Nothing is waiting on you").
    pub empty: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Main {
    Home(Home),
    Inbox(Inbox),
}

// ---- side cards ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct RuleRow {
    pub glyph: Glyph,
    pub spans: Vec<Span>,
}

/// misc-6: the request detail.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestPane {
    /// "clerse / Permission timeouts".
    pub path: Vec<String>,
    pub left: String,
    pub title: String,
    /// Fraction of the countdown bar still filled (41 of 60 s).
    pub fraction: f32,
    pub command: String,
    pub said_label: String,
    pub said: Vec<Span>,
    /// "Changes in this chat 2 files".
    pub changes_head: Head,
    pub changes: Vec<FileRow>,
    pub rules_label: String,
    pub rules: Vec<RuleRow>,
    /// Decision buttons, one inner vec per line.
    pub buttons: Vec<Vec<Btn>>,
    /// "Earlier in this chat 3".
    pub earlier_head: Head,
    pub earlier: Vec<Decided>,
    /// "Deny and tell Claude why": the message being typed (`N`), None when not typing.
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Side {
    Request(RequestPane),
}

// ---- overlays -----------------------------------------------------------------------------------

/// A slider setting: the highlighted card of misc-7.
#[derive(Debug, Clone, PartialEq)]
pub struct SliderSetting {
    pub label: String,
    pub description: String,
    pub min: u32,
    pub max: u32,
    pub value: u32,
    pub unit: String,
    /// Keyboard focus: strong accent outline.
    pub focused: bool,
}

impl SliderSetting {
    /// Knob position along the track, 0..=1.
    pub fn fraction(&self) -> f32 {
        (self.value - self.min) as f32 / (self.max - self.min) as f32
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DropdownSetting {
    pub label: String,
    pub description: String,
    pub value: String,
}

/// A free-text setting edited in place (live `global/model`). `value` is the typed text while
/// `editing`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSetting {
    pub label: String,
    pub description: String,
    pub value: String,
    pub editing: bool,
    /// Keyboard focus: strong accent outline, like `SliderSetting::focused`.
    pub focused: bool,
    /// The model dropdown, when open (UI-only).
    pub menu: Option<DropMenu>,
}

/// "Per-tool timeouts" / "Always allow": a labelled card of `(mono name, dim right)` rows
/// ending in an "Add ..." row.
#[derive(Debug, Clone, PartialEq)]
pub struct PairList {
    pub label: String,
    pub rows: Vec<(String, String)>,
    pub add: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toggle {
    pub label: String,
    pub on: bool,
}

/// misc-7: the Permissions page of the settings sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub search_placeholder: String,
    pub nav: Vec<NavRow>,
    pub title: String,
    pub subtitle: String,
    /// A section with nothing to set: the sheet shows the title and "Nothing to set yet".
    pub empty: bool,
    pub timeout: SliderSetting,
    pub when_passes: DropdownSetting,
    /// Live only: the `global/model` row under the timeout.
    pub model: Option<TextSetting>,
    pub tool_timeouts: PairList,
    pub always_allow: PairList,
    pub toggles: Vec<Toggle>,
    /// "Saved to" and the mono path.
    pub saved_to: String,
    pub hints: Vec<Hint>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Settings(Box<Settings>),
}

// ---- scene ------------------------------------------------------------------------------------

/// A full menu screen: shell, main body, optional side card (the inbox's request pane).
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub shell: Shell,
    pub main: Main,
    pub side: Option<Side>,
}

/// A one-line notice floating over the bottom of the Hub (hub-spec 0): it shows for
/// [`TOAST_MS`] from when the view first draws it. `serial` tells two toasts with the same
/// text apart, so a repeated notice shows again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    pub serial: u64,
}

/// How long a toast stays up (menu.js `hubToast`).
pub const TOAST_MS: u64 = 2200;

/// Everything one menu or overlay screen shows. A full screen has `screen` and no overlay; an
/// overlay scene has `overlay` and a `backdrop` naming what is dimmed behind it (the backdrop is
/// loaded by its own name, not duplicated here).
#[derive(Debug, Clone, PartialEq)]
pub struct MenuScene {
    pub backdrop: Backdrop,
    pub screen: Option<Screen>,
    pub overlay: Option<Overlay>,
    /// The toast, over whatever shows.
    pub toast: Option<Toast>,
}

mod validate;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_fraction_is_position_in_range() {
        let s = SliderSetting {
            label: "t".into(),
            description: String::new(),
            min: 10,
            max: 120,
            value: 60,
            unit: "s".into(),
            focused: true,
        };
        assert!((s.fraction() - 50.0 / 110.0).abs() < 1e-6);
    }

    #[test]
    fn empty_scene_is_invalid() {
        let s = MenuScene {
            backdrop: Backdrop::None,
            screen: None,
            overlay: None,
            toast: None,
        };
        assert!(s.validate().is_err());
    }
}
