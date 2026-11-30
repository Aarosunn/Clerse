//! What the menu screens and the three overlays show (menu-1..4, misc-5..7). Pure data, no gpui:
//! plain structs, one per thing the mockups draw, shaped so a view maps them onto
//! `clerse_theme::components::{menu, list, controls, basic}` without logic. Text is transcribed
//! from design/menu/*.png and design/misc/*.png.
//!
//! Accent rule (HANDOFF): solid accent appears once per screen. Every element that can carry it
//! has a `cursor` flag; [`MenuScene::validate`] checks exactly one is set across main, side and
//! overlay. The settings sheet is the exception in how it looks, not in count: its highlighted
//! card is a strong accent outline (`SliderSetting::focused`), counted as that screen's one.

use crate::reader::TermSpan;
use crate::scene::{Dot, Span};

/// Icon kinds the menu screens use. 1:1 with `clerse_theme::Icon` except where noted on the
/// variant (no theme icon yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Home,
    Clock,
    Star,
    Running,
    /// Circle with "!": Waiting on you, Permissions.
    Alert,
    Archive,
    Trash,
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
    X,
    Plus,
    /// Circle with "i" (rules, About). No theme icon yet.
    Info,
    /// Funnel ("All chats"). No theme icon yet.
    Filter,
    Message,
    Note,
    Branch,
    ChevronDown,
    /// Two linked boxes: Open branch map, Canvas, Fork DAG.
    Workflow,
    FolderTree,
    Refresh,
    Gear,
    Server,
    List,
    PanelTop,
}

/// What is behind an overlay. `None` for a full screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    None,
    /// misc-5: the canvas-1 scene, dimmed.
    Canvas1,
    /// misc-7: the menu-1 screen, dimmed.
    Menu1,
    /// Live data (`menu_live`): the overlay sits over `screen` when there is one, else over
    /// whatever the caller draws behind (the canvas).
    Live,
}

/// The view switch in the top bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    List,
    Grid,
    Columns,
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

/// A filter or sort chip, also the kind filters and the "Group by chat" dropdown.
#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    pub label: String,
    pub count: Option<u32>,
    pub glyph: Option<Glyph>,
    pub dropdown: bool,
    pub selected: bool,
}

/// Small label chip in the thread preview ("Opus 5.5"). `delta` draws "+42 −5" in green / red.
#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    pub text: String,
    pub delta: bool,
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

/// Key / value row of a details pane.
#[derive(Debug, Clone, PartialEq)]
pub struct Kv {
    pub key: String,
    pub value: String,
    pub mono: bool,
}

/// Tabs under a side card title; `selected` indexes `items`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tabs {
    pub items: Vec<String>,
    pub selected: usize,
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

/// A chat in a list: agent mark, name, optional dim note, mono right-hand text ("waiting",
/// "1 h", "4 min").
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadRow {
    /// Drives the waiting colour of `right`; the row itself leads with the agent's mark.
    pub dot: Dot,
    pub agent: String,
    pub name: String,
    pub note: Option<String>,
    pub right: String,
}

// ---- shell ----------------------------------------------------------------------------------

