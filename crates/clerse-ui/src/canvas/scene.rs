//! What a screen shows, independent of its source (fixture now, daemon later). No gpui.

use std::collections::HashSet;

use crate::state::side_windows::SideKind;

/// Thread windows: the head `NodeId`; Views: see `viewer::view_win`; pinned files: `derive::pinned_win`.
pub type WinId = u64;
pub type SectionId = u32;
/// Windows sharing a stack id are drawn as one stack of offset tabs.
pub type StackId = u32;

/// One screen: chrome state plus the canvas contents.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Top crumb, e.g. clerse / Permission timeouts / main.
    pub crumb: Vec<Crumb>,
    /// Labelled groups of windows.
    pub sections: Vec<Section>,
    /// Every window on the canvas.
    pub windows: Vec<Win>,
    /// Connection lines between windows.
    pub links: Vec<Link>,
    /// The one window with the solid tab and full composer.
    pub selected: Option<WinId>,
    /// The colour is at a Views window of the selected chat ([`ViewsWin::sel`]), not at the
    /// selected window: its tab and send button are grey.
    ///
    /// [`ViewsWin::sel`]: crate::canvas::views_window::ViewsWin::sel
    pub views_lit: bool,
    /// Canvas zoom, percent.
    pub zoom_percent: u32,
    /// Pending approvals badge on the rail.
    pub inbox: u32,
    /// Whether the minimap is shown.
    pub minimap: bool,
    /// Show the "sample data" tag (fixtures only).
    pub sample_data: bool,
    /// Focus stage: the bottom bar shows "Focus z" lit; windows marked `dimmed` recede.
    pub focus: bool,
    /// The chat window in full screen (C12), and the rect it fills; `None` on the plain canvas.
    pub expanded: Option<Expanded>,
}

impl Scene {
    /// Line `l` is drawn: not one between two windows of the same chat's section, whose tiles
    /// say what belongs together (UX page `.insec-line`), and not one to a View that is not linked:
    /// pulled out of its section it stands free (page `setLoose` drops `linked` and `fromChat`).
    /// The line stays in the scene: it still marks where it leaves from (margin icons, anchors).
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

    /// A chat window is in full screen: Views, View links and the minimap are hidden, the left
    /// popups stay shut and the hover radials do not show (C12, owner plan).
    pub fn is_expanded(&self) -> bool {
        self.expanded.is_some()
    }

    /// What the canvas wants of the minimap: open unless folded, and not drawn while a window
    /// is in full screen (artifact `.exp-on .pmap`: hidden, the frame drops its notch).
    pub fn map_ask(&self) -> crate::canvas::fit::MapAsk {
        use crate::canvas::fit::MapAsk;
        match (self.is_expanded(), self.minimap) {
            (true, _) => MapAsk::Hidden,
            (false, true) => MapAsk::Open,
            (false, false) => MapAsk::Folded,
        }
    }
}

/// A chat window in full screen (artifact `#win-max`, `.cwin.maxed`): it is drawn over
/// everything at `rect`, while its own rect (`Win::rect`) stays what layout, pushes, carries and
/// the section frame use, so nothing else moves (artifact `lay()`, `box.before`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expanded {
    pub win: WinId,
    /// Where it is drawn (canvas px): the canvas between the crumb and the bottom bar at 80%.
    pub rect: Rect,
}

/// One crumb segment.
#[derive(Debug, Clone, PartialEq)]
pub struct Crumb {
    pub text: String,
    /// Drawn in the mono face (branch names).
    pub mono: bool,
    /// The bigger, brighter segment.
    pub current: bool,
}

/// A labelled group of windows with a faint fill.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub id: SectionId,
    pub label: String,
    pub count: Option<u32>,
    /// Secondary part of the label, drawn dimmer: lanes show "from turn 2".
    pub detail: Option<String>,
    /// Status dot before the label (the board's "Waiting on you" column).
    pub dot: Dot,
    /// Extra x offset of the label from the section's left edge (lanes leave room for the gutter lines).
    pub label_inset: f32,
    pub rect: Rect,
    /// A chat's section, drawn with its folder tab; `None`: a plain labelled fill.
    pub tiled: Option<Tiled>,
}

