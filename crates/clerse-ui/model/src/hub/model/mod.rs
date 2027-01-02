use crate::canvas::scene::Dot;
use crate::hub::live::KeyBtn;
use crate::state::Press;
use clerse_protocol::{AccountId, Driver, ProjectId};
use clerse_theme::components::Typing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Clock,
    Alert,
    Bot,
    Archive,
    Folder,
    Diff,
    Terminal,
    Search,
    Message,
    Server,
    Gauge,
    Coins,
    FileDiff,
    BookOpen,
    Bug,
    Wrench,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnStyle {
    Raised,
    Ghost,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Btn {
    pub key: KeyBtn,
    pub label: String,
    pub tip: Option<String>,
    pub style: BtnStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub key: KeyBtn,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideField {
    pub under: SideItem,
    pub typed: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Helpers {
    pub work: usize,
    pub silent: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sidebar {
    pub new_label: String,
    pub nav: Vec<NavRow>,
    pub collections_header: String,
    pub collections: Vec<NavRow>,
    pub add_collection: String,
    pub name_field: Option<SideField>,
    pub waiting: NavRow,
    pub canvas_label: String,
    pub canvas_off: bool,
    pub canvas_works: Option<Helpers>,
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
    pub later: Option<String>,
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

#[cfg(any(test, feature = "test-support"))]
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
    pub restart: Option<Press>,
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
    pub request: String,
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
    pub since: Option<String>,
    pub clock: Option<String>,
    pub soon: bool,
    pub open: Option<WaitOpen>,
}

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
    Agents,
    Usage,
    Cost,
    Replies,
    Rules,
    Debug,
}

impl Section {
    pub const ALL: [Section; 8] = [
        Section::Daemon,
        Section::Permissions,
        Section::Agents,
        Section::Usage,
        Section::Cost,
        Section::Replies,
        Section::Rules,
        Section::Debug,
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub struct Permissions {
    pub timeout: SliderSetting,
    pub questions_wait: bool,
    pub when_passes: DropdownSetting,
    pub rules: Vec<AllowedRow>,
    pub folders: Vec<FolderRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderRow {
    pub name: String,
    pub path: Option<String>,
    pub answered: clerse_protocol::FolderAnswered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum May {
    List,
    Read,
    Open,
    Branch,
    Write,
    Start,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Limit {
    InRow,
    PerChat,
    InAll,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentsPage {
    pub may: Vec<MayRow>,
    pub limits: Vec<LimitRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct About {
    pub name: &'static str,
    pub does: String,
    pub why: Option<String>,
    pub refused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MayRow {
    pub may: May,
    pub on: bool,
    pub about: About,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LimitRow {
    pub limit: Limit,
    pub number: String,
    pub typing: Typing,
    pub is_bad: bool,
    pub usual: u64,
    pub can_go_back: bool,
    pub about: About,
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
    Agents(AgentsPage),
    Usage(UsagePage),
    Cost(Box<Cost>),
    Replies(bool),
    Debug(crate::chat::agents::AgentTalk),
    Rules(RulesPage),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RulesPage {
    pub from: Option<RulesRow>,
    pub others: Vec<RulesRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RulesRow {
    pub project_id: ProjectId,
    pub name: String,
    pub choice: Option<usize>,
    pub busy: bool,
    pub open: bool,
    pub lines: Vec<String>,
    pub refused: bool,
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
    pub screen: Option<Screen>,
    pub overlay: Option<Overlay>,
    pub keys: Option<KeysSheet>,
    pub toast: Option<Toast>,
}

#[cfg(test)]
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
            screen: None,
            overlay: None,
            keys: None,
            toast: None,
        };
        assert!(s.validate().is_err());
    }
}