/// One sidebar (or settings nav) row. `alert`: the count is drawn in the waiting colour.
#[derive(Debug, Clone, PartialEq)]
pub struct NavRow {
    pub glyph: Glyph,
    pub label: String,
    pub count: Option<u32>,
    pub alert: bool,
    /// The grey pill; not the accent.
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sidebar {
    /// The "New" button.
    pub new_label: String,
    pub nav: Vec<NavRow>,
    /// "Collections" (drawn with a + at the right).
    pub collections_header: String,
    pub collections: Vec<NavRow>,
    /// "Waiting on you": pinned under the scrolling rows; its count is a badge, not text.
    pub waiting: NavRow,
    /// "Canvas": the row under it, back to the canvas.
    pub canvas_label: String,
    /// The user's collapse choice (`b` / the chevron); a narrow window collapses regardless.
    pub collapsed: bool,
    /// Daemon footer: "Daemon running" / "13 workspaces, 81 chats" / "sample data".
    pub daemon: String,
    pub daemon_detail: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopBar {
    pub search_placeholder: String,
    pub search_key: String,
    /// "4 live" chip: the number of running sessions.
    pub live: u32,
    pub view: ViewMode,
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
    /// Leading checkbox column (organize).
    pub checkbox: bool,
    pub groups: Vec<WsGroup>,
}

impl WsTable {
    pub fn rows(&self) -> impl Iterator<Item = &WsRow> {
        self.groups.iter().flat_map(|g| g.rows.iter())
    }
}

// ---- main bodies ------------------------------------------------------------------------------

/// A suggested card: a chat to pick up (a click opens it).
#[derive(Debug, Clone, PartialEq)]
pub struct Pickup {
    pub workspace: String,
    pub collection: String,
    pub dot: Dot,
    pub title: String,
    pub body: Vec<Span>,
    pub status: String,
    pub time: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Home {
    pub title: String,
    pub filters: Vec<Chip>,
    /// The open dropdown of a filter chip: the chip's index and its rows.
    pub menu: Option<(usize, DropMenu)>,
    pub pickup_label: String,
    pub pickups: Vec<Pickup>,
    /// The suggested cards are shown (`p`, the label's chevron).
    pub pickups_open: bool,
    /// "All workspaces 13".
    pub table_head: Head,
    pub table: WsTable,
}

/// One row of a Miller column. `elbow`: a branch thread, drawn indented under its parent with
/// an elbow line. `current`: the grey pill (the path you came through); `cursor`: solid accent.
#[derive(Debug, Clone, PartialEq)]
pub struct MillerRow {
    pub glyph: Option<Glyph>,
    pub dot: Dot,
    pub label: String,
    /// Mono, right-aligned: a count, "4 min", "Nov 24", "denied", "2.1k".
    pub meta: String,
    pub indent: u32,
    pub elbow: bool,
    pub current: bool,
    pub cursor: bool,
    /// Label drawn dimmer (a denied branch).
    pub dim: bool,
    /// A hairline above the row (files after folders).
    pub rule_above: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MillerColumn {
    pub rows: Vec<MillerRow>,
}

/// The inline permission card in the preview.
#[derive(Debug, Clone, PartialEq)]
pub struct PermCard {
    pub title: String,
    /// "41 s left".
    pub left: String,
    pub command: String,
    pub buttons: Vec<Btn>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BranchRow {
    pub dot: Dot,
    pub name: String,
    pub note: String,
    pub right: String,
}

/// The right-most Miller pane: the thread under the cursor.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadPreview {
    pub title: String,
    pub tags: Vec<Tag>,
    pub you: String,
    pub claude: Vec<Span>,
    /// None when the thread has no pending request.
    pub permission: Option<PermCard>,
    pub attached_head: Head,
    pub attached: Vec<FileRow>,
    pub branches_head: Head,
    pub branches: Vec<BranchRow>,
    pub footer: Vec<Btn>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Columns {
    /// "Clerse / clerse / Chats": the last segment is the bright one.
    pub path: Vec<String>,
    pub chips: Vec<Chip>,
    pub columns: Vec<MillerColumn>,
    pub preview: ThreadPreview,
}

/// Kind of a diff preview line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Hunk,
    Added,
    Removed,
    Context,
}

/// One line of a diff preview, without its +/- marker.
#[derive(Debug, Clone, PartialEq)]
pub struct PLine {
    pub kind: LineKind,
    pub text: String,
}

/// What a file card previews.
#[derive(Debug, Clone, PartialEq)]
pub enum Preview {
    Diff(Vec<PLine>),
    /// Reuses the reader's terminal spans (dim, normal, bright, ok).
    Terminal(Vec<Vec<TermSpan>>),
    Note {
        title: String,
        text: String,
    },
    /// A page: grey title bar and text lines. Drawn the same for every PDF.
    Pdf,
    /// Three linked boxes in a row and one branch box below, joined by an orange elbow. Drawn
    /// the same for every diagram; the boxes carry no text.
    Diagram,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileCard {
    pub preview: Preview,
    pub glyph: Glyph,
    pub name: String,
    /// "+38 −12", "14 passed", "12 pages", "note", "diagram" (mono).
    pub meta: String,
    pub cursor: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileGroup {
    pub dot: Dot,
    pub label: String,
    pub count: u32,
    pub cards: Vec<FileCard>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Files {
    pub path: Vec<String>,
    /// "Group by chat".
    pub group: Chip,
    /// All 23, Diffs 9, Terminal 6, PDFs 2, Diagrams 3, Notes 3.
    pub kinds: Vec<Chip>,
    pub groups: Vec<FileGroup>,
}

/// The selection bar that replaces the header while rows are marked.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionBar {
    pub count: u32,
    /// First is the focused, raised one.
    pub actions: Vec<Btn>,
    /// "ctrl a" "Select all".
    pub trailing: Hint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Organize {
    pub selection: SelectionBar,
    pub head: Head,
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
    /// "Command", "Edit", "Network".
    pub kind: String,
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
    /// "Time left" dropdown at the right.
    pub sort: Chip,
    pub pending_label: String,
    pub pending: Vec<PendingRow>,
    /// "Decided today 6".
    pub decided_head: Head,
    pub decided: Vec<Decided>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Main {
    Home(Home),
    Columns(Columns),
    Files(Files),
    Organize(Organize),
    Inbox(Inbox),
}

// ---- side cards ---------------------------------------------------------------------------------

/// menu-1: workspace details.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceCard {
    pub title: String,
    pub path: String,
    pub tabs: Tabs,
    /// "Recent chats 16": more than the rows shown.
    pub recent_head: Head,
    pub recent: Vec<ThreadRow>,
    pub details: Vec<Kv>,
    /// "Latest files 23": more than the rows shown.
    pub latest_head: Head,
    pub latest: Vec<FileRow>,
    pub footer: Vec<Btn>,
}

/// The diff in the file preview: header "Turn 7  +38 −12" over hunks.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffCard {
    pub title: String,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<PLine>,
}

/// menu-3: file preview.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePane {
    pub glyph: Glyph,
    pub title: String,
    pub path: String,
    pub tabs: Tabs,
    pub diff: DiffCard,
    pub details: Vec<Kv>,
    pub footer: Vec<Btn>,
}

/// A text field: placeholder, caret, keycap at the right.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub placeholder: String,
    pub caret: bool,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRow {
    pub name: String,
    pub count: u32,
    pub cursor: bool,
}

/// "School after the move" row; `note` is "already here" / "moving in".
#[derive(Debug, Clone, PartialEq)]
pub struct AfterRow {
    pub name: String,
    pub note: String,
}

/// menu-4: the Move panel.
#[derive(Debug, Clone, PartialEq)]
pub struct MovePanel {
    pub title: String,
    /// The marked workspaces and the collection each is in now.
    pub items: Vec<(String, String)>,
    pub filter: Field,
    pub collections_label: String,
    pub collections: Vec<CollectionRow>,
    pub new_collection: String,
    /// "School after the move 4".
    pub after_head: Head,
    pub after: Vec<AfterRow>,
    pub footer: Vec<Btn>,
}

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
    Workspace(WorkspaceCard),
    File(FilePane),
    Move(MovePanel),
    Request(RequestPane),
}

// ---- overlays -----------------------------------------------------------------------------------

/// A command palette row. `matched` is the byte range of the typed text inside `label`
/// (drawn bold); `hint` is the dim text after the label.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteRow {
    pub glyph: Glyph,
    pub label: String,
    pub matched: Option<(usize, usize)>,
    pub hint: Option<String>,
    /// Right-hand keycaps, one cap each ("ctrl", "b").
    pub keys: Vec<String>,
    pub cursor: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaletteGroup {
    pub label: String,
    pub rows: Vec<PaletteRow>,
}

/// misc-5.
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    /// "Permission timeouts, turn 12".
    pub scope: String,
    pub typed: String,
    /// The "esc" keycap at the right of the input.
    pub esc: String,
    pub groups: Vec<PaletteGroup>,
    /// "↵ run", "tab more options", "ctrl k search everything".
    pub hints: Vec<Hint>,
    /// The "9 matches" count shown.
    pub matches: u32,
}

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
    Palette(Palette),
    Settings(Box<Settings>),
}

// ---- scene ------------------------------------------------------------------------------------

/// A full menu screen: shell, main body, optional side card.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub shell: Shell,
    pub main: Main,
    pub side: Option<Side>,
    /// The user's choice to show the side card (`i`, its chevron); false leaves a 40 px strip with
    /// an open button. A request pane (the inbox) cannot be collapsed and ignores it.
    pub side_open: bool,
}

/// Everything one menu or overlay screen shows. A full screen has `screen` and no overlay; an
/// overlay scene has `overlay` and a `backdrop` naming what is dimmed behind it (the backdrop is
/// loaded by its own name, not duplicated here).
#[derive(Debug, Clone, PartialEq)]
pub struct MenuScene {
    pub backdrop: Backdrop,
    pub screen: Option<Screen>,
    pub overlay: Option<Overlay>,
}

fn same(what: &str, shown: u32, rows: usize) -> Result<(), String> {
    if shown as usize == rows {
        Ok(())
    } else {
        Err(format!("{what}: label says {shown}, {rows} rows"))
    }
}

fn filled(what: &str, s: &str) -> Result<(), String> {
    if s.is_empty() {
        Err(format!("empty {what}"))
    } else {
        Ok(())
    }
}

fn head_is(what: &str, h: &Head, rows: usize) -> Result<(), String> {
    filled(what, &h.label)?;
    same(what, h.count.unwrap_or(0), rows)
}

fn btns(what: &str, bs: &[Btn]) -> Result<(), String> {
    if bs.is_empty() {
        return Err(format!("no {what}"));
    }
    for b in bs {
        filled(what, &b.label)?;
        filled(what, &b.key)?;
    }
    Ok(())
}

impl WsTable {
    fn validate(&self, what: &str) -> Result<(), String> {
        if self.columns.is_empty() || self.sorted >= self.columns.len() {
            return Err(format!("{what}: bad columns"));
        }
        for r in self.rows() {
            filled("workspace name", &r.name)?;
            filled("workspace collection", &r.collection)?;
        }
        for g in &self.groups {
            if let Some((l, n)) = &g.header {
                same(&format!("{what} group {l}"), *n, g.rows.len())?;
            }
        }
        Ok(())
    }
}

impl Main {
    fn cursors(&self, out: &mut Vec<String>) {
        match self {
            Main::Home(h) => {
                out.extend(h.table.rows().filter(|r| r.cursor).map(|r| r.name.clone()))
            }
            Main::Columns(c) => out.extend(
                c.columns
                    .iter()
                    .flat_map(|col| &col.rows)
                    .filter(|r| r.cursor)
                    .map(|r| r.label.clone()),
            ),
            Main::Files(f) => out.extend(
                f.groups
                    .iter()
                    .flat_map(|g| &g.cards)
                    .filter(|c| c.cursor)
                    .map(|c| c.name.clone()),
            ),
            Main::Organize(o) => {
                out.extend(o.table.rows().filter(|r| r.cursor).map(|r| r.name.clone()))
            }
            Main::Inbox(i) => out.extend(
                i.pending
                    .iter()
                    .filter(|r| r.cursor)
                    .map(|r| r.command.clone()),
            ),
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Main::Home(h) => {
                filled("home title", &h.title)?;
                head_is("All workspaces", &h.table_head, h.table.rows().count())?;
                for p in &h.pickups {
                    filled("pickup title", &p.title)?;
                    filled("pickup workspace", &p.workspace)?;
                }
                h.table.validate("home table")
            }
            Main::Columns(c) => {
                if c.path.is_empty() || c.columns.len() < 2 {
                    return Err("columns: path or columns missing".into());
                }
                for r in c.columns.iter().flat_map(|col| &col.rows) {
                    filled("miller label", &r.label)?;
                    if r.elbow && r.indent == 0 {
                        return Err(format!("{}: elbow without indent", r.label));
                    }
                }
                // The thread column lists every thread: its folder row says how many.
                let threads = c.columns.last().map_or(0, |col| col.rows.len());
                let folder = c.columns[1].rows.iter().find(|r| r.current);
                if let Some(f) = folder {
                    same(&f.label, f.meta.parse().unwrap_or(0), threads)?;
                }
                let p = &c.preview;
                filled("preview title", &p.title)?;
                if let Some(perm) = &p.permission {
                    btns("permission buttons", &perm.buttons)?;
                }
                btns("preview footer", &p.footer)?;
                head_is("Attached", &p.attached_head, p.attached.len())?;
                head_is("Branches", &p.branches_head, p.branches.len())
            }
            Main::Files(f) => {
                for g in &f.groups {
                    filled("group label", &g.label)?;
                    // Each group in the mockup shows all its cards.
                    same(&g.label, g.count, g.cards.len())?;
                }
                // The kind chips add up to "All".
                let all = f.kinds.first().and_then(|k| k.count).unwrap_or(0);
                let rest: u32 = f.kinds.iter().skip(1).filter_map(|k| k.count).sum();
                if all != rest {
                    return Err(format!("kind chips: All {all}, the others sum to {rest}"));
                }
                Ok(())
            }
            Main::Organize(o) => {
                let marked = o.table.rows().filter(|r| r.marked).count();
                same("selection bar", o.selection.count, marked)?;
                head_is("All workspaces", &o.head, o.table.rows().count())?;
                btns("selection actions", &o.selection.actions)?;
                o.table.validate("organize table")
            }
            Main::Inbox(i) => {
                head_is("Waiting on you", &i.head, i.pending.len())?;
                head_is("Decided today", &i.decided_head, i.decided.len())?;
                let all = i.filters.first().and_then(|k| k.count).unwrap_or(0);
                let rest: u32 = i.filters.iter().skip(1).filter_map(|k| k.count).sum();
                if all != rest {
                    return Err(format!(
                        "inbox filters: All {all}, the others sum to {rest}"
                    ));
                }
                same("All filter", all, i.pending.len())?;
                for p in &i.pending {
                    filled("pending command", &p.command)?;
                    filled("pending time", &p.left)?;
                }
                for d in &i.decided {
                    filled("decided command", &d.command)?;
                }
                Ok(())
            }
        }
    }
}

impl Side {
    fn cursors(&self, out: &mut Vec<String>) {
        if let Side::Move(m) = self {
            out.extend(
                m.collections
                    .iter()
                    .filter(|c| c.cursor)
                    .map(|c| c.name.clone()),
            );
        }
    }