/// What a chat's section shows besides its windows.
#[derive(Debug, Clone, PartialEq)]
pub struct Tiled {
    /// The chat's root node.
    pub chat: clerse_protocol::NodeId,
    /// The window of a chat that stands alone in it, untiled (`section::alone`).
    pub alone: Option<Rect>,
    pub state: clerse_theme::components::SectionState,
    /// The room between its tiles, each a handle.
    pub gutters: Vec<crate::canvas::section::Gutter>,
    /// Its Views windows (`views_window`).
    pub views: Vec<crate::canvas::views_window::ViewsWin>,
    /// Its minimised Views windows, a round symbol each (`views_window::symbol_rect`).
    pub symbols: Vec<crate::canvas::views_window::Symbol>,
}

/// Canvas-space rectangle (fixtures: CSS px of a 1600x1000 screen).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// Whether point `(x, y)` is in the box, edges included.
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

/// A folder-shaped window.
#[derive(Debug, Clone, PartialEq)]
pub struct Win {
    pub id: WinId,
    pub section: Option<SectionId>,
    pub kind: WinKind,
    pub title: String,
    /// Small word beside the title of a window that is not a chat: "p. 4", "+18 −2".
    pub meta: Option<String>,
    /// What a chat is doing (`TabStatus::None` on every other kind of window).
    pub status: TabStatus,
    /// How long a chat's running turn has taken so far ("12s", "1m 4s"), drawn after the status.
    pub turn_time: Option<String>,
    /// A chat's stored permission mode (the pill in its head) and the CLI it holds for; `None` on
    /// every other window.
    pub mode: Option<(clerse_protocol::PermissionMode, clerse_protocol::Driver)>,
    /// A chat folded to its head and a strip of its body, or a minimised pinned file's tab.
    pub folded: bool,
    /// Member of a stack of same-kind windows (experiment folders). Stack order is back to
    /// front in `Scene::windows` order; the last member is the front one with a body.
    pub stack: Option<StackId>,
    /// Drawn faded (focus stage: everything except the centred window).
    pub dimmed: bool,
    /// A window of a chat other than the selected one: recoloured to clay.
    pub clay: bool,
    /// A View card opened from the window that is selected now: its head is a quiet brick. Whose
    /// card it is stands in `meta` when that is not simply its section's chat.
    pub own: bool,
    /// The body starts scrolled to its end (a thread shown mid-conversation).
    pub scroll_end: bool,
    /// The selected View (the one clicked last): its tab is drawn a step lighter. The chat
    /// selection (`Scene::selected`) is separate; brick marks only the selected chat.
    pub picked: bool,
    /// A View linked to a chat or branch: its chain is lit.
    pub linked: bool,
    /// Content scale of this window relative to the canvas (1.0 normal; small side windows are drawn reduced).
    pub scale: f32,
    /// Branch name shown on this thread's composer tab when it is selected ("main", "per-tool").
    pub branch: Option<String>,
    /// Which window of the engine a thread window is (`chat::pane`); `None`: a View card.
    pub pane: Option<crate::chat::pane::WindowKind>,
    pub rect: Rect,
    pub body: Body,
    /// A chat's one-line description row above its messages (`None`: no row; an empty chat and
    /// every window that is not a chat's own).
    pub about: Option<About>,
    /// Its agents and shells: the chips of a chat or branch, the head of a window that shows them.
    pub side: crate::chat::side::Side,
}

impl Win {
    /// A window with nothing special about it: in no section, open, at rest, at the canvas's scale.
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

