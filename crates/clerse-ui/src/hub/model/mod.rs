//! What the menu screen and its sheets show (menu-1, misc-7, and the artifact's Waiting sheet;
//! the misc-5 command palette and menu-4's Organize went in the H1 port batch: menu.js has
//! neither; menu-1's Suggested cards, filter chips and details card went with them; H6 replaced
//! misc-6's inbox screen and its request pane with the Waiting sheet). Pure data, no gpui:
//! plain structs, one per thing the mockups draw, shaped so a view maps them onto
//! `clerse_theme::components::{menu, list, controls, basic}` without logic. Text is transcribed
//! from the menu-* and misc-* mockups (menu-2, menu-3 and misc-5 removed 2026-12-07; in
//! git history) and docs/artifact/menu.js.
//!
//! Accent rule (`clerse_theme` crate doc): solid accent appears once per screen. Every element that can carry it
//! has a `cursor` flag; [`MenuScene::validate`] checks exactly one is set across the screen and
//! its overlay. The settings sheet is the exception in how it looks, not in count: its
//! highlighted card is a strong accent outline (`SliderSetting::focused`), counted as that
//! screen's one; Waiting's is its selected row (the one open).

use crate::canvas::scene::Dot;
use clerse_protocol::{AccountId, Driver};

/// Icon kinds the menu screens use (`hub::view::shell::icon_of` picks the theme's icon).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Clock,
    /// Circle with "!": Waiting on you, Permissions.
    Alert,
    Archive,
    Folder,
    FolderOpen,
    Diff,
    Terminal,
    Search,
    Message,
    Server,
    /// Settings: Usage.
    Gauge,
    /// Settings: Cost.
    Coins,
    /// Always-allowed tools (menu.js `TOOL_IC`): Edit and Write, WebFetch, any other tool.
    FileDiff,
    BookOpen,
    /// A tool with no glyph of its own (menu.js `TOOL_IC`'s fallback): MCP tools and the like.
    Wrench,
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
    /// What its tooltip says; without it the label, which can be cut.
    pub tip: Option<String>,
    pub style: BtnStyle,
}

/// A key hint: `keys` holds space-separated keycaps ("j k"), `label` the action.
#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub keys: String,
    pub label: String,
}

/// A section label with an optional count and unit: "All canvases 13".
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub label: String,
    pub count: Option<u32>,
    pub unit: Option<String>,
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

/// The Hub sidebar (menu.js `sidebarRaw`).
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
    /// "Search Recent", "Search Clerse": what the box says while no filter is open.
    pub search_placeholder: String,
    /// The open filter (`/`, a click on the box): the box is its text field then.
    pub filter: Option<Filter>,
    /// A keycap at the box's right end (the live Hub has none, as menu.js).
    pub search_key: Option<String>,
    /// "4 live" chip: the number of running sessions.
    pub live: u32,
}

/// The top bar's filter field (menu.js `.cm-sinput`): the text typed, and whether it has the
/// keys (its caret shows; Enter or Down hands them back to the list, the text stays). Empty
/// text shows the placeholder "Filter".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub typing: bool,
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