    fn validate(&self, main: &Main) -> Result<(), String> {
        match self {
            Side::Workspace(w) => {
                filled("workspace title", &w.title)?;
                btns("workspace footer", &w.footer)?;
                if w.tabs.selected >= w.tabs.items.len() {
                    return Err("workspace tabs: selected out of range".into());
                }
                Ok(())
            }
            Side::File(f) => {
                filled("file title", &f.title)?;
                btns("file footer", &f.footer)?;
                if f.tabs.selected >= f.tabs.items.len() {
                    return Err("file tabs: selected out of range".into());
                }
                Ok(())
            }
            Side::Move(m) => {
                same("Move N workspaces", digits(&m.title), m.items.len())?;
                // "School after the move 4": the whole list is shown.
                head_is("after the move", &m.after_head, m.after.len())?;
                btns("move footer", &m.footer)?;
                // The moved workspaces are the marked rows of the table behind.
                if let Main::Organize(o) = main {
                    let marked: Vec<&str> = o
                        .table
                        .rows()
                        .filter(|r| r.marked)
                        .map(|r| r.name.as_str())
                        .collect();
                    let items: Vec<&str> = m.items.iter().map(|i| i.0.as_str()).collect();
                    if marked != items {
                        return Err("move items differ from the marked rows".into());
                    }
                }
                Ok(())
            }
            Side::Request(r) => {
                filled("request title", &r.title)?;
                filled("request command", &r.command)?;
                if !(0.0..=1.0).contains(&r.fraction) {
                    return Err("countdown fraction outside 0..1".into());
                }
                head_is("Changes in this chat", &r.changes_head, r.changes.len())?;
                head_is("Earlier in this chat", &r.earlier_head, r.earlier.len())?;
                for row in &r.buttons {
                    btns("decision buttons", row)?;
                }
                Ok(())
            }
        }
    }
}

/// The number in "Move 3 workspaces".
fn digits(s: &str) -> u32 {
    s.split_whitespace()
        .find_map(|w| w.parse().ok())
        .unwrap_or(0)
}

impl Overlay {
    fn cursors(&self, out: &mut Vec<String>) {
        match self {
            Overlay::Palette(p) => out.extend(
                p.groups
                    .iter()
                    .flat_map(|g| &g.rows)
                    .filter(|r| r.cursor)
                    .map(|r| r.label.clone()),
            ),
            Overlay::Settings(s) => {
                if s.timeout.focused {
                    out.push(s.timeout.label.clone());
                }
                if let Some(m) = s.model.as_ref().filter(|m| m.focused) {
                    out.push(m.label.clone());
                }
            }
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Overlay::Palette(p) => {
                let rows: Vec<&PaletteRow> = p.groups.iter().flat_map(|g| &g.rows).collect();
                same("palette matches", p.matches, rows.len())?;
                for r in rows {
                    filled("palette label", &r.label)?;
                    if let Some((a, b)) = r.matched {
                        let m = r.label.get(a..b).unwrap_or("");
                        if !m.eq_ignore_ascii_case(&p.typed) {
                            return Err(format!("{}: matched range is {m:?}", r.label));
                        }
                    }
                }
                Ok(())
            }
            Overlay::Settings(s) => {
                let t = &s.timeout;
                if t.min >= t.max || !(t.min..=t.max).contains(&t.value) {
                    return Err("slider value outside its range".into());
                }
                if s.nav.iter().filter(|n| n.current).count() != 1 {
                    return Err("settings nav needs one current page".into());
                }
                filled("settings title", &s.title)?;
                for t in &s.toggles {
                    filled("toggle label", &t.label)?;
                }
                Ok(())
            }
        }
    }
}

impl MenuScene {
    /// Labels of every cursor element (solid accent; the settings card's outline counts).
    pub fn cursors(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(s) = &self.screen {
            s.main.cursors(&mut out);
            if let Some(side) = &s.side {
                side.cursors(&mut out);
            }
        }
        if let Some(o) = &self.overlay {
            o.cursors(&mut out);
        }
        out
    }