    /// Whether the window looks the same as `other`, wherever on the canvas either stands: one
    /// that is only moved need not be drawn again.
    pub fn looks_like(&self, other: &Win) -> bool {
        // By name, so a new field has to be thought of here.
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

    /// A chat's own window (its main chain, or the empty project's "New chat"), not a branch or
    /// a View: only a chat goes full screen (C12).
    pub fn is_chat(&self) -> bool {
        self.pane == Some(crate::chat::pane::WindowKind::Chat)
    }

    /// A chat of its own, in its section or where `/clear` cut it loose as a branch: it closes.
    pub fn is_own_chat(&self) -> bool {
        self.is_chat() || self.pane == Some(crate::chat::pane::WindowKind::Detached)
    }
}

/// What a chat's description row says (artifact `.cdesc`, only the owner
/// writes it, unless the owner asks the chat's agent to).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct About {
    /// The stored description; empty: no row.
    pub text: String,
    /// Who writes one when asked: "Claude".
    pub agent: gpui::SharedString,
    /// It can be asked to.
    pub describes: bool,
    /// Claude wrote it (the owner pressed "Let Claude write it").
    pub by_agent: bool,
    /// A `chat.describe` is out: nothing shown changes until it answers.
    pub rewriting: bool,
}

impl About {
    /// The row's text, `None` while there is no description: the page draws no row then (no
    /// "Add a description" invitation, `.cdesc[data-empty]` is hidden) and never a "by Claude"
    /// or "Claude will rewrite" note (`.cdesc .cby { display: none !important }`).
    pub fn shown(&self) -> Option<&str> {
        (!self.text.is_empty()).then_some(self.text.as_str())
    }
}

/// What a window holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinKind {
    Thread,
    Diff,
    Terminal,
    File,
    Pdf,
    Note,
}

/// What a chat is doing, shown on its tab. Derived from the nodes (`derive::tab_status`); the
/// four live ones are a guess from what has streamed so far (the protocol has no "phase").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabStatus {
    /// Not a chat, or a chat with nothing sent yet: nothing is shown.
    None,
    /// Live: nothing has streamed yet.
    Thinking,
    /// Live: a Read / Grep / Glob is out.
    Reading,
    /// Live: an Edit / Write is out.
    Editing,
    /// Live: a Bash (or any other tool) is out.
    Running,
    /// Live: text is streaming.
    Writing,
    /// Live: the CLI summarises the chat to make room.
    Compacting,
    /// A permission request or question of this chat waits for the user.
    Waiting,
    /// The last turn ended in an error.
    Failed,
    /// The last turn was cancelled by the user.
    Stopped,
    /// Nothing is running: when the last message was ("4 min ago"), or a fixture's word ("merged").
    Idle(String),
}

impl TabStatus {
    /// A turn is running.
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

    /// The words on the tab ("" shows nothing).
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

/// Status dot before a section label (and, in the menu, a row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    None,
    Waiting,
    Running,
    Idle,
    Done,
}

/// The note over an edit that changed nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffBanner {
    pub text: String,
    /// The edit failed (drawn red); not set when the user rejected it.
    pub failed: bool,
}

/// The rows of a thread, shared: a window that did not change has the same ones in the next scene, and
/// comparing them is one look. Who writes to shared ones gets their own.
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

