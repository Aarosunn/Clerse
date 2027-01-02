use clerse_theme::components::{AgentLook, CommandLine, CommandSays, Risk};
use std::collections::BTreeSet;
use std::sync::Arc;

use crate::state::Stoppable;
use crate::state::side_windows::SideKind;

pub type WinId = u64;
pub type SectionId = u32;

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub crumb: Vec<Crumb>,
    pub sections: Vec<Section>,
    pub windows: Vec<Win>,
    pub links: Vec<Link>,
    pub selected: Option<WinId>,
    pub views_lit: bool,
    pub zoom_percent: u32,
    pub inbox: u32,
    pub numbers: Vec<clerse_theme::components::RailChat>,
    pub minimap: bool,
    pub sample_data: bool,
    pub focus: bool,
    pub expanded: Option<Expanded>,
}

impl Scene {
    pub fn tiled(&self, w: &Win) -> bool {
        let tiles = |s: &Section| s.tiled.is_some();
        w.kind == WinKind::Thread
            && (self.sections.iter()).any(|s| Some(s.id) == w.section && tiles(s))
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded.is_some()
    }

    pub fn text_shown(&self, section: Option<SectionId>, zoom: f32) -> f32 {
        let names = crate::canvas::camera::names_shown(zoom);
        if names == 0. || self.is_expanded() {
            return 1.;
        }
        let here = (self.sections.iter()).find(|s| Some(s.id) == section);
        let chat = here.and_then(|s| s.tiled.as_ref()).map(|t| t.chat);
        let named = self.numbers.iter().any(|n| Some(n.id) == chat);
        if named { 1. - names } else { 1. }
    }