    pub fn validate(&self) -> Result<(), String> {
        match (&self.screen, &self.overlay, self.backdrop) {
            (Some(_), None, Backdrop::None)
            | (None, Some(_), Backdrop::Canvas1 | Backdrop::Menu1 | Backdrop::Live)
            | (Some(_), Some(_), Backdrop::Live) => {}
            _ => return Err("a scene is a screen, or an overlay over a backdrop".into()),
        }
        // The sidebar's "New" button is solid brick on every screen by the owner's request (run 5,
        // Q2): it is chrome, not a cursor, so `cursors()` does not count it.
        let c = self.cursors();
        if c.len() != 1 {
            return Err(format!("expected one cursor, found {}: {c:?}", c.len()));
        }
        if let Some(s) = &self.screen {
            let sh = &s.shell;
            filled("search placeholder", &sh.top.search_placeholder)?;
            let rows = || {
                let sb = &sh.sidebar;
                sb.nav
                    .iter()
                    .chain(&sb.collections)
                    .chain(std::iter::once(&sb.waiting))
            };
            for n in rows() {
                filled("sidebar label", &n.label)?;
            }
            let current = rows().filter(|n| n.current).count();
            if current != 1 {
                return Err(format!("sidebar needs one current row, found {current}"));
            }
            filled("status location", &sh.status.location)?;
            s.main.validate()?;
            if let Some(side) = &s.side {
                side.validate(&s.main)?;
            }
        }
        if let Some(o) = &self.overlay {
            o.validate()?;
        }
        Ok(())
    }
}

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
    fn digits_finds_the_number() {
        assert_eq!(digits("Move 3 workspaces"), 3);
        assert_eq!(digits("Move"), 0);
    }

    #[test]
    fn empty_scene_is_invalid() {
        let s = MenuScene {
            backdrop: Backdrop::None,
            screen: None,
            overlay: None,
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn the_new_button_is_not_a_second_accent() {
        // menu-1 draws the solid brick New button and one cursor row: still valid.
        let s = crate::menu_fixtures::load("menu-1").unwrap();
        assert_eq!(s.cursors().len(), 1);
        assert_eq!(s.validate(), Ok(()));
    }
}