/// Window contents.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// Chat: items plus the reply box.
    Thread { items: Rows, composer: Composer },
    /// Side-by-side before/after.
    Diff {
        before: Vec<DiffLine>,
        after: Vec<DiffLine>,
    },
    /// One file's edits: path header, then the removed and added rows drawn side by side (old left,
    /// new right), under their numbers in the file where the CLI gave them, else numbered from 1
    /// in the edit's own text. `banner` is set when the edit did not apply.
    Unified {
        path: String,
        rows: std::sync::Arc<[DiffLine]>,
        banner: Option<DiffBanner>,
        /// The edit writes a whole new file (a Write): its head says so.
        new_file: bool,
        /// How many separate changes the edits hold (a MultiEdit has several): "hunk 1 of n".
        hunks: usize,
    },
    /// A file's lines under their numbers, in `lang`'s colours; `first` is the first line's
    /// number. `footer` is a small line under them (a path, a size).
    Code {
        lines: std::sync::Arc<[String]>,
        lang: CodeLang,
        first: u32,
        footer: Option<String>,
    },
    /// An empty image or file card: "Drop an image" / "Drop a file" and a Choose button.
    Blank { want: Want },
    /// Command output.
    Terminal {
        lines: std::sync::Arc<[String]>,
        footer: Option<String>,
    },
    /// Board card: the latest text of a thread plus a status footer ("writing +22 −4").
    Summary {
        spans: Vec<Span>,
        /// Text cursor at the end (still writing).
        streaming: bool,
        /// First footer part: "writing", "running 0:48", "1 h ago".
        meta: String,
        /// Second footer part, plain: "4 messages".
        note: Option<String>,
        /// "+22", drawn green.
        added: Option<String>,
        /// "−4", drawn red.
        removed: Option<String>,
    },
    /// A View's progress tab: Claude's plan (the daemon's, at the chat's tip)
    /// and the user's own items (stored as the tab's text).
    Progress {
        plan: Vec<PlanStep>,
        mine: Vec<(String, bool)>,
    },
    /// A View's image tab: the picture's bytes, drawn to fit the tab with its aspect kept.
    /// `media_type` is `image/png|jpeg|gif|webp`.
    Image {
        name: String,
        media_type: String,
        bytes: ImageBytes,
    },
    /// A View's note tab: an editor (`chat::note_editor`) holding `text`. The window draws the
    /// editor entity the workbench keeps for the tab; `text` is what the daemon last stored.
    Note { text: String },
    /// Nothing to draw (folded windows).
    Empty,
}

/// Shared encoded image bytes with an O(1) `Arc::ptr_eq` fast path for `PartialEq`, so
/// `ThreadWindow::apply` does not byte-compare megabytes on every `derive()`.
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

/// One diff line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub number: u32,
    /// A context line's number in the new file, where it differs from `number` (the old one).
    pub new_number: Option<u32>,
    pub text: String,
    pub kind: DiffKind,
}

/// What a code body is written in, for its colours (V17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLang {
    Plain,
    Rust,
    Markdown,
}

impl CodeLang {
    /// The language of a file by its name: `.rs` and `.md`, else plain.
    pub fn of_path(path: &str) -> CodeLang {
        match path.rsplit_once('.').map(|(_, ext)| ext) {
            Some("rs") => CodeLang::Rust,
            Some("md") => CodeLang::Markdown,
            _ => CodeLang::Plain,
        }
    }
}

/// What an empty card waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Image,
    File,
}

/// How a diff line changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Added,
    Removed,
    Context,
    /// The "n unchanged lines" row between two hunks; only `text` is shown.
    Gap,
}

/// Shared parsed Markdown blocks: O(1) clone across `PARSED` -> `Scene` -> `ThreadWindow` ->
/// `ui::markdown_arc`, and O(1) equality short-circuit when two frames share the same parse.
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