/// A canvas row of the list (menu.js `wsRow`). `cursor`: solid accent; `marked` (a mark or the live range, `space` / `v`): the pill
/// fill, under the cursor too, and a dot at its left; `cut` (`x`): faded until it is pasted.
#[derive(Debug, Clone, PartialEq)]
pub struct WsRow {
    pub id: i64,
    pub name: String,
    /// The workspace's main agent: the lead mark.
    pub agent: Driver,
    /// The other agents used in it, newest first; drawn beside the name on the cursor row only.
    pub others: Vec<Driver>,
    pub collection: String,
    pub threads: u32,
    /// "4 min ago", "today 9:12", "Nov 25".
    pub last_active: String,
    /// The status pill: `Dot::Running` ("running 1:03", counting up) or `Dot::Waiting`
    /// ("waiting 41 s", counting down); None for an idle canvas.
    pub status: Option<(Dot, String)>,
    pub marked: bool,
    pub cut: bool,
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

/// Rows under an optional header ("Today 6"): Recent's day groups have one; every other list is
/// one group without.
#[derive(Debug, Clone, PartialEq)]
pub struct WsGroup {
    pub header: Option<(String, u32)>,
    pub rows: Vec<WsRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsTable {
    /// Name, Collection, Chats, Last active, Status (menu.js `COLS`).
    pub columns: Vec<Column>,
    /// The Collection column shows: not inside a collection, where every row has the same one.
    pub collection: bool,
    /// The cursor row is drawn quiet (grey, not the accent): the sidebar has the keyboard focus
    /// (menu.js `.sbfoc .cm-tr.cur`). It is still the list's cursor.
    pub quiet: bool,
    /// Rows can be dragged onto a sidebar collection: every list but Archive's.
    pub draggable: bool,
    /// How many canvases are picked (marks and the live range, the ones a filter hides too): a
    /// drag that starts on a marked row takes them all.
    pub picked: usize,
    pub groups: Vec<WsGroup>,
}

impl WsTable {
    pub fn rows(&self) -> impl Iterator<Item = &WsRow> {
        self.groups.iter().flat_map(|g| g.rows.iter())
    }
}

// ---- main bodies ------------------------------------------------------------------------------

/// The list of one location (menu.js `homeScreen`).
#[derive(Debug, Clone, PartialEq)]
pub struct Home {
    /// "Recent", "Archive", or the collection's name.
    pub title: String,
    /// A collection is shown: its folder leads the title.
    pub folder: bool,
    /// "All canvases 13", "Canvases 3", "Archive canvases 4": the rows shown.
    pub table_head: Head,
    pub table: WsTable,
    /// What shows under the column names when there is no row.
    pub empty: Option<Empty>,
    /// Why there is no daemon, above the rows of a list that has some.
    pub notice: Option<Empty>,
}

/// An empty list's message (menu.js `empty`): "No canvases yet", its line, and the button that
/// starts a new canvas ("New canvas", like the sidebar's New) when there is none at all. Without a
/// daemon: why, and the button that does something about it ("Restart now", "Try again").
#[derive(Debug, Clone, PartialEq)]
pub struct Empty {
    pub message: String,
    pub sub: Option<String>,
    pub new_canvas: Option<String>,
    pub restart: Option<String>,
}

// ---- Waiting (docs/artifact/menu.js `makeWaiting`) -------------------------------------------------

/// A request's countdown at the scene's clock: the share of its whole span still left, and the
/// time left. The view drains the bar from `fraction` to empty over `left_ms` (menu.js `drain`),
/// so it moves every frame without a new scene.
#[derive(Debug, Clone, PartialEq)]
pub struct Countdown {
    /// The request it counts down (the view keys the drain by it).
    pub request: String,
    pub fraction: f32,
    pub left_ms: u64,
}

/// How a piece of the open request's code box is coloured (menu.css `.s-*`, `.op`, `.dim`,
/// `.hi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// The first word of a shell step (`.s-cmd`).
    Command,
    /// `-x`, `--flag` (`.s-fl`).
    Flag,
    /// A quoted string (`.s-st`).
    Str,
    /// `$x`, `${x}`, `$(` (`.s-va`).
    Var,
    /// `if`, `for`, `done`, ... (`.s-kw`).
    Keyword,
    /// `# ...` to the line's end (`.s-cm`).
    Comment,
    /// `&&`, `||`, `|`, `;`, redirections (`.op`).
    Op,
    /// The quiet part of an edit or fetch line: its tool word, folder, scheme and query (`.dim`).
    Dim,
    /// What an edit or fetch line is about: the file name, the host (`.hi`).
    Lit,
    /// The sign before a line an edit adds or removes: it tints the whole line.
    Added,
    Removed,
}

/// One coloured run of a code line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tok {
    pub text: String,
    pub tone: Tone,
}

/// The whole request as its open row shows it (menu.js `wtFull`): a command one step per line,
/// a script with numbered lines, an edit's path, a fetch's URL.
#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub lines: Vec<Vec<Tok>>,
    /// Every line carries its number (a script).
    pub numbered: bool,
    /// `e` opened all of a long request: the box is not capped to its first lines. The view
    /// decides whether it is long (menu.js `capAll`: taller than 162 px as laid out).
    pub expanded: bool,
    /// An edit whose lines stand under its paths once `expanded`, and are left out before.
    pub change: bool,
}

