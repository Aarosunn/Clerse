use crate::canvas::scene::Dot;
use clerse_protocol::{AccountId, Driver};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Clock,
    Alert,
    Archive,
    Folder,
    FolderOpen,
    Diff,
    Terminal,
    Search,
    Message,
    Server,
    Gauge,
    Coins,
    FileDiff,
    BookOpen,
    Wrench,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    None,
    Menu1,
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnStyle {
    Raised,
    Ghost,
    Danger,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Btn {
    pub key: String,
    pub label: String,
    /// What its tooltip says; without it the label, which can be cut.
    pub tip: Option<String>,
    pub style: BtnStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub keys: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub label: String,
    pub count: Option<u32>,
    pub unit: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NavRow {
    pub glyph: Glyph,
    pub label: String,
    pub count: Option<u32>,
    pub alert: bool,
    pub current: bool,
}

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

#[derive(Debug, Clone, PartialEq)]
pub struct Sidebar {
    pub new_label: String,
    pub nav: Vec<NavRow>,
    pub collections_header: String,
    pub collections: Vec<NavRow>,
    pub add_collection: String,
    pub name_field: Option<String>,
    pub waiting: NavRow,
    pub canvas_label: String,
    pub canvas_off: bool,
    pub collapsed: bool,
    pub wide_anyway: bool,
    pub focus: Option<SideItem>,
    pub daemon: String,
    pub daemon_detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopBar {
    pub search_placeholder: String,
    pub filter: Option<Filter>,
    pub search_key: Option<String>,
    pub live: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub typing: bool,
}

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

#[derive(Debug, Clone, PartialEq)]
pub struct WsRow {
    pub id: i64,
    pub name: String,
    pub agent: Driver,
    pub others: Vec<Driver>,
    pub collection: String,
    pub threads: u32,
    pub last_active: String,
    pub status: Option<(Dot, String)>,
    pub marked: bool,
    pub cut: bool,
    pub cursor: bool,
}

impl WsRow {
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

#[derive(Debug, Clone, PartialEq)]
pub struct WsGroup {
    pub header: Option<(String, u32)>,
    pub rows: Vec<WsRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsTable {
    pub columns: Vec<Column>,
    pub collection: bool,
    pub quiet: bool,
    pub draggable: bool,
    pub picked: usize,
    pub groups: Vec<WsGroup>,
}

impl WsTable {
    pub fn rows(&self) -> impl Iterator<Item = &WsRow> {
        self.groups.iter().flat_map(|g| g.rows.iter())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Home {
    pub title: String,
    pub folder: bool,
    pub table_head: Head,
    pub table: WsTable,
    pub empty: Option<Empty>,
    pub notice: Option<Empty>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Empty {
    pub message: String,
    pub sub: Option<String>,
    pub new_canvas: Option<String>,
    pub restart: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Countdown {
    pub request: String,
    pub fraction: f32,
    pub left_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Command,
    Flag,
    Str,
    Var,
    Keyword,
    Comment,
    Op,
    Dim,
    Lit,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tok {
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub lines: Vec<Vec<Tok>>,
    pub numbered: bool,
    pub expanded: bool,
    pub change: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaitOpen {
    /// Its request.
    pub request: String,
    /// The countdown bar; None when it waits for the user, or does not say when it was asked (a row
    /// from an older daemon): its span is unknown, so no bar is drawn rather than a guessed one.
    pub bar: Option<Countdown>,
    pub agent: &'static str,
    pub reason: Option<String>,
    pub code: Code,
    pub details: Vec<String>,
    pub copied: Option<u64>,
    pub buttons: Vec<Btn>,
    pub reply: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaitRow {
    pub glyph: Glyph,
    pub text: String,
    pub tag: Option<String>,
    pub place: String,
    /// Since when it waits, "since 14:05"; None: a row from an older daemon.
    pub since: Option<String>,
    /// The time left, "0:41"; None: it waits until the user answers.
    pub clock: Option<String>,
    pub soon: bool,
    pub open: Option<WaitOpen>,
}

/// The Waiting sheet over the Hub (menu.js `makeWaiting`): every pending request in one list,
/// soonest deadline first, then those without one; the selected one open in place.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub title: String,
    pub count: Option<u32>,
    pub keys_hint: Hint,
    pub rows: Vec<WaitRow>,
    pub empty: Option<String>,
    pub say: Option<Toast>,
}

pub const SAY_MS: u64 = 3200;
pub const COPIED_MS: u64 = 1400;

#[derive(Debug, Clone, PartialEq)]
pub struct KeyGroup {
    pub title: String,
    pub rows: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeysSheet {
    pub title: String,
    pub groups: Vec<KeyGroup>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SliderSetting {
    pub label: String,
    pub description: String,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub value: u32,
    pub shown: u32,
    pub unit: String,
    pub focused: bool,
}

impl SliderSetting {
    pub fn fraction(&self) -> f32 {
        (self.value.clamp(self.min, self.max) - self.min) as f32 / (self.max - self.min) as f32
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DropdownSetting {
    pub label: String,
    /// (name, what it does)
    pub options: Vec<(String, String)>,
    pub selected: usize,
    pub focused: bool,
    pub open: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AllowedRow {
    pub id: i64,
    pub glyph: Glyph,
    pub tool: String,
    pub project: String,
    pub since: String,
    pub focused: bool,
    pub leaving: bool,
}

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

#[derive(Debug, Clone, PartialEq)]
pub struct Permissions {
    pub timeout: SliderSetting,
    /// "Questions": wait until the user answers, or not.
    pub questions_wait: bool,
    pub when_passes: DropdownSetting,
    pub rules: Vec<AllowedRow>,
    pub folders: Vec<FolderRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderRow {
    pub project_id: i64,
    pub project: String,
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageRow {
    pub label: String,
    pub resets: String,
    pub percent: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub account: AccountId,
    pub driver: Driver,
    pub name: String,
    pub updated: String,
    pub old: bool,
    pub summary: String,
    pub shut: bool,
    pub focused: bool,
    pub renaming: Option<String>,
    pub rows: Vec<UsageRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsagePage {
    pub accounts: Vec<Usage>,
    pub add: AddAccount,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AddAccount {
    pub focused: bool,
    pub form: Option<AccountForm>,
}

impl AddAccount {
    pub const LABEL: &'static str = "Add a Claude account";
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AccountForm {
    pub name: String,
    pub folder: String,
    pub on: Option<AccountField>,
    pub refused: Option<String>,
    pub is_new: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AccountField {
    Name,
    Folder,
}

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

#[derive(Debug, Clone, PartialEq)]
pub struct CostTokenCell {
    pub label: String,
    pub value: String,
    pub sub: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CostDayBar {
    pub usd: f64,
    pub cents: String,
    pub axis: String,
    pub tip_date: String,
    pub vs_avg_pct: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CostRow {
    pub name: String,
    pub detail: String,
    pub cost: String,
    pub share: String,
    pub tokens: String,
    pub show_icon: bool,
    pub other: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cost {
    pub empty: bool,
    pub priced: bool,
    pub total: String,
    pub note: Option<String>,
    pub provider_sub: String,
    pub token_cells: [CostTokenCell; 3],
    pub y_max: String,
    pub max_day_usd: f64,
    pub avg_cents: String,
    pub days: Vec<CostDayBar>,
    pub by: CostBy,
    pub rows: Vec<CostRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Daemon {
    /// (label, value)
    pub rows: Vec<(String, String)>,
    pub shells: Vec<RunningShell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunningShell {
    pub id: clerse_protocol::ShellId,
    pub command: String,
    pub place: String,
    pub time: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Daemon(Daemon),
    Permissions(Box<Permissions>),
    Usage(UsagePage),
    Cost(Box<Cost>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub nav: Vec<(Section, NavRow)>,
    pub title: String,
    pub subtitle: String,
    pub page: Page,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Settings(Box<Settings>),
    Waiting(Box<Waiting>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub shell: Shell,
    pub main: Home,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    pub serial: u64,
}

pub const TOAST_MS: u64 = 2200;

#[derive(Debug, Clone, PartialEq)]
pub struct MenuScene {
    pub backdrop: Backdrop,
    pub screen: Option<Screen>,
    pub overlay: Option<Overlay>,
    pub keys: Option<KeysSheet>,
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