/// One entry in a thread.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A message from the user. `attempts`: the `‹ n/N ›` counters beside it when branches are
    /// docked on it (ADR 0024; this is the version shown), outer first. `unsent`: the text of a
    /// branch that has no message yet, shown in place. `files`: what was attached to it, over its
    /// text.
    User {
        blocks: Blocks,
        files: Vec<clerse_protocol::AttachmentRef>,
        attempts: Vec<clerse_theme::components::Attempts>,
        unsent: bool,
    },
    /// A reply from Claude, with margin icons for its attachments.
    Assistant {
        blocks: Blocks,
        attachments: Vec<Attachment>,
        /// Text cursor shown at the end (still writing).
        streaming: bool,
        /// What follows its last word on its line.
        after: After,
    },
    /// One tool use on its own line: `$ cargo test`, `Edit src/settings.rs +22 −4`.
    Tool(ToolRow),
    /// The reads and searches of a reply that follow each other, as one summary line.
    ToolGroup(ToolGroup),
    /// Finished tool lines minimised (`UiState::tools_min`) with no sentence before them to
    /// carry their wrenches (UX page `.tmin-bare`): a line of their own, each an `Item::Tool` or
    /// `Item::ToolGroup`.
    ToolsFolded(Vec<Item>),
    /// The thread's plan (the daemon's, from Claude's Task tools; `derive::plan_steps`), drawn as a
    /// card in place of the thread's last Task tool line.
    Plan(Vec<PlanStep>),
    /// The same list after its card was dismissed: `done` of `total`, one line that reopens it.
    PlanNote { done: usize, total: usize },
    /// A turn the user stopped: the reply above stays; the tag says how long it ran, if known.
    Stopped(Option<String>),
    /// Nothing has come of the running reply above for some minutes: a quiet line that says so.
    Quiet(String),
    /// A turn that ended in an error: a quiet line with the reason, and in its tip the last lines
    /// of what the CLI said (`more`), when that was more than one.
    Failed { why: String, more: Option<String> },
    /// An inline approval card.
    Permission(PermissionCard),
    /// The folder has its own Claude settings: may Claude use them? Kept by the model, never
    /// built while drawing.
    /// With "Not now" if a message or a click waits, and not only an agent.
    Folder(std::sync::Arc<FolderCard>, bool),
    /// A question a finished reply left (`state::Left`): no CLI waits, an option is the next
    /// message.
    Question {
        question: String,
        options: Vec<String>,
    },
    /// Claude went on by itself: a quiet line where the user's message would stand, with what woke it.
    Woken(String),
    /// Another account answers from here on, or a new session was not told all of the chat: a thin
    /// line above the message ("now on Codex", "12 older messages left out").
    NowOn(String),
    /// The CLI summarises the chat here, or has: a thin line in the reply ("compacting", "Claude
    /// summarised the chat so far").
    Compacted(String),
    /// A background command ended by itself: a quiet line, with a button that has the model told
    /// until it was (`told`).
    ShellEnded {
        shell: clerse_protocol::ShellId,
        text: String,
        told: bool,
        /// Who is told: "Claude", "Codex".
        agent: String,
    },
    /// A background command still runs with rights that its chat no longer has: a quiet line, with a
    /// Stop.
    ShellRights {
        shell: clerse_protocol::ShellId,
        text: String,
    },
    /// The same of an agent. `stop`: a Stop in the chat of this reply ends that many agents, all of its.
    AgentRights {
        text: String,
        stop: Option<(clerse_protocol::NodeId, usize)>,
    },
    /// Line `n` of a background command's output, counted from its start.
    Output { n: u64, line: std::sync::Arc<str> },
}

/// What a reply's text carries after its last word (UX page: inline after a `.prose`'s words):
/// the quiet Progress note (`.tplan-in`) and its minimised tool lines as wrenches (`.twrs`), whose
/// time and mark sit at the text's right end (`.ptail`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct After {
    /// The Progress note: done of total.
    pub plan: Option<(usize, usize)>,
    /// The plan whose card floats over the chat, unless it was dismissed or pinned to a View.
    pub card: Option<Vec<PlanStep>>,
    /// Minimised finished tool lines, in order: each an `Item::Tool` or `Item::ToolGroup`.
    pub tools: Vec<Item>,
}

impl Item {
    /// A reply with nothing after its last word.
    pub fn reply(blocks: impl Into<Blocks>, attachments: Vec<Attachment>, streaming: bool) -> Item {
        Item::Assistant {
            blocks: blocks.into(),
            attachments,
            streaming,
            after: After::default(),
        }
    }

    /// The Progress note this item shows (`done`, `total`): its own line, or after a reply's
    /// last words.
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

    /// The plan whose card floats over the chat, on the item that has its Progress note.
    pub fn plan_card(&self) -> Option<&[PlanStep]> {
        match self {
            Item::Plan(steps) => Some(steps),
            Item::Assistant { after, .. } => after.card.as_deref(),
            _ => None,
        }
    }

