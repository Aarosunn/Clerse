use std::collections::HashSet;

use crate::state::side_windows::SideKind;

/// Thread windows: the head `NodeId`; Views: see `viewer::view_win`; pinned files:
/// `derive::pinned_win`.
pub type WinId = u64;
pub type SectionId = u32;
pub type StackId = u32;

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub crumb: Vec<Crumb>,
    pub sections: Vec<Section>,
    pub windows: Vec<Win>,
    pub links: Vec<Link>,
    pub selected: Option<WinId>,
    /// The colour is at a Views window (`ViewsWin::sel`), not at the selected window.
    pub views_lit: bool,
    pub zoom_percent: u32,
    /// Pending approvals badge on the rail.
    pub inbox: u32,
    pub minimap: bool,
    pub sample_data: bool,
    pub focus: bool,
    pub expanded: Option<Expanded>,
}

impl Scene {
    pub fn line_drawn(&self, l: &Link) -> bool {
        if l.kind == LinkKind::Attachment {
            return false;
        }
        let tiled = |id: WinId| {
            let s = self.windows.iter().find(|w| w.id == id)?.section?;
            (self.sections.iter()).find(|x| x.id == s && x.tiled.is_some())?;
            Some(s)
        };
        let from = tiled(l.from_win);
        from.is_none() || from != tiled(l.to_win)
    }

    /// Window `w` is a chat or branch tiled in its chat's section. A chat alone in it is not.
    pub fn tiled(&self, w: &Win) -> bool {
        let tiles = |s: &Section| s.tiled.as_ref().is_some_and(|t| t.alone.is_none());
        w.kind == WinKind::Thread
            && (self.sections.iter()).any(|s| Some(s.id) == w.section && tiles(s))
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded.is_some()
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

/// A chat in full screen, drawn at `rect` (canvas px) while its own `Win::rect` stays.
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
    pub label: String,
    pub count: Option<u32>,
    pub detail: Option<String>,
    pub dot: Dot,
    pub label_inset: f32,
    pub rect: Rect,
    /// A chat's section, drawn with its folder tab; `None`: a plain labelled fill.
    pub tiled: Option<Tiled>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tiled {
    /// The chat's root node.
    pub chat: clerse_protocol::NodeId,
    /// The window of a chat that stands alone in it, untiled (`section::alone`).
    pub alone: Option<Rect>,
    pub state: clerse_theme::components::SectionState,
    pub gutters: Vec<crate::canvas::section::Gutter>,
    pub views: Vec<crate::canvas::views_window::ViewsWin>,
    pub symbols: Vec<crate::canvas::views_window::Symbol>,
}

/// Canvas px.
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
}

#[derive(Debug, Clone, PartialEq)]
pub struct Win {
    pub id: WinId,
    pub section: Option<SectionId>,
    pub kind: WinKind,
    pub title: String,
    /// Small word beside the title of a window that is not a chat: "p. 4", "+18 −2".
    pub meta: Option<String>,
    pub status: TabStatus,
    pub turn_time: Option<String>,
    /// With the CLI it holds for. `None`: not a chat.
    pub mode: Option<(clerse_protocol::PermissionMode, clerse_protocol::Driver)>,
    pub folded: bool,
    /// Back to front in the order of `Scene::windows`; the last one has the body.
    pub stack: Option<StackId>,
    pub dimmed: bool,
    /// A window of a chat other than the selected one: recoloured to clay.
    pub clay: bool,
    /// A View card opened from the selected window.
    pub own: bool,
    /// The body starts scrolled to its end (a thread shown mid-conversation).
    pub scroll_end: bool,
    /// The View clicked last, not [`Scene::selected`].
    pub picked: bool,
    pub linked: bool,
    /// Of its content, relative to the canvas.
    pub scale: f32,
    pub branch: Option<String>,
    /// Which window of the engine a thread window is (`chat::pane`); `None`: a View card.
    pub pane: Option<crate::chat::pane::WindowKind>,
    pub rect: Rect,
    pub body: Body,
    /// `None`: no description row.
    pub about: Option<About>,
    pub side: crate::chat::side::Side,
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
            folded: false,
            stack: None,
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
            folded,
            stack,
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
        } = self;
        *id == other.id
            && *section == other.section
            && *kind == other.kind
            && *title == other.title
            && *meta == other.meta
            && *status == other.status
            && *turn_time == other.turn_time
            && *mode == other.mode
            && *folded == other.folded
            && *stack == other.stack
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
    /// Empty: no row.
    pub text: String,
    pub agent: gpui::SharedString,
    /// The chat's agent can be asked to write it.
    pub describes: bool,
    pub by_agent: bool,
    /// A `chat.describe` is out.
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
}