/// The selected request, open in place under its row (menu.js `.wr-x`).
#[derive(Debug, Clone, PartialEq)]
pub struct WaitOpen {
    /// Its request.
    pub request: String,
    /// The countdown bar; None when it waits for the user, or does not say when it was asked (a row
    /// from an older daemon): its span is unknown, so no bar is drawn rather than a guessed one.
    pub bar: Option<Countdown>,
    /// Who asks: "Claude".
    pub agent: &'static str,
    /// Why it asks (the request's `description`), when it said.
    pub reason: Option<String>,
    pub code: Code,
    /// What else an allow covers, one line each: never capped.
    pub details: Vec<String>,
    /// The Copy button flipped to "Copied" (`c`, or its click): that copy's serial; the view
    /// shows it for [`COPIED_MS`] from when it first draws it, like a toast.
    pub copied: Option<u64>,
    /// y allow once (the primary), a always allow, n deny, N deny with a reason, ↵ open thread;
    /// a question or a plan has no y or a (its answer is given on the canvas).
    pub buttons: Vec<Btn>,
    /// The deny reason being typed after `N`; None while its box is closed.
    pub reply: Option<String>,
}

/// One pending request (menu.js `row`): glyph, one-line text, where it waits and its clock.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitRow {
    pub glyph: Glyph,
    /// The request in one line (menu.js `wtRowText`): a command's start, a script's first real
    /// step, an edit's shortened path, a fetch's shortened URL. Hidden while the row is open.
    pub text: String,
    /// "12 lines": a multi-line script's length (menu.js `wtLines`).
    pub tag: Option<String>,
    /// "{canvas} / {chat}".
    pub place: String,
    /// Since when it waits, "since 14:05"; None: a row from an older daemon.
    pub since: Option<String>,
    /// The time left, "0:41"; None: it waits until the user answers.
    pub clock: Option<String>,
    /// Under a minute left: the clock turns the countdown's colour (`.wr-t.soon`).
    pub soon: bool,
    /// The selected row is open: the cursor (the accent header) and its body.
    pub open: Option<WaitOpen>,
}

/// The Waiting sheet over the Hub (menu.js `makeWaiting`): every pending request in one list,
/// soonest deadline first, then those without one; the selected one open in place.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    /// "Waiting".
    pub title: String,
    /// How many wait, beside the title; None (blank) at zero (menu.js 456).
    pub count: Option<u32>,
    /// The header's right end: `?` keys.
    pub keys_hint: Hint,
    pub rows: Vec<WaitRow>,
    /// "Nothing waiting", when no row is left.
    pub empty: Option<String>,
    /// The line under the list that says what a decision did (menu.js `say`); the view shows it
    /// for [`SAY_MS`] from when it first draws it. Waiting's toast: the Hub's own does not show
    /// over the sheet.
    pub say: Option<Toast>,
}

/// How long the say line shows (menu.js `say`: 3200 ms).
pub const SAY_MS: u64 = 3200;
/// How long the Copy button reads "Copied" (menu.js `wtCopy`: 1400 ms).
pub const COPIED_MS: u64 = 1400;

/// One group of the `?` keys sheet: its heading and `(keycaps, what it does)` rows. A keycap
/// string is the keys separated by spaces.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyGroup {
    pub title: String,
    pub rows: Vec<(String, String)>,
}

/// The `?` sheet over a Hub sheet (menu.js `keysSheet`): one component for every view, each
/// handing it its own groups.
#[derive(Debug, Clone, PartialEq)]
pub struct KeysSheet {
    pub title: String,
    pub groups: Vec<KeyGroup>,
}

// ---- overlays -----------------------------------------------------------------------------------

/// A slider setting: a track from `min` to `max` in steps of `step`, and the number beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct SliderSetting {
    pub label: String,
    pub description: String,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    /// Where the thumb is: the value, held inside `min..=max`.
    pub value: u32,
    /// The number printed beside the track: the real value, which may lie outside it (the
    /// thumb then sits at that end).
    pub shown: u32,
    pub unit: String,
    /// Keyboard focus: the row's highlight.
    pub focused: bool,
}

impl SliderSetting {
    /// Knob position along the track, 0..=1.
    pub fn fraction(&self) -> f32 {
        (self.value.clamp(self.min, self.max) - self.min) as f32 / (self.max - self.min) as f32
    }
}

/// A choice from a short list (menu.js `.pm .dd`): the button shows the selected option, the
/// row's second line says what it does.
#[derive(Debug, Clone, PartialEq)]
pub struct DropdownSetting {
    pub label: String,
    /// `(name, what it does)` per option.
    pub options: Vec<(String, String)>,
    pub selected: usize,
    pub focused: bool,
    /// Open: the cursor's option.
    pub open: Option<usize>,
}