    /// Minimised tool lines it shows as wrenches (after a reply's text, or on a line of their own).
    pub fn minimised(&self) -> &[Item] {
        match self {
            Item::Assistant { after, .. } => &after.tools,
            Item::ToolsFolded(v) => v,
            _ => &[],
        }
    }

    /// A message of the user's with one attempt (no pill).
    pub fn user(blocks: impl Into<Blocks>) -> Item {
        Item::User {
            blocks: blocks.into(),
            files: vec![],
            attempts: vec![],
            unsent: false,
        }
    }
}

/// One line of Claude's task list.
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

/// How a tool use stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolState {
    Running,
    /// Running, but stopped on an approval card of its reply: no spinner.
    Waiting,
    Done,
    Failed,
    /// No result, and its turn is over (stopped or failed): it will never finish.
    Stopped,
}

impl ToolState {
    /// Not finished: it still runs or waits for the owner.
    pub fn busy(self) -> bool {
        matches!(self, ToolState::Running | ToolState::Waiting)
    }
}

/// One tool use.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolRow {
    /// Bright lead: "$", "Edit", "Read", "Search", or the tool's name.
    pub verb: String,
    /// Command, path or pattern.
    pub target: String,
    /// Lines changed by an edit: "+22 −4"; how a command ended: "exit 1", "12 passed ·".
    pub stat: Option<String>,
    /// How long it ran ("1.2s"): only for a tool this UI saw start and finish.
    pub time: Option<String>,
    pub state: ToolState,
    /// Position among its reply's tool uses (`NodeContent::tools`): which attachment it is.
    pub index: usize,
    /// A click opens its attachment window (an edit, a command, a read; live threads only), or the
    /// window of the agent it started.
    pub opens: bool,
    /// Another window of the project also edited this file (M55): a warning, never a block.
    pub also: Option<AlsoEdited>,
    /// The command, or the agent, was left running in the background: the line says how that stands,
    /// and a click opens its output, or its chat.
    pub background: Option<SideKind>,
}

impl ToolRow {
    /// The turn is done with it: it can be minimised. What runs in the background holds nothing up.
    pub fn over(&self) -> bool {
        self.background.is_some() || !self.state.busy()
    }

    /// What the line says at its end (UX page `.trow .tm`): a command how it ended and its time,
    /// anything else its time until it is through, then what came of it if there is that to say
    /// (an edit's counts).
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

/// The window that also edited a file, named on the edit row ("also edited in Per-tool timeouts").
#[derive(Debug, Clone, PartialEq)]
pub struct AlsoEdited {
    pub win: WinId,
    pub name: String,
}

/// "Read 3 files · 1 search": a run of reads and searches. While one of them runs the line
/// names it instead ("Reading store.rs").
#[derive(Debug, Clone, PartialEq)]
pub struct ToolGroup {
    pub lead: String,
    pub rest: String,
    /// Lines changed by a group of edits: "+22 \u{2212}4".
    pub stat: Option<String>,
    pub state: ToolState,
    /// The uses themselves, shown under the line when it is opened.
    pub rows: Vec<ToolRow>,
    /// Its rows show under the line: while the group still runs. A finished group opens a panel.
    pub open: bool,
    /// What the amber mark on an edit group's line says: a file in it was also edited elsewhere.
    pub warn: Option<String>,
}

pub use crate::markdown::Block;
/// A styled run of text (code, bold, italic, strike, link): what excerpts and board cards hold.
pub use crate::markdown::Inline as Span;

/// Small margin icon beside a message.
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub kind: WinKind,
    /// Window it opens as, if open.
    pub opens: Option<WinId>,
    /// Marked as the open one.
    pub active: bool,
}

/// The card that asks about what a folder brings along for a CLI: all that holds, then the question.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderCard {
    /// Claude or Antigravity: each has its own answers.
    pub driver: clerse_protocol::Driver,
    pub parts: Vec<FolderPart>,
    /// "Use them? 2 hooks, 1 MCP server. …"
    pub question: gpui::SharedString,
    /// What was read of the folder ([`clerse_protocol::FolderSettings::seen`]): the answer is about that.
    pub seen: gpui::SharedString,
}