/// The live ones are a guess from what has streamed: the protocol has no phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabStatus {
    /// Not a chat, or nothing sent yet.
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
    /// When the last message was.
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
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffBanner {
    pub text: String,
    /// Not when the user rejected it.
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

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    Thread {
        items: Rows,
        composer: Composer,
    },
    Diff {
        before: Vec<DiffLine>,
        after: Vec<DiffLine>,
    },
    /// One file's edits. The rows have the CLI's line numbers, else numbers from 1 in the edit's
    /// own text.
    Unified {
        path: String,
        rows: std::sync::Arc<[DiffLine]>,
        banner: Option<DiffBanner>,
        new_file: bool,
        /// Separate changes: a MultiEdit has several.
        hunks: usize,
    },
    /// `first`: the first line's number.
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
    /// Board card.
    Summary {
        spans: Vec<Span>,
        streaming: bool,
        /// First footer part: "writing", "running 0:48", "1 h ago".
        meta: String,
        /// Second footer part, plain: "4 messages".
        note: Option<String>,
        added: Option<String>,
        removed: Option<String>,
    },
    /// `plan`: the daemon's. `mine`: the user's own items, stored as the tab's text.
    Progress {
        plan: Vec<PlanStep>,
        mine: Vec<(String, bool)>,
    },
    /// `media_type`: `image/png|jpeg|gif|webp`.
    Image {
        name: String,
        media_type: String,
        bytes: ImageBytes,
    },
    /// `text`: what the daemon last stored.
    Note {
        text: String,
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
    pub number: u32,
    /// A context line's number in the new file, where it differs from `number` (the old one).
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
    /// The "n unchanged lines" row between two hunks; only `text` is shown.
    Gap,
}

#[derive(Debug, Clone)]
pub struct Blocks(pub std::sync::Arc<[Block]>);

impl Default for Blocks {
    fn default() -> Self {
        Self(std::sync::Arc::from([]))
    }
}

impl Blocks {
    pub fn as_arc(&self) -> std::sync::Arc<[Block]> {
        std::sync::Arc::clone(&self.0)
    }
}

impl std::ops::Deref for Blocks {
    type Target = [Block];
    fn deref(&self) -> &[Block] {
        &self.0
    }
}

impl PartialEq for Blocks {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl Eq for Blocks {}

impl PartialEq<[Block]> for Blocks {
    fn eq(&self, other: &[Block]) -> bool {
        &*self.0 == other
    }
}

impl<const N: usize> PartialEq<[Block; N]> for Blocks {
    fn eq(&self, other: &[Block; N]) -> bool {
        &*self.0 == other.as_slice()
    }
}

impl PartialEq<Vec<Block>> for Blocks {
    fn eq(&self, other: &Vec<Block>) -> bool {
        &*self.0 == other.as_slice()
    }
}

impl From<Vec<Block>> for Blocks {
    fn from(v: Vec<Block>) -> Self {
        Self(std::sync::Arc::from(v))
    }
}

impl From<std::sync::Arc<[Block]>> for Blocks {
    fn from(a: std::sync::Arc<[Block]>) -> Self {
        Self(a)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// `attempts`: the versions beside it, outermost first (ADR 0024). `unsent`: a branch that has
    /// no message yet.
    User {
        blocks: Blocks,
        files: Vec<clerse_protocol::AttachmentRef>,
        attempts: Vec<clerse_theme::components::Attempts>,
        unsent: bool,
    },
    Assistant {
        blocks: Blocks,
        attachments: Vec<Attachment>,
        streaming: bool,
        after: After,
    },
    Tool(ToolRow),
    ToolGroup(ToolGroup),
    /// Finished tool lines minimised, with no sentence before them to carry their wrenches.
    ToolsFolded(Vec<Item>),
    /// In place of the thread's last Task tool line.
    Plan(Vec<PlanStep>),
    /// The dismissed plan.
    PlanNote {
        done: usize,
        total: usize,
    },
    /// How long it ran, if known.
    Stopped(Option<String>),
    /// Nothing has come of the running reply for some minutes.
    Quiet(String),
    /// `more`: the last lines of what the CLI said.
    Failed {
        why: String,
        more: Option<String>,
    },
    Permission(PermissionCard),
    /// `bool`: a message or a click waits, so there is a "Not now".
    Folder(std::sync::Arc<FolderCard>, bool),
    /// Left by a finished reply: no CLI waits, an option is the next message.
    Question {
        question: String,
        options: Vec<String>,
    },
    /// Claude went on by itself, with what woke it.
    Woken(String),
    /// Another account from here on, or a session that was not told all of the chat.
    NowOn(String),
    Compacted(String),
    /// `told`: the model knows.
    ShellEnded {
        shell: clerse_protocol::ShellId,
        text: String,
        told: bool,
        agent: String,
    },
    /// It still runs with rights that its chat no longer has.
    ShellRights {
        shell: clerse_protocol::ShellId,
        text: String,
    },
    /// `stop`: the reply's chat, and how many agents a Stop there ends.
    AgentRights {
        text: String,
        stop: Option<(clerse_protocol::NodeId, usize)>,
    },
    /// `n`: counted from the command's start.
    Output {
        n: u64,
        line: std::sync::Arc<str>,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct After {
    /// Done of total.
    pub plan: Option<(usize, usize)>,
    /// The floating plan; `None` too when it was dismissed or pinned to a View.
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
        }
    }

    /// Done of total.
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
    /// On a permission card.
    Waiting,
    Done,
    Failed,
    /// Its turn is over and no result came.
    Stopped,
}

impl ToolState {
    pub fn busy(self) -> bool {
        matches!(self, ToolState::Running | ToolState::Waiting)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolRow {
    /// Bright lead: "$", "Edit", "Read", "Search", or the tool's name.
    pub verb: String,
    pub target: String,
    /// Lines changed by an edit: "+22 −4"; how a command ended: "exit 1", "12 passed ·".
    pub stat: Option<String>,
    /// How long it ran ("1.2s"): only for a tool this UI saw start and finish.
    pub time: Option<String>,
    pub state: ToolState,
    /// Position among its reply's tool uses (`NodeContent::tools`): which attachment it is.
    pub index: usize,
    pub opens: bool,
    /// Another window that also edited this file.
    pub also: Option<AlsoEdited>,
    /// Left running in the background.
    pub background: Option<SideKind>,
}

impl ToolRow {
    pub fn over(&self) -> bool {
        self.background.is_some() || !self.state.busy()
    }

    pub fn note(&self) -> String {
        let (stat, time) = (self.stat.as_deref(), self.time.as_deref());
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
    /// A file in it was also edited elsewhere.
    pub warn: Option<String>,
}

pub use crate::markdown::Block;
pub use crate::markdown::Inline as Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub kind: WinKind,
    pub opens: Option<WinId>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderCard {
    pub driver: clerse_protocol::Driver,
    pub parts: Vec<FolderPart>,
    pub question: gpui::SharedString,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderPart {
    pub label: gpui::SharedString,
    pub texts: Vec<gpui::SharedString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PermissionCard {
    pub request_id: String,
    pub title: String,
    pub command: String,
    /// The keys answer this one; the others wait for a click.
    pub active: bool,
    /// `command` stands on rows of its own, not beside the title.
    pub whole: bool,
    pub seconds_left: u32,
    pub options: Vec<PermOption>,
    pub files: std::sync::Arc<[AskFile]>,
    /// All rows of `files` show.
    pub open: bool,
    /// What else an allow covers.
    pub details: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskFile {
    pub path: String,
    /// "new" or "deleted".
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
pub struct PermOption {
    pub key: String,
    pub label: String,
    pub primary: bool,
    /// `None`: only one can be picked.
    pub picked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Composer {
    Full {
        branch: String,
        placeholder: gpui::SharedString,
        mode: &'static str,
        context_tokens: String,
        /// 0.0..=1.0
        context_fill: f32,
        /// A branch: the share that was there before its first message, if known.
        context_base: Option<f32>,
        context: std::sync::Arc<clerse_theme::components::ContextData>,
        model: String,
        /// Empty: nobody picked one.
        effort: String,
        /// Those that a Stop here ends.
        agents: usize,
    },
    Compact {
        placeholder: String,
    },
    /// A background shell.
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A window made by a message, not linked: no line is drawn.
    Attachment,
    Branch,
    ViewLinked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub kind: LinkKind,
    pub from_win: WinId,
    /// Into the source thread's items,
    pub from_item: usize,
    /// and that item's attachments.
    pub from_attachment: Option<usize>,
    pub to_win: WinId,
}

impl Scene {
    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        for w in &self.windows {
            if !ids.insert(w.id) {
                return Err(format!("duplicate window id {}", w.id));
            }
        }
        let mut sids = HashSet::new();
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
            if let Some(k) = w.stack
                && self
                    .windows
                    .iter()
                    .any(|o| o.stack == Some(k) && o.section != w.section)
            {
                return Err(format!("stack {k} spans sections"));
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
    fn only_a_linked_view_outside_its_section_has_a_line() {
        use super::LinkKind;
        let scene = fixtures::load("canvas-1").unwrap();
        let made = |l: &&super::Link| l.kind == LinkKind::Attachment;
        let mut line = scene.links.iter().find(made).unwrap().clone();
        assert!(!scene.line_drawn(&line));
        line.kind = LinkKind::ViewLinked;
        assert!(scene.line_drawn(&line));
    }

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