/// One always-allowed tool on the Permissions page (menu.js `.pm .rule`).
#[derive(Debug, Clone, PartialEq)]
pub struct AllowedRow {
    /// The daemon's `AllowRule` id: what the `x` removes.
    pub id: i64,
    pub glyph: Glyph,
    pub tool: String,
    /// The workspace's name ("in clerse").
    pub project: String,
    /// When it was allowed: "14:02" today, else the date ("since ...").
    pub since: String,
    pub focused: bool,
    /// Just removed: drawn collapsing where it was, never focused, not counted.
    pub leaving: bool,
}

/// A section of the settings sheet, in nav order (menu.js `SET_NAV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Section {
    #[default]
    Daemon,
    Permissions,
    Usage,
    Cost,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Daemon,
        Section::Permissions,
        Section::Usage,
        Section::Cost,
    ];
}

/// The Permissions page of the settings sheet (menu.js `makePerms`): one card with the timeout
/// and what a timeout does, then the always-allowed tools.
#[derive(Debug, Clone, PartialEq)]
pub struct Permissions {
    pub timeout: SliderSetting,
    /// "Questions": wait until the user answers, or not.
    pub questions_wait: bool,
    pub when_passes: DropdownSetting,
    /// Newest first; empty: "Nothing yet".
    pub rules: Vec<AllowedRow>,
    /// The folders whose own Claude settings the user was asked about; empty: no such part.
    pub folders: Vec<FolderRow>,
}

/// Whether Claude uses one folder's own settings.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderRow {
    pub project_id: i64,
    pub project: String,
    pub used: bool,
}

/// One limit bar on the Usage page (menu.js `.cm-urow`).
#[derive(Debug, Clone, PartialEq)]
pub struct UsageRow {
    pub label: String,
    pub resets: String,
    /// 0..=100.
    pub percent: u8,
}

/// One account's block on the Usage page of the settings sheet (menu.js 739-746): its header and
/// its card of limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub account: AccountId,
    pub driver: Driver,
    /// The account's name.
    pub name: String,
    /// `"updated {ago}"` or `"last known {ago}"`, or empty when no report has arrived yet.
    pub updated: String,
    /// The numbers are only the last known: drawn quieter.
    pub old: bool,
    /// Folded summary (`"34% · 21%"`), or empty when open or no report has arrived.
    pub summary: String,
    pub shut: bool,
    pub focused: bool,
    /// The name is being edited: what its field holds.
    pub renaming: Option<String>,
    /// Empty: "No report yet."
    pub rows: Vec<UsageRow>,
}

/// The Usage page: the accounts' blocks, then the row that adds one.
#[derive(Debug, Clone, PartialEq)]
pub struct UsagePage {
    pub accounts: Vec<Usage>,
    pub add: AddAccount,
}

/// "Add a Claude account", under the last block.
#[derive(Debug, Clone, PartialEq)]
pub struct AddAccount {
    pub focused: bool,
    /// Its two fields, while open.
    pub form: Option<AccountForm>,
}

impl AddAccount {
    pub const LABEL: &'static str = "Add a Claude account";
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AccountForm {
    pub name: String,
    pub folder: String,
    /// The field that takes what is typed.
    pub on: Option<AccountField>,
    /// Why the daemon did not add it.
    pub refused: Option<String>,
    /// There is no such folder yet.
    pub is_new: bool,
}

/// A field of the form that adds an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AccountField {
    Name,
    Folder,
}

/// "Where it went" grouping on Settings > Cost (menu.js `S.set.cby`, `LBL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum CostBy {
    #[default]
    Canvas,
    Section,
    Model,
}

impl CostBy {
    pub const ALL: [CostBy; 3] = [CostBy::Canvas, CostBy::Section, CostBy::Model];

    pub fn label(self) -> &'static str {
        match self {
            CostBy::Canvas => "Canvas",
            CostBy::Section => "Section",
            CostBy::Model => "Model",
        }
    }

    pub fn next(self) -> Self {
        match self {
            CostBy::Canvas => CostBy::Section,
            CostBy::Section => CostBy::Model,
            CostBy::Model => CostBy::Canvas,
        }
    }
}