/// What they hold of one kind: what and where it is, and each text, whole.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderPart {
    pub label: gpui::SharedString,
    pub texts: Vec<gpui::SharedString>,
}

/// The "Allow Claude to run this command?" card.
#[derive(Debug, Clone, PartialEq)]
pub struct PermissionCard {
    /// Which request a click on it answers.
    pub request_id: String,
    /// Which of its questions it shows.
    pub question: usize,
    pub title: String,
    pub command: String,
    /// The keys answer this one ([`crate::state::Model::front`]); the others wait for a click.
    pub active: bool,
    /// `command` is shown on rows of its own. Claude's stands beside the title, and under it once it
    /// is too long for that.
    pub whole: bool,
    /// Until its deadline; `None`: it waits for the user.
    pub seconds_left: Option<u32>,
    pub options: Vec<PermOption>,
    /// The files an edit would change, every one with all of its change; empty for other tools.
    pub files: std::sync::Arc<[AskFile]>,
    /// All rows of `files` show, not only the first few.
    pub open: bool,
    /// What else an allow covers, one line each.
    pub details: Vec<String>,
}

/// One file an edit request would change. (`Eq`, so the same `Arc` of them is equal at once.)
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
    /// Claude asks a question (its answers are keyed 1, 2, ...), not for a tool's permission.
    pub fn is_question(&self) -> bool {
        self.options.first().is_some_and(|o| o.key == "1")
    }

    /// It takes several answers.
    pub fn takes_several(&self) -> bool {
        self.options.iter().any(|o| o.picked.is_some())
    }
}

/// One choice on a permission card.
#[derive(Debug, Clone, PartialEq)]
pub struct PermOption {
    pub key: String,
    pub label: String,
    /// Stands for `label` on a card too narrow for it, whose tooltip then has the whole.
    pub short: Option<String>,
    /// What the button's tooltip says, on a card of any width; it begins with `label`.
    pub tip: Option<String>,
    /// The highlighted default.
    pub primary: bool,
    /// Whether it is ticked, where several can be.
    pub picked: Option<bool>,
}

/// Reply box.
#[derive(Debug, Clone, PartialEq)]
pub enum Composer {
    /// Selected window: mode tag, context meter, model.
    Full {
        branch: String,
        placeholder: gpui::SharedString,
        mode: &'static str,
        context_tokens: String,
        /// 0.0..=1.0
        context_fill: f32,
        /// A branch: the share of it that was there before its first message, where that is known.
        context_base: Option<f32>,
        /// The context panel's numbers: the total, the bar and a row per category (biggest first);
        /// totals only when the daemon has no breakdown.
        context: std::sync::Arc<clerse_theme::components::ContextData>,
        model: String,
        /// The effort level that goes with it, as the box names it. Empty: nobody picked one.
        effort: String,
        /// Agents that a Stop in this window ends, beside the turn if one runs.
        agents: usize,
    },
    /// Every other window: just a reply box.
    Compact { placeholder: String },
    /// No box at all: a background shell.
    Absent,
}

/// Line type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A message produced a window, which is not linked: no line is drawn.
    Attachment,
    /// Thin orange: a thread split off a message.
    Branch,
    /// A View linked to a chat or branch: solid; its tabs go with the next message there.
    ViewLinked,
}

/// A connection line from a message to a window.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub kind: LinkKind,
    pub from_win: WinId,
    /// Index into the source thread's items.
    pub from_item: usize,
    /// Index into that item's attachments (attachment links).
    pub from_attachment: Option<usize>,
    pub to_win: WinId,
}

impl Scene {
    /// Check ids are unique and every reference points at something that exists.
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

    /// Page `setLoose`: a View pulled out of its section has no line until it is linked.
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

    /// Owner 2026-12-20 (5.png): the page has no "Add a description" line and no note; the row
    /// is the description alone, whoever wrote it and whether Claude is rewriting it.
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