    pub fn map_ask(&self) -> crate::canvas::fit::MapAsk {
        use crate::canvas::fit::MapAsk;
        match (self.is_expanded(), self.minimap) {
            (true, _) => MapAsk::Hidden,
            (false, true) => MapAsk::Open,
            (false, false) => MapAsk::Folded,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expanded {
    pub win: WinId,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Crumb {
    pub text: String,
    pub mono: bool,
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub id: SectionId,
    pub label: gpui::SharedString,
    pub count: Option<u32>,
    pub rect: Rect,
    pub tiled: Option<Tiled>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tiled {
    pub chat: clerse_protocol::NodeId,
    pub state: clerse_theme::components::SectionState,
    pub pinned: Option<bool>,
    pub gutters: Vec<crate::canvas::section::Gutter>,
    pub views: Vec<crate::canvas::views_window::ViewsWin>,
    pub symbols: Vec<crate::canvas::views_window::Symbol>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    pub fn moved(self, (dx, dy): (f32, f32)) -> Rect {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }
}

pub fn intersects(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[derive(Debug, Clone, PartialEq)]
pub struct Win {
    pub id: WinId,
    pub section: Option<SectionId>,
    pub kind: WinKind,
    pub title: String,
    pub meta: Option<String>,
    pub status: TabStatus,
    pub turn_time: Option<String>,
    pub mode: Option<(clerse_protocol::PermissionMode, clerse_protocol::Driver)>,
    pub unsent: bool,
    pub folded: bool,
    pub dimmed: bool,
    pub clay: bool,
    pub own: bool,
    pub scroll_end: bool,
    pub picked: bool,
    pub linked: bool,
    pub scale: f32,
    pub branch: Option<String>,
    pub pane: Option<crate::chat::pane::WindowKind>,
    pub rect: Rect,
    pub body: Body,
    pub about: Option<About>,
    pub side: crate::chat::side::Side,
    pub remote: Option<crate::chat::remote::Remote>,
    pub live_file: Option<std::path::PathBuf>,
}

impl Win {
    pub fn new(id: WinId, kind: WinKind, title: impl Into<String>, rect: Rect, body: Body) -> Self {
        Win {
            id,
            section: None,
            kind,
            title: title.into(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            mode: None,
            unsent: false,
            folded: false,
            dimmed: false,
            clay: false,
            own: false,
            scroll_end: false,
            picked: false,
            linked: false,
            scale: 1.0,
            branch: None,
            pane: None,
            rect,
            body,
            about: None,
            side: Default::default(),
            remote: None,
            live_file: None,
        }
    }

    pub fn looks_like(&self, other: &Win) -> bool {
        let Win {
            id,
            section,
            kind,
            title,
            meta,
            status,
            turn_time,
            mode,
            unsent,
            folded,
            dimmed,
            clay,
            own,
            scroll_end,
            picked,
            linked,
            scale,
            branch,
            pane,
            rect,
            body,
            about,
            side,
            remote,
            live_file,
        } = self;
        *id == other.id
            && *section == other.section
            && *kind == other.kind
            && *title == other.title
            && *meta == other.meta
            && *status == other.status
            && *turn_time == other.turn_time
            && *mode == other.mode
            && *unsent == other.unsent
            && *folded == other.folded
            && *dimmed == other.dimmed
            && *clay == other.clay
            && *own == other.own
            && *scroll_end == other.scroll_end
            && *picked == other.picked
            && *linked == other.linked
            && *scale == other.scale
            && *branch == other.branch
            && *pane == other.pane
            && (rect.w, rect.h) == (other.rect.w, other.rect.h)
            && *body == other.body
            && *about == other.about
            && *side == other.side
            && *remote == other.remote
            && *live_file == other.live_file
    }

    pub fn agent(&self) -> AgentLook {
        let of_chat = self
            .mode
            .map(|(_, driver)| crate::derive::agent_look(driver));
        let of_helper = || self.side.head.as_ref()?.agent;
        of_chat.or_else(of_helper).unwrap_or(AgentLook::Claude)
    }

    pub fn is_chat(&self) -> bool {
        self.pane == Some(crate::chat::pane::WindowKind::Chat)
    }

    pub fn is_own_chat(&self) -> bool {
        self.is_chat() || self.pane == Some(crate::chat::pane::WindowKind::Detached)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct About {
    pub text: String,
    pub agent: gpui::SharedString,
    pub describes: bool,
    pub by_agent: bool,
    pub rewriting: bool,
}

impl About {
    pub fn shown(&self) -> Option<&str> {
        (!self.text.is_empty()).then_some(self.text.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinKind {
    Thread,
    Diff,
    Terminal,
    File,
    Pdf,
    Note,
    Figure,
    LiveTerminal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabStatus {
    None,
    Thinking,
    Reading,
    Editing,
    Running,
    Writing,
    Compacting,
    Waiting,
    Failed,
    Stopped,
    Idle(String),
}

impl TabStatus {
    pub fn live(&self) -> bool {
        matches!(
            self,
            TabStatus::Thinking
                | TabStatus::Reading
                | TabStatus::Editing
                | TabStatus::Running
                | TabStatus::Writing
                | TabStatus::Compacting
        )
    }

    pub fn word(&self) -> &str {
        match self {
            TabStatus::None => "",
            TabStatus::Thinking => "thinking",
            TabStatus::Reading => "reading",
            TabStatus::Editing => "editing",
            TabStatus::Running => "running",
            TabStatus::Writing => "writing",
            TabStatus::Compacting => "compacting",
            TabStatus::Waiting => "waiting for you",
            TabStatus::Failed => "failed",
            TabStatus::Stopped => "stopped",
            TabStatus::Idle(aged) => aged,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    None,
    Waiting,
    Running,
    Idle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffBanner {
    pub text: String,
    pub failed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Rows(std::sync::Arc<Vec<Item>>);

impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl From<Vec<Item>> for Rows {
    fn from(items: Vec<Item>) -> Self {
        Rows(items.into())
    }
}

impl FromIterator<Item> for Rows {
    fn from_iter<I: IntoIterator<Item = Item>>(items: I) -> Self {
        Vec::from_iter(items).into()
    }
}

impl std::ops::Deref for Rows {
    type Target = Vec<Item>;
    fn deref(&self) -> &Vec<Item> {
        &self.0
    }
}

impl std::ops::DerefMut for Rows {
    fn deref_mut(&mut self) -> &mut Vec<Item> {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl<'a> IntoIterator for &'a Rows {
    type Item = &'a Item;
    type IntoIter = std::slice::Iter<'a, Item>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hunks {
    Count(usize),
    Jumps(std::sync::Arc<[usize]>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRows {
    rows: std::sync::Arc<[DiffLine]>,
    one_sided: bool,
}

impl DiffRows {
    pub fn one_sided(&self) -> bool {
        self.one_sided
    }
}

impl From<Vec<DiffLine>> for DiffRows {
    fn from(rows: Vec<DiffLine>) -> Self {
        let no = |kind| rows.iter().all(|r| r.kind != kind);
        DiffRows {
            one_sided: no(DiffKind::Context) && (no(DiffKind::Removed) || no(DiffKind::Added)),
            rows: rows.into(),
        }
    }
}

impl std::ops::Deref for DiffRows {
    type Target = [DiffLine];
    fn deref(&self) -> &[DiffLine] {
        &self.rows
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    Thread {
        items: Rows,
        composer: Composer,
    },
    Unified {
        path: String,
        rows: DiffRows,
        added: usize,
        removed: usize,
        banner: Option<DiffBanner>,
        new_file: bool,
        hunks: Hunks,
    },
    Code {
        lines: std::sync::Arc<[String]>,
        lang: CodeLang,
        first: u32,
        footer: Option<String>,
    },
    Blank {
        want: Want,
    },
    Terminal {
        lines: std::sync::Arc<[String]>,
        footer: Option<String>,
    },
    Progress {
        plan: Vec<PlanStep>,
        mine: Vec<(String, bool)>,
    },
    Image {
        name: String,
        media_type: String,
        bytes: ImageBytes,
    },
    Note {
        text: String,
    },
    Figure {
        source: String,
        takes_btw: bool,
    },
    Copy(super::changes::CopyChanges),
    LiveTerminal {
        running: bool,
    },
    Empty,
}

#[derive(Debug, Clone)]
pub struct ImageBytes(pub std::sync::Arc<[u8]>);

impl PartialEq for ImageBytes {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl From<Vec<u8>> for ImageBytes {
    fn from(v: Vec<u8>) -> Self {
        Self(v.into())
    }
}

impl From<&[u8]> for ImageBytes {
    fn from(s: &[u8]) -> Self {
        Self(s.into())
    }
}

impl From<std::sync::Arc<[u8]>> for ImageBytes {
    fn from(a: std::sync::Arc<[u8]>) -> Self {
        Self(a)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub number: Option<u32>,
    pub new_number: Option<u32>,
    pub text: String,
    pub kind: DiffKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLang {
    Plain,
    Rust,
    Markdown,
}

impl CodeLang {
    pub fn of_path(path: &str) -> CodeLang {
        match path.rsplit_once('.').map(|(_, ext)| ext) {
            Some("rs") => CodeLang::Rust,
            Some("md") => CodeLang::Markdown,
            _ => CodeLang::Plain,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Image,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Added,
    Removed,
    Context,
    Gap,
}

impl From<DiffKind> for clerse_theme::components::DiffKind {
    fn from(kind: DiffKind) -> Self {
        use DiffKind as K;
        use clerse_theme::components as ui;
        match kind {
            K::Added => ui::DiffKind::Added,
            K::Removed => ui::DiffKind::Removed,
            K::Context => ui::DiffKind::Context,
            K::Gap => ui::DiffKind::Gap,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoChange {
    Added = 0,
    Removed = 1,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    User {
        blocks: Blocks,
        files: Vec<clerse_protocol::AttachmentRef>,
        attempts: Vec<clerse_theme::components::Attempts>,
        unsent: bool,
        from: Option<ByChat>,
    },
    Assistant {
        blocks: Blocks,
        attachments: Vec<Attachment>,
        streaming: bool,
        after: After,
        fixes: Option<clerse_theme::components::FormulaFixes>,
    },
    Tool(ToolRow),
    ToolGroup(ToolGroup),
    Changed(ChangedRow),
    SameFile(SameFile),
    ToolsFolded(Vec<Item>),
    Plan(Vec<PlanStep>),
    PlanNote {
        done: usize,
        total: usize,
    },
    Stopped(Option<String>),
    Quiet(String),
    Failed {
        why: String,
        more: Option<String>,
    },
    Permission(PermissionCard),
    Folder {
        card: std::sync::Arc<FolderCard>,
        note: String,
        can_wait: bool,
    },
    Repos {
        since: clerse_protocol::NodeId,
        change: RepoChange,
        words: String,
    },
    Question {
        question: String,
        options: Vec<String>,
    },
    Woken(String),
    NowOn(String),
    Compacted(String),
    ShellEnded {
        shell: clerse_protocol::ShellId,
        text: String,
        told: bool,
        agent: String,
    },
    ShellRights {
        shell: clerse_protocol::ShellId,
        text: String,
    },
    AgentRights {
        text: String,
        stop: Option<(clerse_protocol::NodeId, usize)>,
    },
    Note(Told),
    Silent {
        what: Stoppable,
        told: Told,
    },
    Output {
        n: u64,
        line: std::sync::Arc<str>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub lead: Option<&'static str>,
    pub name: String,
    pub says: &'static str,
}

impl std::fmt::Display for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let lead = self.lead.map(|lead| format!("{lead} "));
        let says = format!("{}{} {}", lead.unwrap_or_default(), self.name, self.says);
        f.write_str(says.trim_end())
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct After {
    pub plan: Option<(usize, usize)>,
    pub card: Option<Vec<PlanStep>>,
    pub tools: Vec<Item>,
}

impl Item {
    pub fn reply(blocks: impl Into<Blocks>, attachments: Vec<Attachment>, streaming: bool) -> Item {
        Item::Assistant {
            blocks: blocks.into(),
            attachments,
            streaming,
            after: After::default(),
            fixes: None,
        }
    }

    pub fn plan_note(&self) -> Option<(usize, usize)> {
        match self {
            Item::PlanNote { done, total } => Some((*done, *total)),
            Item::Plan(steps) => {
                let done = steps.iter().filter(|s| s.state == PlanState::Done);
                Some((done.count(), steps.len()))
            }
            Item::Assistant { after, .. } => after.plan,
            _ => None,
        }
    }

    pub fn plan_card(&self) -> Option<&[PlanStep]> {
        match self {
            Item::Plan(steps) => Some(steps),
            Item::Assistant { after, .. } => after.card.as_deref(),
            _ => None,
        }
    }

    pub fn minimised(&self) -> &[Item] {
        match self {
            Item::Assistant { after, .. } => &after.tools,
            Item::ToolsFolded(v) => v,
            _ => &[],
        }
    }

    pub fn user(blocks: impl Into<Blocks>) -> Item {
        Item::User {
            blocks: blocks.into(),
            files: vec![],
            attempts: vec![],
            unsent: false,
            from: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ByChat {
    pub chat: Option<clerse_protocol::NodeId>,
    pub in_auto: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sender {
    Chat {
        id: clerse_protocol::NodeId,
        project: clerse_protocol::ProjectId,
        name: String,
        agent: clerse_theme::components::AgentLook,
    },
    Gone,
    Unknown,
}

impl Sender {
    pub fn agent(&self) -> Option<clerse_theme::components::AgentLook> {
        match self {
            Sender::Chat { agent, .. } => Some(*agent),
            Sender::Gone | Sender::Unknown => None,
        }
    }

    pub fn drawn(&self) -> clerse_theme::components::FromWho {
        let (name, opens) = match self {
            Sender::Chat { id, name, .. } => (name.as_str(), Some(*id)),
            Sender::Gone => ("a chat that is gone", None),
            Sender::Unknown => ("another chat", None),
        };
        clerse_theme::components::FromWho {
            name: name.to_string().into(),
            opens,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanStep {
    pub text: String,
    pub state: PlanState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanState {
    Todo,
    Doing,
    Done,
}

impl From<PlanState> for clerse_theme::components::PlanMark {
    fn from(s: PlanState) -> Self {
        match s {
            PlanState::Todo => Self::Todo,
            PlanState::Doing => Self::Doing,
            PlanState::Done => Self::Done,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Waiting,
    Done,
    Failed,
    Stopped,
}

impl ToolState {
    pub fn busy(self) -> bool {
        matches!(self, ToolState::Running | ToolState::Waiting)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowTime {
    Says(String),
    Ran { from: i64, to: i64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolRow {
    pub verb: String,
    pub target: String,
    pub file: Option<String>,
    pub stat: Option<String>,
    pub time: Option<RowTime>,
    pub state: ToolState,
    pub index: usize,
    pub opens: bool,
    pub also: Option<AlsoEdited>,
    pub background: Option<SideKind>,
    pub command: Option<CommandRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandRow {
    pub says: CommandSays,
    pub risk: Option<Risk>,
    pub open: Option<OpenCommand>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCommand {
    pub command: gpui::SharedString,
    pub lines: Arc<[CommandLine]>,
    pub unfolded: BTreeSet<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskedToRun {
    pub command: gpui::SharedString,
    pub shown: clerse_theme::components::AskedCommand,
}

impl ToolRow {
    pub fn over(&self) -> bool {
        self.background.is_some() || !self.state.busy()
    }

    pub fn time_text(&self) -> Option<String> {
        Some(match self.time.as_ref()? {
            RowTime::Says(words) => words.clone(),
            RowTime::Ran { from, to } if self.background.is_some() => {
                crate::derive::run_time((to - from) / 1000)
            }
            RowTime::Ran { from, to } => crate::derive::tool_run_time(to - from),
        })
    }

    pub fn note(&self) -> String {
        let time = self.time_text();
        let (stat, time) = (self.stat.as_deref(), time.as_deref());
        let said = match self.state {
            _ if self.verb == "$" || self.background.is_some() => {
                return [stat, time]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("  ");
            }
            ToolState::Done | ToolState::Failed => stat.or(time),
            ToolState::Running | ToolState::Waiting | ToolState::Stopped => time.or(stat),
        };
        said.unwrap_or_default().to_string()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChangedRow {
    pub row: ToolRow,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlsoEdited {
    pub win: WinId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolGroup {
    pub lead: String,
    pub rest: String,
    pub stat: Option<String>,
    pub state: ToolState,
    pub rows: Vec<ToolRow>,
    pub open: bool,
    pub warn: Option<String>,
}

pub use crate::markdown::Inline as Span;
pub use crate::markdown::{Block, Blocks};

#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub opens: Option<WinId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderCard {
    pub driver: clerse_protocol::Driver,
    pub path: gpui::SharedString,
    pub title: gpui::SharedString,
    pub shown_path: gpui::SharedString,
    pub parts: Vec<FolderPart>,
    pub question: gpui::SharedString,
    pub seen: gpui::SharedString,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderPart {
    pub label: gpui::SharedString,
    pub texts: Vec<gpui::SharedString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PermissionCard {
    pub request_id: String,
    pub question: usize,
    pub title: String,
    pub command: String,
    pub asked: Option<AskedToRun>,
    pub active: bool,
    pub place: clerse_theme::components::CommandPlace,
    pub seconds_left: Option<u32>,
    pub options: Vec<PermOption>,
    pub files: std::sync::Arc<[AskFile]>,
    pub open: bool,
    pub opening: Option<clerse_theme::components::PermOpening>,
    pub details: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskFile {
    pub path: String,
    pub change: Option<&'static str>,
    pub added: usize,
    pub removed: usize,
    pub rows: Vec<DiffLine>,
}

impl PermissionCard {
    pub fn is_question(&self) -> bool {
        self.options.first().is_some_and(|o| o.key == "1")
    }

    pub fn takes_several(&self) -> bool {
        self.options.iter().any(|o| o.picked.is_some())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SameFile {
    pub file: String,
    pub branch: String,
    pub workers: Vec<clerse_protocol::NodeId>,
    pub by: Option<(clerse_protocol::NodeId, gpui::SharedString)>,
    pub paths: Vec<String>,
}

impl SameFile {
    pub fn more(&self) -> usize {
        self.paths.len() - 1
    }

    pub fn words(&self) -> String {
        let (file, branch) = (&self.file, &self.branch);
        let what = match self.more() {
            0 => format!("{file} is also changed in {branch}"),
            n => format!("{file} and {n} more are also changed in {branch}"),
        };
        match &self.by {
            Some((_, name)) => format!("{what} by {name}"),
            None => what,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PermOption {
    pub key: String,
    pub label: String,
    pub short: Option<String>,
    pub tip: Option<String>,
    pub primary: bool,
    pub picked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Composer {
    Full {
        branch: String,
        placeholder: gpui::SharedString,
        mode: &'static str,
        context_tokens: String,
        context_fill: f32,
        context_base: Option<f32>,
        context: std::sync::Arc<clerse_theme::components::ContextData>,
        model: String,
        model_id: Option<String>,
        effort: String,
        agents: clerse_theme::components::Ends,
        repos: Option<std::rc::Rc<[clerse_theme::components::Folder]>>,
        copies: Option<std::rc::Rc<clerse_theme::components::Copies>>,
    },
    Compact {
        placeholder: String,
    },
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Attachment,
    Branch,
    ViewLinked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub kind: LinkKind,
    pub from_win: WinId,
    pub from_item: usize,
    pub from_attachment: Option<usize>,
    pub to_win: WinId,
}

#[cfg(any(test, feature = "test-support"))]
impl Scene {
    pub fn validate(&self) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        for w in &self.windows {
            if !ids.insert(w.id) {
                return Err(format!("duplicate window id {}", w.id));
            }
        }
        let mut sids = std::collections::HashSet::new();
        for s in &self.sections {
            if !sids.insert(s.id) {
                return Err(format!("duplicate section id {}", s.id));
            }
        }
        for w in &self.windows {
            if let Some(s) = w.section
                && !sids.contains(&s)
            {
                return Err(format!("window {} in missing section {s}", w.id));
            }
        }
        if let Some(s) = self.selected
            && !ids.contains(&s)
        {
            return Err(format!("selected window {s} missing"));
        }
        if self.focus && self.selected.is_none() {
            return Err("focus stage needs a selected window".into());
        }
        for w in &self.windows {
            if (w.kind == WinKind::Thread) != w.pane.is_some() {
                return Err(format!("window {}: a thread has a pane, a View none", w.id));
            }
            if let (Some(p), Body::Thread { composer, .. }) = (w.pane, &w.body)
                && (p.look().text_box == crate::chat::pane::TextBox::Absent)
                    != matches!(composer, Composer::Absent)
            {
                return Err(format!("window {}: only a shell has no text box", w.id));
            }
        }
        for w in &self.windows {
            if let Body::Thread { items, .. } = &w.body {
                for it in items {
                    if let Item::Assistant { attachments, .. } = it {
                        for a in attachments {
                            if let Some(t) = a.opens
                                && !ids.contains(&t)
                            {
                                return Err(format!("attachment target {t} missing"));
                            }
                        }
                    }
                }
            }
        }
        for l in &self.links {
            if !ids.contains(&l.to_win) {
                return Err(format!("link to missing window {}", l.to_win));
            }
            let Some(from) = self.windows.iter().find(|w| w.id == l.from_win) else {
                return Err(format!("link from missing window {}", l.from_win));
            };
            let Body::Thread { items, .. } = &from.body else {
                return Err(format!("link from non-thread window {}", l.from_win));
            };
            let Some(item) = items.get(l.from_item) else {
                return Err(format!("link from missing item {}", l.from_item));
            };
            if let Some(i) = l.from_attachment {
                match item {
                    Item::Assistant { attachments, .. } if i < attachments.len() => {}
                    _ => return Err(format!("link from missing attachment {i}")),
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::About;
    use crate::fixtures;

    #[test]
    fn a_window_that_only_moved_looks_the_same_and_a_resized_one_does_not() {
        let scene = fixtures::load("canvas-1").unwrap();
        let win = &scene.windows[0];
        let mut other = win.clone();
        other.rect.x += 10.;
        other.rect.y -= 10.;
        assert!(win.looks_like(&other));
        other.rect.w += 1.;
        assert!(!win.looks_like(&other));
        other.rect = win.rect;
        other.title.push('!');
        assert!(!win.looks_like(&other));
    }

    #[test]
    fn the_description_row_is_the_description_alone_and_absent_without_one() {
        let about = |text: &str, by_agent, rewriting| About {
            text: text.into(),
            agent: "Claude".into(),
            describes: true,
            by_agent,
            rewriting,
        };
        assert_eq!(about("", false, false).shown(), None);
        assert_eq!(about("", false, true).shown(), None);
        let text = "Why the replay drops lines";
        for (by_agent, rewriting) in [(false, false), (true, false), (true, true)] {
            assert_eq!(about(text, by_agent, rewriting).shown(), Some(text));
        }
    }

    #[test]
    fn rejects_link_to_missing_window() {
        let mut s = fixtures::load("canvas-1").unwrap();
        s.links[0].to_win = 999;
        assert!(s.validate().is_err());
    }
}