/// One cell of the 3-cell token breakdown card (`.cs-tok`, menu.js 616-618).
#[derive(Debug, Clone, PartialEq)]
pub struct CostTokenCell {
    pub label: String,
    /// Formatted token count or `"—"` when no tokens were recorded.
    pub value: String,
    /// Sub-line (`"97% of input · saved $1.3k"`), empty when none.
    pub sub: String,
}

/// One day column of the Daily cost chart (menu.js 597-646).
#[derive(Debug, Clone, PartialEq)]
pub struct CostDayBar {
    pub usd: f64,
    /// Exact formatted USD (`"$14.82"`) for the hover tooltip.
    pub cents: String,
    /// Axis label (`"Nov 17"`) every 7th day counting back from today, else empty.
    pub axis: String,
    /// Tooltip date header (`"Sun, Nov 23"`).
    pub tip_date: String,
    /// Rounded percentage delta vs the window average (`> 0` above, `< 0` below, `0` right on).
    pub vs_avg_pct: i64,
}

/// One row of the "Where it went" table (`.cs-row`, menu.js 623-625).
#[derive(Debug, Clone, PartialEq)]
pub struct CostRow {
    pub name: String,
    pub detail: String,
    pub cost: String,
    pub share: String,
    /// Formatted tokens (`"8.4M"`) or `"—"` when unknown.
    pub tokens: String,
    /// Model rows with a price (except Other) show the Claude icon before `name`: only Claude
    /// tells one.
    pub show_icon: bool,
    /// The folded tail row ("Other").
    pub other: bool,
}

/// The Cost page of the settings sheet (menu.js `costHtml`, Claude only).
#[derive(Debug, Clone, PartialEq)]
pub struct Cost {
    /// Nothing is known yet, neither money nor tokens (empty-state card only).
    pub empty: bool,
    /// Some reply told what it cost. Else the page has no share per provider and no chart.
    pub priced: bool,
    /// The money, or the tokens when no reply told a price.
    pub total: String,
    /// What `total` leaves out.
    pub note: Option<String>,
    /// Claude tile sub-line (`"100% · 14.3M tokens"`, or `"100%"` when tokens unknown).
    pub provider_sub: String,
    /// `Input · uncached`, `Input · cached`, `Output`.
    pub token_cells: [CostTokenCell; 3],
    pub y_max: String,
    pub max_day_usd: f64,
    pub avg_cents: String,
    pub days: Vec<CostDayBar>,
    pub by: CostBy,
    pub rows: Vec<CostRow>,
}

/// The Daemon page.
#[derive(Debug, Clone, PartialEq)]
pub struct Daemon {
    /// `(label, mono value)` rows of its first card.
    pub rows: Vec<(String, String)>,
    /// The commands that run in the background, those too whose chat or branch is gone.
    pub shells: Vec<RunningShell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunningShell {
    pub id: clerse_protocol::ShellId,
    pub command: String,
    /// Its canvas and chat.
    pub place: String,
    /// How long it has run.
    pub time: String,
}

/// What the sheet's body shows: one page per section.
#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Daemon(Daemon),
    Permissions(Box<Permissions>),
    /// A block per account.
    Usage(UsagePage),
    Cost(Box<Cost>),
}

/// misc-7: the settings sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The sections, each with its nav row; exactly one is current.
    pub nav: Vec<(Section, NavRow)>,
    pub title: String,
    /// Under the title; empty for none.
    pub subtitle: String,
    pub page: Page,
}

/// A sheet over the Hub's list, which stays drawn (dimmed) behind it.
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Settings(Box<Settings>),
    Waiting(Box<Waiting>),
}

// ---- scene ------------------------------------------------------------------------------------

/// The Hub screen: shell and the list of one location (menu.js: the Clerse list is the only
/// screen; Waiting and Settings are sheets over it).
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub shell: Shell,
    pub main: Home,
}

/// A one-line notice floating over the bottom of the Hub, or Waiting's say line:
/// it shows for [`TOAST_MS`] ([`SAY_MS`]) from when the view first draws it. `serial` tells two
/// toasts with the same text apart, so a repeated notice shows again.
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
    /// The `?` keys sheet over whatever shows: the list's, Waiting's or the settings sheet's
    /// (each lists its own keys; one sheet look, menu.js `keysSheet`).
    pub keys: Option<KeysSheet>,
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
            step: 5,
            value: 60,
            shown: 60,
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
            keys: None,
            toast: None,
        };
        assert!(s.validate().is_err());
    }
}
