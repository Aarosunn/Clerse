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

mod ui;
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

// ---- derived data ---------------------------------------------------------------------------

struct Th<'a> {
    head: NodeId,
    nodes: Vec<&'a Node>,
    title: String,
    /// The chat's own flags (its root node's content); a branch has none.
    starred: bool,
    state: ItemState,
    /// Closed on the canvas (`chat.canvas`): still listed, tagged "closed".
    off_canvas: bool,
    last: i64,
    dot: Dot,
    /// The thread's request with the nearest deadline.
    request: Option<&'a PermissionRequest>,
}

impl Th<'_> {
    fn failed(&self) -> bool {
        self.nodes
            .last()
            .is_some_and(|n| n.status == NodeStatus::Error)
    }

    fn leaf(&self) -> NodeId {
        self.nodes.last().map_or(self.head, |n| n.id)
    }

    /// A chat is a thread that starts at a root; a branch (starts at a fork) is not one.
    fn is_chat(&self) -> bool {
        self.nodes.first().is_some_and(|n| n.parent_id.is_none())
    }

    /// How long the running reply has been going ("12s", "1m 5s"): the daemon creates the reply
    /// node when the turn starts, so its age is the turn's. `None` when nothing streams.
    fn running_for(&self, now: i64) -> Option<String> {
        self.nodes
            .iter()
            .find(|n| n.status == NodeStatus::Streaming)
            .map(|n| format_duration(now - n.created_at))
    }

    /// "waiting", the running time ("12s"), "failed", or "4 min".
    fn right(&self, now: i64) -> String {
        if self.request.is_some() {
            "waiting".into()
        } else if let Some(t) = self.running_for(now) {
            t
        } else if self.state != ItemState::Active {
            match self.state {
                ItemState::Trashed => "trashed".into(),
                _ => "archived".into(),
            }
        } else if self.failed() {
            "failed".into()
        } else {
            short(self.last, now)
        }
    }

    fn reply(&self) -> Option<&str> {
        self.nodes
            .iter()
            .rev()
            .find(|n| n.role == Role::Assistant && !n.content.text.trim().is_empty())
            .map(|n| n.content.text.as_str())
    }

    fn tools(&self) -> impl Iterator<Item = (&Node, &ToolCall)> {
        self.nodes.iter().flat_map(|n| {
            n.content
                .tools
                .iter()
                .filter(|t| attach_kind(&t.name).is_some())
                .map(move |t| (*n, t))
        })
    }
}

struct Ws<'a> {
    p: &'a Project,
    threads: Vec<Th<'a>>,
    last: i64,
    dot: Dot,
}

impl Ws<'_> {
    /// Its chats (branches not counted): every "Chats" number in the Hub.
    fn chat_count(&self) -> usize {
        self.threads.iter().filter(|t| t.is_chat()).count()
    }
}

fn ws_of<'a>(live: &'a Live, p: &'a Project) -> Ws<'a> {
    let nodes = live.nodes.get(&p.id).map_or(&[][..], Vec::as_slice);
    let none = BTreeSet::new();
    let forks = live.fork_heads.get(&p.id).unwrap_or(&none);
    let mut out: Vec<Th> = vec![];
    for t in threads(nodes, forks) {
        let chain: Vec<&Node> = t.nodes.iter().map(|&i| &nodes[i]).collect();
        let ids: BTreeSet<NodeId> = chain.iter().map(|n| n.id).collect();
        let request = live
            .pending
            .iter()
            .filter(|r| r.project_id == p.id && ids.contains(&r.node_id))
            .min_by_key(|r| r.deadline_ms);
        let streaming = chain.iter().any(|n| n.status == NodeStatus::Streaming);
        // A chat's stored title (on its root node) beats the first message.
        let root = chain.first().copied().filter(|n| n.parent_id.is_none());
        let title = root
            .and_then(|n| n.content.title.clone())
            .or_else(|| {
                chain
                    .iter()
                    .find(|n| n.role == Role::User && !n.content.text.trim().is_empty())
                    .map(|n| title_of(&n.content.text))
            })
            .unwrap_or_else(|| "New chat".into());
        let (starred, state, off_canvas) = root.map_or((false, ItemState::Active, false), |n| {
            (n.content.starred, n.content.state, n.content.off_canvas)
        });
        out.push(Th {
            head: t.head,
            title,
            starred,
            state,
            off_canvas,
            last: chain
                .iter()
                .map(|n| n.created_at)
                .max()
                .unwrap_or(p.created_at),
            dot: if request.is_some() {
                Dot::Waiting
            } else if streaming {
                Dot::Running
            } else {
                Dot::Idle
            },
            request,
            nodes: chain,
        });
    }
    let dot = if live.pending.iter().any(|r| r.project_id == p.id) {
        Dot::Waiting
    } else if nodes.iter().any(|n| n.status == NodeStatus::Streaming) {
        Dot::Running
    } else {
        Dot::Idle
    };
    Ws {
        p,
        last: out.iter().map(|t| t.last).max().unwrap_or(p.created_at),
        threads: out,
        dot,
    }
}

/// Every workspace, most recently active first.
fn workspaces(live: &Live) -> Vec<Ws<'_>> {
    let mut v: Vec<Ws> = live.projects.iter().map(|p| ws_of(live, p)).collect();
    v.sort_by(|a, b| b.last.cmp(&a.last).then(a.p.id.cmp(&b.p.id)));
    v
}

/// The list `/` filters on the current screen.
#[derive(PartialEq)]
enum Target {
    Ws,
    Pending,
}

fn target_of(s: &MenuState) -> Target {
    match s.screen {
        MenuScreen::Home => Target::Ws,
        MenuScreen::Inbox => Target::Pending,
    }
}

fn hit(label: &str, filter: &str) -> bool {
    filter.is_empty() || label.to_lowercase().contains(&filter.to_lowercase())
}

/// The derived view of `Live` under a `MenuState`: filtered lists and resolved cursors.
struct Ctx<'a> {
    live: &'a Live,
    s: &'a MenuState,
    /// All workspaces (for the sidebar and counts).
    all: Vec<Ws<'a>>,
    /// Indices into `all` that the table / column shows.
    shown: Vec<usize>,
    /// Cursor workspace, an index into `all`.
    sel: Option<usize>,
}

impl<'a> Ctx<'a> {
    fn new(live: &'a Live, s: &'a MenuState) -> Self {
        let all = workspaces(live);
        let ws_filter = if target_of(s) == Target::Ws {
            s.filter.as_str()
        } else {
            ""
        };
        let on_home = s.screen == MenuScreen::Home;
        // A workspace matches by its name or by one of its chats (the same text the Suggested
        // cards match on), so a card the search shows always has its row, and the count agrees.
        let mut shown: Vec<usize> = (0..all.len())
            .filter(|&i| {
                let w = &all[i];
                hit(&w.p.name, ws_filter)
                    || w.threads
                        .iter()
                        .any(|t| hit(&format!("{} {}", w.p.name, t.title), ws_filter))
            })
            .filter(|&i| s.home_view.passes(all[i].p))
            .filter(|&i| !on_home || s.ui.passes(all[i].dot))
            .collect();
        sort_shown(&all, &mut shown, s.ui.sort);
        let sel = shown
            .iter()
            .copied()
            .find(|&i| Some(all[i].p.id) == s.ws)
            .or_else(|| {
                shown
                    .iter()
                    .copied()
                    .find(|&i| Some(all[i].p.id) == s.ws_next)
            })
            .or_else(|| shown.first().copied())
            // A filter that hides the workspace on another screen still keeps it selected.
            .or_else(|| (0..all.len()).find(|&i| Some(all[i].p.id) == s.ws));
        Ctx {
            live,
            s,
            all,
            shown,
            sel,
        }
    }

    fn ws(&self) -> Option<&Ws<'a>> {
        self.sel.map(|i| &self.all[i])
    }

    /// The cursor workspace's chats (threads that start at a root), most recent first: the
    /// details card's chat list. Branches are not listed (V010-SPEC 9: "Chats on this canvas").
    fn chats(&self) -> Vec<usize> {
        self.ws().map_or(vec![], |w| {
            let mut v: Vec<usize> = (0..w.threads.len())
                .filter(|&i| w.threads[i].is_chat())
                .collect();
            v.sort_by_key(|&i| (-w.threads[i].last, w.threads[i].head));
            v
        })
    }

    /// The chat under the chat-list cursor (an index into the workspace's threads).
    fn chat(&self) -> Option<usize> {
        let w = self.ws()?;
        let shown = self.chats();
        shown
            .iter()
            .copied()
            .find(|&i| Some(w.threads[i].head) == self.s.thread)
            .or_else(|| shown.first().copied())
    }

    /// Pending requests, nearest deadline first.
    fn pending(&self) -> Vec<&'a PermissionRequest> {
        let f = if target_of(self.s) == Target::Pending {
            self.s.filter.as_str()
        } else {
            ""
        };
        let mut v: Vec<&PermissionRequest> = waiting(self.live, self.s)
            .filter(|r| hit(&ask(r).row, f))
            .filter(|r| self.s.ikind.is_none_or(|k| ask(r).kind == k))
            .collect();
        v.sort_by(|a, b| {
            a.deadline_ms
                .cmp(&b.deadline_ms)
                .then(a.request_id.cmp(&b.request_id))
        });
        v
    }

    /// The pinned request, only if it is still pending. Decisions act on this, never on the
    /// display fallback of [`Ctx::request`].
    fn exact(&self) -> Option<&'a PermissionRequest> {
        let id = self.s.request.as_ref()?;
        waiting(self.live, self.s).find(|r| &r.request_id == id)
    }

    fn request(&self) -> Option<&'a PermissionRequest> {
        let p = self.pending();
        p.iter()
            .copied()
            .find(|r| Some(&r.request_id) == self.s.request.as_ref())
            .or_else(|| p.first().copied())
    }

    /// The workspace and thread a request belongs to (either may be unknown: a project not in
    /// `project.list` yet, or its nodes not loaded).
    fn owner(&self, r: &PermissionRequest) -> (Option<&Ws<'a>>, Option<&Th<'a>>) {
        let w = self.all.iter().find(|w| w.p.id == r.project_id);
        let t = w.and_then(|w| {
            w.threads
                .iter()
                .find(|t| t.nodes.iter().any(|n| n.id == r.node_id))
        });
        (w, t)
    }
}

// ---- small helpers --------------------------------------------------------------------------

fn s(x: &str) -> String {
    x.to_string()
}

fn t(x: &str) -> Span {
    Span::plain(x)
}

fn c(x: &str) -> Span {
    Span::plain(x).code()
}

fn btn(key: &str, label: &str, style: BtnStyle) -> Btn {
    Btn {
        key: s(key),
        label: s(label),
        style,
    }
}

fn hint(keys: &str, label: &str) -> Hint {
    Hint {
        keys: s(keys),
        label: s(label),
    }
}

fn head(label: &str, count: usize) -> Head {
    Head {
        label: s(label),
        count: Some(count as u32),
        unit: None,
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// "4 min", "1 h", "now", "Nov 25": `relative_time` without "ago".
fn short(at: i64, now: i64) -> String {
    match relative_time(at, now).as_str() {
        "just now" => "now".into(),
        r => r.strip_suffix(" ago").unwrap_or(r).to_string(),
    }
}

fn secs_left(r: &PermissionRequest, now: i64) -> u64 {
    ((r.deadline_ms - now).max(0) as u64).div_ceil(1000)
}

/// How a request reads: card title, command, inbox row text, kind word and glyph.
struct Ask {
    title: String,
    command: String,
    row: String,
    kind: &'static str,
    glyph: Glyph,
}

fn ask(r: &PermissionRequest) -> Ask {
    let tool = r.tool_name.as_str();
    let tgt = target(&r.input);
    let (title, kind, glyph) = match tool {
        "Bash" => (
            "Allow Claude to run this command?".into(),
            "Command",
            Glyph::Terminal,
        ),
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => (
            "Allow Claude to edit this file?".into(),
            "Edit",
            Glyph::Diff,
        ),
        "WebFetch" | "WebSearch" => (
            format!("Allow Claude to use {tool}?"),
            "Network",
            Glyph::Search,
        ),
        _ if is_question(r) => (
            questions(r)
                .first()
                .map_or_else(|| "Claude has a question".into(), |q| q.question.clone()),
            "Question",
            Glyph::Message,
        ),
        _ => (format!("Allow Claude to use {tool}?"), "Other", Glyph::Info),
    };
    let command = if is_question(r) {
        questions(r)
            .first()
            .map(|q| q.header.clone())
            .unwrap_or_default()
    } else if tgt.is_empty() {
        serde_json::to_string(&r.input).unwrap_or_default()
    } else {
        tgt.clone()
    };
    let row = match tool {
        "Bash" => command.clone(),
        _ if is_question(r) => title.clone(),
        _ => format!("{tool} {tgt}").trim().to_string(),
    };
    Ask {
        title,
        command,
        row,
        kind,
        glyph,
    }
}

fn glyph_of(tool: &ToolCall) -> Glyph {
    match attach_kind(&tool.name) {
        Some(WinKind::Diff) => Glyph::Diff,
        Some(WinKind::Terminal) => Glyph::Terminal,
        _ => Glyph::FileText,
    }
}

/// Lines added and removed by an edit tool.
fn delta(tool: &ToolCall) -> (u32, u32) {
    let (old, new) = edit_strings(tool);
    (new.lines().count() as u32, old.lines().count() as u32)
}

/// "ok", "failed", "running", "+3 −1", "12 lines".
fn tool_meta(tool: &ToolCall) -> String {
    if tool.is_error {
        return "failed".into();
    }
    match (attach_kind(&tool.name), &tool.result) {
        (Some(WinKind::Diff), _) => {
            let (a, r) = delta(tool);
            if r == 0 {
                format!("+{a}")
            } else {
                format!("+{a} \u{2212}{r}")
            }
        }
        (_, None) => "running".into(),
        (Some(WinKind::Terminal), Some(_)) => "ok".into(),
        (_, Some(out)) => plural(out.lines().count(), "line"),
    }
}

fn file_row(tool: &ToolCall) -> FileRow {
    let kind = attach_kind(&tool.name);
    let path = str_of(&tool.input, "file_path");
    let (name, hint) = match kind {
        Some(WinKind::Terminal) => (str_of(&tool.input, "command"), None),
        _ => (
            file_name(&path),
            std::path::Path::new(&path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|p| !p.is_empty()),
        ),
    };
    let meta = match kind {
        Some(WinKind::Diff) if !tool.is_error => {
            let (a, r) = delta(tool);
            RowMeta::Delta(a, r)
        }
        _ => RowMeta::Text(tool_meta(tool)),
    };
    FileRow {
        glyph: glyph_of(tool),
        name,
        hint,
        meta,
    }
}

fn status_word(dot: Dot) -> &'static str {
    match dot {
        Dot::Waiting => "Waiting on you",
        Dot::Running => "Running",
        _ => "Idle",
    }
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

fn screen(cx: &Ctx, cur: bool) -> Screen {
    let n = |len: usize, i: Option<usize>| match i {
        Some(i) if len > 0 => format!("{} of {len}", i + 1),
        _ => plural(len, "item"),
    };
    let (main, side, current, status) = match cx.s.screen {
        MenuScreen::Home => {
            let pos = cx.sel.and_then(|i| cx.shown.iter().position(|&j| j == i));
            (
                Main::Home(home(cx, cur && !cx.s.chats)),
                cx.ws()
                    .map(|w| Side::Workspace(workspace_card(cx, w, cur && cx.s.chats))),
                Current::Home,
                StatusLine {
                    location: s(cx.s.home_view.label()),
                    position: n(cx.shown.len(), pos),
                    extra: cx.s.toast.clone().unwrap_or_else(|| cx.s.ui.sort_label()),
                    hints: home_hints(cx.s),
                },
            )
        }
        MenuScreen::Inbox => {
            let p = cx.pending();
            let r = cx.request();
            let pos = r.and_then(|r| p.iter().position(|x| x.request_id == r.request_id));
            (
                Main::Inbox(inbox(cx, &p, r, cur)),
                r.map(|r| Side::Request(request_pane(cx, r))),
                Current::Inbox,
                StatusLine {
                    location: s("Waiting on you"),
                    position: n(p.len(), pos),
                    extra: cx
                        .s
                        .toast
                        .clone()
                        .unwrap_or_else(|| s("Sorted by time left")),
                    // The mockup's three (misc-6): with more, the hints ran into "Sorted by time
                    // left" at 1600 px. `N` keeps its keycap on the request pane's button.
                    hints: vec![
                        hint("j k", "move"),
                        hint("y a n", "decide"),
                        hint("↵", "open"),
                    ],
                },
            )
        }
    };
    Screen {
        shell: shell(cx, current, status),
        main,
        side,
        side_open: !cx.s.details_collapsed,
    }
}

/// Home's footer keys: the chat list's own while it has the cursor.
fn home_hints(st: &MenuState) -> Vec<Hint> {
    if st.home_view == HomeView::Trash && !st.chats {
        return vec![
            hint("j k", "move"),
            hint("↵", "restore"),
            hint("u", "undo"),
            hint("/", "search"),
        ];
    }
    if st.chats {
        return vec![
            hint("j k", "move"),
            hint("↵", "open"),
            hint("* z", "star archive"),
            hint("d d", "trash"),
            hint("h", "back"),
        ];
    }
    vec![
        hint("j k", "move"),
        hint("↵", "open"),
        hint("l", "chats"),
        hint("* z m", "star archive collection"),
        hint("d d", "trash"),
        hint("u", "undo"),
        hint("/", "search"),
        hint("f", "filter"),
    ]
}

/// The sidebar row drawn as the grey pill.
#[derive(PartialEq)]
enum Current {
    Home,
    Inbox,
    Ws(ProjectId),
}

fn shell(cx: &Ctx, current: Current, status: StatusLine) -> Shell {
    let live = cx.live;
    let nav = |glyph, label: &str, count, alert, current| NavRow {
        glyph,
        label: s(label),
        count,
        alert,
        current,
    };
    let threads: usize = cx.all.iter().map(Ws::chat_count).sum();
    let filtering = cx.s.editing == Editing::Filter || !cx.s.filter.is_empty();
    Shell {
        top: TopBar {
            search_placeholder: if cx.s.editing == Editing::Collection {
                format!("collection: {}", cx.s.text)
            } else if filtering {
                format!("/{}", cx.s.filter)
            } else if cx.s.screen == MenuScreen::Inbox {
                s("Search requests")
            } else {
                format!("Search {}", cx.s.home_view.label())
            },
            search_key: s("/"),
            live: 0,
        },
        sidebar: Sidebar {
            new_label: s("New"),
            nav: {
                let view = cx.s.home_view;
                let count = |v: HomeView| {
                    let n = live.projects.iter().filter(|p| v.passes(p)).count() as u32;
                    (n > 0).then_some(n)
                };
                let here = |v: HomeView| current == Current::Home && view == v;
                vec![
                    nav(Glyph::Home, "Home", None, false, here(HomeView::All)),
                    nav(
                        Glyph::Star,
                        "Starred",
                        count(HomeView::Starred),
                        false,
                        here(HomeView::Starred),
                    ),
                    nav(
                        Glyph::Archive,
                        "Archive",
                        count(HomeView::Archive),
                        false,
                        here(HomeView::Archive),
                    ),
                    nav(
                        Glyph::Trash,
                        "Trash",
                        count(HomeView::Trash),
                        false,
                        here(HomeView::Trash),
                    ),
                ]
            },
            collections_header: s("Workspaces"),
            collections: cx
                .all
                .iter()
                .filter(|w| w.p.state == ItemState::Active)
                .map(|w| {
                    let on = current == Current::Ws(w.p.id);
                    nav(
                        if on { Glyph::FolderOpen } else { Glyph::Folder },
                        &w.p.name,
                        Some(w.chat_count() as u32),
                        false,
                        on,
                    )
                })
                .collect(),
            waiting: {
                let n = waiting(live, cx.s).count();
                nav(
                    Glyph::Alert,
                    "Waiting on you",
                    (n > 0).then_some(n as u32),
                    n > 0,
                    current == Current::Inbox,
                )
            },
            canvas_label: s("Canvas"),
            collapsed: cx.s.sidebar_collapsed,
            daemon: s(if live.connected {
                "Daemon running"
            } else {
                "Daemon not connected"
            }),
            daemon_detail: format!(
                "{}, {}",
                plural(cx.all.len(), "workspace"),
                plural(threads, "chat")
            ),
            note: String::new(),
        },
        status,
    }
}

fn ws_row(cx: &Ctx, w: &Ws, cursor: bool) -> WsRow {
    WsRow {
        name: if w.p.starred {
            format!("★ {}", w.p.name)
        } else {
            w.p.name.clone()
        },
        collection: w.p.collection.clone().unwrap_or_else(|| s("—")),
        threads: w.chat_count() as u32,
        agent: s(AGENT),
        last_active: relative_time(w.last, cx.live.now_ms),
        status: match w.dot {
            Dot::Waiting => Some((Dot::Waiting, s("waiting on you"))),
            Dot::Running => Some((Dot::Running, s("running"))),
            _ => None,
        },
        marked: false,
        cursor,
    }
}

fn home(cx: &Ctx, cur: bool) -> Home {
    let rows: Vec<WsRow> = cx
        .shown
        .iter()
        .map(|&i| ws_row(cx, &cx.all[i], cur && Some(i) == cx.sel))
        .collect();
    let ui = &cx.s.ui;
    let menu = match ui.open {
        Some((MenuKind::Filter(f), cursor)) => {
            Some((f, drop_menu(ui, MenuKind::Filter(f), cursor)))
        }
        _ => None,
    };
    Home {
        title: s(cx.s.home_view.label()),
        filters: (0..FILTERS.len())
            .map(|f| Chip {
                label: ui.chip_label(f),
                count: None,
                glyph: None,
                dropdown: true,
                selected: ui.filters[f] != 0,
            })
            .collect(),
        menu,
        pickup_label: s("Suggested"),
        pickups: pickups(cx),
        pickups_open: !cx.s.suggested_collapsed,
        table_head: head("All workspaces", rows.len()),
        table: WsTable {
            columns: ["Name", "Collection", "Chats", "Last active", "Status"]
                .iter()
                .map(|n| Column { name: s(n) })
                .collect(),
            sorted: ui.sort.0,
            asc: ui.sort.1,
            checkbox: false,
            groups: vec![WsGroup { header: None, rows }],
        },
    }
}

/// The rows of the open dropdown `kind`.
fn drop_menu(ui: &MenuUi, kind: MenuKind, cursor: usize) -> DropMenu {
    DropMenu {
        rows: options(kind)
            .iter()
            .enumerate()
            .map(|(i, o)| (s(o), ui.chosen(kind) == Some(i)))
            .collect(),
        cursor,
    }
}

/// The three most recent threads, those waiting on you or running first. Home's search
/// filters them too (workspace or chat name), like the table (V010-SPEC 9).
fn pickup_picks<'a>(cx: &'a Ctx) -> Vec<(&'a Ws<'a>, &'a Th<'a>)> {
    let f = if target_of(cx.s) == Target::Ws {
        cx.s.filter.as_str()
    } else {
        ""
    };
    let mut all: Vec<(&Ws, &Th)> = cx
        .all
        .iter()
        .flat_map(|w| w.threads.iter().map(move |t| (w, t)))
        .filter(|(w, t)| hit(&format!("{} {}", w.p.name, t.title), f))
        .collect();
    all.sort_by_key(|(w, t)| (t.dot == Dot::Idle, -t.last, w.p.id, t.head));
    all.truncate(3);
    all
}

fn pickups(cx: &Ctx) -> Vec<Pickup> {
    let now = cx.live.now_ms;
    pickup_picks(cx)
        .into_iter()
        .map(|(w, th)| {
            let body = match th.request {
                Some(r) => vec![t("Waiting for approval: "), c(&ask(r).command)],
                None => th
                    .reply()
                    .map(|r| markdown::excerpt(r, EXCERPT))
                    .unwrap_or_default(),
            };
            Pickup {
                workspace: w.p.name.clone(),
                collection: String::new(),
                dot: th.dot,
                title: th.title.clone(),
                body,
                status: s(status_word(th.dot)),
                time: match th.request {
                    Some(r) => format!("{} s left", secs_left(r, now)),
                    None => th.running_for(now).unwrap_or_else(|| short(th.last, now)),
                },
            }
        })
        .collect()
}

fn workspace_card(cx: &Ctx, w: &Ws, cur: bool) -> WorkspaceCard {
    let now = cx.live.now_ms;
    let chats = cx.chats();
    let at = cx.chat();
    let here = cx.live.current == Some(w.p.id);
    let closed = chats.iter().filter(|&&i| w.threads[i].off_canvas).count();
    let mut files: Vec<(&Node, &ToolCall)> = w.threads.iter().flat_map(|t| t.tools()).collect();
    files.sort_by_key(|(n, _)| -n.created_at);
    let agent = match cx.live.model.as_deref().filter(|m| !m.is_empty()) {
        Some(m) => format!("{AGENT}, {m}"),
        None => s(AGENT),
    };
    let kv = |k: &str, v: String, mono| Kv {
        key: s(k),
        value: v,
        mono,
    };
    WorkspaceCard {
        title: w.p.name.clone(),
        path: w.p.path.clone(),
        tabs: Tabs {
            items: vec![s("Details"), s("Activity")],
            selected: cx.s.ui.tab,
        },
        recent_head: head(
            if here {
                "Chats on this canvas"
            } else {
                "Chats"
            },
            chats.len(),
        ),
        recent: chats
            .iter()
            .map(|&i| {
                let th = &w.threads[i];
                ThreadRow {
                    dot: th.dot,
                    agent: s(AGENT),
                    name: if th.starred {
                        format!("★ {}", th.title)
                    } else {
                        th.title.clone()
                    },
                    note: th.off_canvas.then(|| s("closed")),
                    right: th.right(now),
                    cursor: cur && Some(i) == at,
                }
            })
            .collect(),
        details: vec![
            kv(
                "Collection",
                w.p.collection.clone().unwrap_or_else(|| s("—")),
                false,
            ),
            kv("Agent", agent, false),
            kv(
                "Chats",
                if here {
                    format!("{}, {closed} closed", chats.len())
                } else {
                    chats.len().to_string()
                },
                false,
            ),
            kv("Files", format!("{} attached", files.len()), false),
            kv("Last active", relative_time(w.last, now), false),
            kv("Created", relative_time(w.p.created_at, now), false),
        ],
        latest_head: head("Latest files", files.len()),
        latest: files.iter().take(4).map(|(_, t)| file_row(t)).collect(),
        footer: vec![
            btn("↵", "Open", BtnStyle::Raised),
            btn("c", "Canvas", BtnStyle::Ghost),
            btn("r", "Reader", BtnStyle::Ghost),
        ],
    }
}

/// The inbox chips after All: label, kind word, glyph. Only kinds with a waiting request show.
const KINDS: [(&str, &str, Glyph); 5] = [
    ("Commands", "Command", Glyph::Terminal),
    ("Edits", "Edit", Glyph::Diff),
    ("Network", "Network", Glyph::Search),
    ("Questions", "Question", Glyph::Message),
    ("Other", "Other", Glyph::Info),
];

/// The chips the inbox draws: All, then the kinds that have a waiting request (their kind
/// word, None for All), in [`KINDS`] order. A chosen kind stays while nothing of it waits, so
/// its empty text can say so.
fn chips(live: &Live, st: &MenuState) -> Vec<(&'static str, Option<&'static str>, Option<Glyph>)> {
    let mut v = vec![("All", None, None)];
    for (label, kind, g) in KINDS {
        let n = waiting(live, st).filter(|r| ask(r).kind == kind).count();
        if n > 0 || st.ikind == Some(kind) {
            v.push((label, Some(kind), Some(g)));
        }
    }
    v
}

/// Decided requests of the last day: the inbox's "Decided today".
// ponytail: a rolling 24 h, not the local calendar day (no time-zone data in the UI); the
// daemon's `since` is 0 and the list is cut here. Upgrade: local midnight from the OS offset.
fn decided_today(live: &Live) -> impl Iterator<Item = &DecidedPermission> {
    let since = live.now_ms - 86_400_000;
    live.decided.iter().filter(move |d| d.resolved_at >= since)
}

/// A decided request as a row: verdict, word, command; `workspace` for the inbox list.
fn decided_row(cx: &Ctx, d: &DecidedPermission, workspace: bool) -> Decided {
    let (verdict, word) = match d.outcome {
        PermissionOutcome::Allowed if d.reason.contains("always") => {
            (Verdict::Rule, "Allowed always")
        }
        PermissionOutcome::Allowed => (Verdict::Allowed, "Allowed once"),
        PermissionOutcome::TimedOut => (Verdict::Denied, "Timed out, denied"),
        _ => (Verdict::Denied, "Denied"),
    };
    Decided {
        verdict,
        word: s(word),
        command: ask(&d.request).row,
        workspace: workspace.then(|| {
            cx.all
                .iter()
                .find(|w| w.p.id == d.request.project_id)
                .map_or_else(
                    || format!("workspace {}", d.request.project_id),
                    |w| w.p.name.clone(),
                )
        }),
        time: short(d.resolved_at, cx.live.now_ms),
    }
}

fn inbox(
    cx: &Ctx,
    pending: &[&PermissionRequest],
    sel: Option<&PermissionRequest>,
    cur: bool,
) -> Inbox {
    let now = cx.live.now_ms;
    let count = |kind: Option<&str>| {
        waiting(cx.live, cx.s)
            .filter(|r| kind.is_none_or(|k| ask(r).kind == k))
            .count()
    };
    let filters = chips(cx.live, cx.s)
        .into_iter()
        .map(|(label, kind, glyph)| Chip {
            label: s(label),
            count: Some(count(kind) as u32),
            glyph,
            dropdown: false,
            selected: cx.s.ikind == kind,
        })
        .collect();
    let rows = pending
        .iter()
        .map(|r| {
            let a = ask(r);
            let (w, th) = cx.owner(r);
            let mut sub = w.map_or_else(
                || format!("workspace {}", r.project_id),
                |w| w.p.name.clone(),
            );
            if let Some(th) = th {
                sub = format!("{sub} / {}", th.title);
            }
            let left = secs_left(r, now);
            PendingRow {
                glyph: a.glyph,
                command: a.row,
                sub: format!("{sub}, {AGENT}"),
                left: format!("{}:{:02}", left / 60, left % 60),
                cursor: cur && sel.is_some_and(|x| x.request_id == r.request_id),
            }
        })
        .collect();
    // Held answers first: decided here, sent when their undo window ends.
    let decided: Vec<Decided> =
        cx.s.held
            .iter()
            .rev()
            .map(|h| Decided {
                verdict: match h.word {
                    "Allowed once" => Verdict::Allowed,
                    "Allowed always" => Verdict::Rule,
                    _ => Verdict::Denied,
                },
                word: s(h.word),
                command: ask(&h.request).row,
                workspace: Some(
                    cx.all
                        .iter()
                        .find(|w| w.p.id == h.request.project_id)
                        .map_or_else(|| s("—"), |w| w.p.name.clone()),
                ),
                time: s("u undo"),
            })
            .chain(decided_today(cx.live).map(|d| decided_row(cx, d, true)))
            .collect();
    let all = count(None);
    let empty = pending.is_empty().then(|| match cx.s.ikind {
        Some(k) if all > 0 => {
            let label = KINDS.iter().find(|x| x.1 == k).map_or(k, |x| x.0);
            let n = all;
            (
                format!("No {} waiting", label.to_lowercase()),
                format!(
                    "{} waiting under All.",
                    if n == 1 {
                        s("1 other request is")
                    } else {
                        format!("{n} other requests are")
                    }
                ),
            )
        }
        _ => (
            s("Nothing is waiting on you"),
            s("Permission requests from running chats appear here."),
        ),
    });
    Inbox {
        head: head("Waiting on you", pending.len()),
        filters,
        pending_label: s("Pending"),
        pending: rows,
        decided_head: head("Decided today", decided.len()),
        decided,
        decided_open: cx.s.decided_open,
        empty,
    }
}

fn request_pane(cx: &Ctx, r: &PermissionRequest) -> RequestPane {
    let now = cx.live.now_ms;
    let a = ask(r);
    let (w, th) = cx.owner(r);
    let timeout = cx.live.timeout_secs.unwrap_or(TIMEOUT_DEFAULT).max(1);
    let left = secs_left(r, now);
    let said = th
        .and_then(|th| th.nodes.iter().find(|n| n.id == r.node_id))
        .map(|n| markdown::excerpt(&n.content.text, EXCERPT))
        .unwrap_or_default();
    let changes: Vec<FileRow> = th.map_or(vec![], |th| {
        th.tools()
            // Finished edits only: the one awaiting this approval has not changed anything.
            .filter(|(_, t)| attach_kind(&t.name) == Some(WinKind::Diff) && t.result.is_some())
            .map(|(_, t)| FileRow {
                name: str_of(&t.input, "file_path"),
                hint: None,
                ..file_row(t)
            })
            .collect()
    });
    let earlier: Vec<Decided> = th.map_or(vec![], |th| {
        cx.live
            .decided
            .iter()
            .filter(|d| th.nodes.iter().any(|n| n.id == d.request.node_id))
            .take(5)
            .map(|d| decided_row(cx, d, false))
            .collect()
    });
    let question = is_question(r);
    let first = if question {
        vec![btn("n", "Decline", BtnStyle::Ghost)]
    } else {
        vec![
            btn("y", "Allow once", BtnStyle::Raised),
            btn(
                "a",
                &format!("Always allow {}", r.tool_name),
                BtnStyle::Raised,
            ),
            btn("n", "Deny", BtnStyle::Ghost),
        ]
    };
    let mut rules = vec![RuleRow {
        glyph: Glyph::Clock,
        spans: vec![t(&format!(
            "Denied automatically when the time runs out ({timeout} s timeout)"
        ))],
    }];
    if question {
        rules.push(RuleRow {
            glyph: Glyph::Info,
            spans: vec![t("Pick an answer on the canvas: ↵ opens the chat")],
        });
    }
    RequestPane {
        path: vec![
            w.map_or_else(
                || format!("workspace {}", r.project_id),
                |w| w.p.name.clone(),
            ),
            th.map_or_else(|| s("chat"), |t| t.title.clone()),
        ],
        left: format!("{left} s left"),
        title: a.title,
        fraction: (left as f32 / timeout as f32).clamp(0.0, 1.0),
        command: a.command,
        said_label: s("Claude said"),
        said,
        changes_head: Head {
            label: s("Changes in this chat"),
            count: Some(changes.len() as u32),
            unit: Some(s(if changes.len() == 1 { "file" } else { "files" })),
        },
        changes,
        rules_label: s("Rules"),
        rules,
        buttons: vec![
            first,
            vec![
                btn("N", "Deny and tell Claude why", BtnStyle::Ghost),
                btn("↵", "Open chat", BtnStyle::Ghost),
            ],
        ],
        earlier_head: head("Earlier in this chat", earlier.len()),
        earlier,
        why: (cx.s.editing == Editing::Why).then(|| cx.s.text.clone()),
    }
}

// ---- overlays -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Cmd {
    /// A canvas key (SPEC §7.3): leave the menu and replay it.
    Canvas(&'static [&'static str]),
    /// A menu key: handled here, or replayed on the canvas when the palette is over it.
    Key(&'static [&'static str]),
    Screen(MenuScreen),
    Settings,
    Model,
    /// Settings with the model dropdown open (UI-only, see `ui`).
    ModelList,
    /// A key of Home's list (f, s, S), from any screen: go Home, then press it.
    List(&'static str),
}

struct Command {
    group: &'static str,
    glyph: Glyph,
    label: &'static str,
    /// Keycaps shown at the right.
    caps: &'static [&'static str],
    cmd: Cmd,
}

const fn cmd(
    group: &'static str,
    glyph: Glyph,
    label: &'static str,
    caps: &'static [&'static str],
    cmd: Cmd,
) -> Command {
    Command {
        group,
        glyph,
        label,
        caps,
        cmd,
    }
}

/// Every palette command: the SPEC §7.3 keys that have an action, plus the menu screens and the
/// settings sheet. Nothing here lacks a handler.
const COMMANDS: &[Command] = &[
    cmd(
        "Chat",
        Glyph::Branch,
        "Branch from the selected message",
        &["b"],
        Cmd::Canvas(&["b"]),
    ),
    cmd(
        "Chat",
        Glyph::ChevronDown,
        "Park or unpark the selected window",
        &["p"],
        Cmd::Canvas(&["p"]),
    ),
    cmd(
        "Chat",
        Glyph::Diff,
        "Open or close the attachment",
        &["o"],
        Cmd::Canvas(&["o"]),
    ),
    cmd(
        "Chat",
        Glyph::Refresh,
        "Undo on the canvas",
        &["u"],
        Cmd::Canvas(&["u"]),
    ),
    cmd(
        "Chat",
        Glyph::Refresh,
        "Redo on the canvas",
        &["ctrl", "r"],
        Cmd::Canvas(&["ctrl-r"]),
    ),
    cmd(
        "Chat",
        Glyph::X,
        "Cancel the running turn",
        &["ctrl", "c"],
        Cmd::Canvas(&["ctrl-c"]),
    ),
    cmd(
        "Chat",
        Glyph::List,
        "First message",
        &["g", "g"],
        Cmd::Canvas(&["g", "g"]),
    ),
    cmd(
        "Chat",
        Glyph::List,
        "Last message",
        &["G"],
        Cmd::Canvas(&["G"]),
    ),
    cmd(
        "Canvas",
        Glyph::Workflow,
        "Show or hide the minimap",
        &["m"],
        Cmd::Canvas(&["m"]),
    ),
    cmd(
        "Canvas",
        Glyph::PanelTop,
        "Focus stage on or off",
        &["z"],
        Cmd::Canvas(&["z"]),
    ),
    cmd(
        "Canvas",
        Glyph::Plus,
        "Zoom in",
        &["+"],
        Cmd::Canvas(&["+"]),
    ),
    cmd(
        "Canvas",
        Glyph::Search,
        "Zoom out",
        &["-"],
        Cmd::Canvas(&["-"]),
    ),
    cmd(
        "Canvas",
        Glyph::Refresh,
        "Reset zoom",
        &["0"],
        Cmd::Canvas(&["0"]),
    ),
    cmd(
        "Canvas",
        Glyph::Info,
        "Key help",
        &["?"],
        Cmd::Canvas(&["?"]),
    ),
    cmd("Go to", Glyph::Workflow, "Canvas", &["c"], Cmd::Key(&["c"])),
    cmd("Go to", Glyph::List, "Reader", &["r"], Cmd::Key(&["r"])),
    cmd(
        "Go to",
        Glyph::Home,
        "Home",
        &[],
        Cmd::Screen(MenuScreen::Home),
    ),
    cmd(
        "Go to",
        Glyph::Alert,
        "Waiting on you",
        &[],
        Cmd::Screen(MenuScreen::Inbox),
    ),
    cmd(
        "Workspace",
        Glyph::Plus,
        "New workspace (pick a folder)",
        &["ctrl", "o"],
        Cmd::Canvas(&["ctrl-o"]),
    ),
    cmd(
        "Workspace",
        Glyph::Plus,
        "Add a project by path",
        &["ctrl", "n"],
        Cmd::Canvas(&["ctrl-n"]),
    ),
    cmd(
        "List",
        Glyph::Filter,
        "Filter by status",
        &["f"],
        Cmd::List("f"),
    ),
    cmd(
        "List",
        Glyph::List,
        "Sort by the next column",
        &["s"],
        Cmd::List("s"),
    ),
    cmd(
        "List",
        Glyph::List,
        "Reverse the sort",
        &["S"],
        Cmd::List("S"),
    ),
    cmd(
        "Settings",
        Glyph::Clock,
        "Approval timeout",
        &[],
        Cmd::Settings,
    ),
    cmd(
        "Settings",
        Glyph::Gear,
        "Switch model (global)",
        &["ctrl", "m"],
        Cmd::Model,
    ),
    cmd(
        "Settings",
        Glyph::List,
        "Model list (not saved)",
        &["m"],
        Cmd::ModelList,
    ),
];

/// Commands matching the typed text, in table order, with the match's byte range.
fn matching(typed: &str) -> Vec<(&'static Command, Option<(usize, usize)>)> {
    let q = typed.to_ascii_lowercase();
    COMMANDS
        .iter()
        .filter_map(|c| {
            if q.is_empty() {
                return Some((c, None));
            }
            c.label
                .to_ascii_lowercase()
                .find(&q)
                .map(|at| (c, Some((at, at + q.len()))))
        })
        .collect()
}

fn palette(cx: &Ctx) -> Palette {
    let st = cx.s;
    let found = matching(&st.text);
    let sel = st.row.min(found.len().saturating_sub(1));
    let mut groups: Vec<PaletteGroup> = vec![];
    for (i, (c, matched)) in found.iter().enumerate() {
        let hint = match c.cmd {
            Cmd::Model => Some(
                cx.live
                    .model
                    .clone()
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| s("claude's default")),
            ),
            Cmd::Settings => Some(format!(
                "{} s",
                cx.live.timeout_secs.unwrap_or(TIMEOUT_DEFAULT)
            )),
            Cmd::Screen(MenuScreen::Inbox) => {
                Some(plural(waiting(cx.live, cx.s).count(), "request"))
            }
            _ => None,
        };
        let row = PaletteRow {
            glyph: c.glyph,
            label: s(c.label),
            matched: *matched,
            hint,
            keys: c.caps.iter().map(|k| s(k)).collect(),
            cursor: i == sel,
        };
        match groups.last_mut() {
            Some(g) if g.label == c.group => g.rows.push(row),
            _ => groups.push(PaletteGroup {
                label: s(c.group),
                rows: vec![row],
            }),
        }
    }
    Palette {
        scope: cx.ws().map_or_else(|| s("Hub"), |w| w.p.name.clone()),
        typed: st.text.clone(),
        esc: s("esc"),
        matches: found.len() as u32,
        groups,
        hints: vec![hint("↵", "run"), hint("esc", "close")],
    }
}

fn timeout_of(live: &Live) -> u64 {
    live.timeout_secs
        .unwrap_or(TIMEOUT_DEFAULT)
        .clamp(1, TIMEOUT_MAX)
}

/// The settings sheet: the two live rows only. misc-7's other rows have no backend (SPEC §7.7:
/// never invented).
fn settings(live: &Live, st: &MenuState) -> Settings {
    live_sheet(bare_settings(), live, st)
}

/// `base` with the live timeout and model rows.
fn live_sheet(mut sheet: Settings, live: &Live, st: &MenuState) -> Settings {
    let value = timeout_of(live);
    sheet.subtitle = s("How long Claude waits for you, and which model it uses.");
    sheet.timeout = SliderSetting {
        label: s("Approval timeout"),
        description: s("A pending request is denied when time runs out. 1 s to 24 h."),
        min: 1,
        // The track shows the first 10 minutes, longer when the value is past them.
        max: value.max(600) as u32,
        value: value as u32,
        unit: s("s"),
        focused: st.row == 0,
    };
    let editing = st.editing == Editing::Model;
    sheet.model = Some(TextSetting {
        label: s("Model"),
        description: s("Passed to claude for every new turn. Global, not per branch."),
        value: if editing {
            st.text.clone()
        } else if let Some(i) = st.ui.model {
            // Picked in the dropdown: shown, not saved.
            s(MODELS[i])
        } else {
            live.model
                .clone()
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| s("claude's default"))
        },
        editing,
        focused: st.row == 1,
        menu: match st.ui.open {
            Some((MenuKind::Model, cursor)) => Some(drop_menu(&st.ui, MenuKind::Model, cursor)),
            _ => None,
        },
    });
    sheet.saved_to = s("the daemon, global scope");
    sheet.hints = vec![
        hint("j k", "move"),
        hint("h l", "change"),
        hint("↵", "edit model"),
        hint("m", "model list"),
        hint("esc", "close"),
    ];
    sheet
}

/// The sheet without misc-7's sample rows: a Permissions page the two live rows fill in
/// ([`live_sheet`]). The view skips the empty dropdown, lists and toggles.
fn bare_settings() -> Settings {
    let empty = |label: &str| PairList {
        label: String::new(),
        rows: vec![],
        add: s(label),
    };
    Settings {
        search_placeholder: s("Search settings"),
        nav: vec![NavRow {
            glyph: Glyph::Alert,
            label: s("Permissions"),
            count: None,
            alert: false,
            current: true,
        }],
        title: s("Permissions"),
        subtitle: String::new(),
        empty: false,
        timeout: SliderSetting {
            label: String::new(),
            description: String::new(),
            min: 1,
            max: 600,
            value: 60,
            unit: s("s"),
            focused: false,
        },
        when_passes: DropdownSetting {
            label: String::new(),
            description: String::new(),
            value: String::new(),
        },
        model: None,
        tool_timeouts: empty(""),
        always_allow: empty(""),
        toggles: vec![],
        saved_to: String::new(),
        hints: vec![],
    }
}

// ---- keys -----------------------------------------------------------------------------------

fn moved<T: PartialEq + Clone>(ids: &[T], cur: Option<&T>, d: isize) -> Option<T> {
    let last = ids.len().checked_sub(1)? as isize;
    let i = cur
        .and_then(|c| ids.iter().position(|x| x == c))
        .unwrap_or(0) as isize;
    Some(ids[(i + d).clamp(0, last) as usize].clone())
}

/// One key press. Typed text goes to the active field (`Editing`); the caller does the IO.
pub fn key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    // An open dropdown owns the keys.
    if st.ui.open.is_some() {
        menu_key(st, key);
        return None;
    }
    if st.editing != Editing::None {
        return edit_key(st, live, key);
    }
    if st.layer == Layer::Settings {
        return settings_key(st, live, key);
    }
    st.toast = None;
    let was_d = std::mem::take(&mut st.pending_d);
    let out = match key {
        // A held inbox answer is the newest Hub action: `u` takes it back before anything on
        // the Hub's stack, `ctrl-r` holds it again.
        "u" => match st.held.pop() {
            Some(h) => {
                st.toast = Some(format!(
                    "undid {}: {}",
                    h.word.to_lowercase(),
                    ask(&h.request).row
                ));
                st.request = Some(h.request.request_id.clone());
                st.unheld = Some(h);
                None
            }
            None => Some(Action::Undo),
        },
        "ctrl-r" => match st.unheld.take() {
            Some(mut h)
                if live
                    .pending
                    .iter()
                    .any(|r| r.request_id == h.request.request_id) =>
            {
                st.toast = Some(format!(
                    "redid {}: {}",
                    h.word.to_lowercase(),
                    ask(&h.request).row
                ));
                h.ticks = HOLD_TICKS;
                st.held.push(h);
                None
            }
            _ => Some(Action::Redo),
        },
        ":" | "ctrl-k" => {
            st.layer = Layer::Palette;
            st.palette_only = false;
            st.editing = Editing::Palette;
            st.text.clear();
            st.row = 0;
            None
        }
        "/" => {
            st.editing = Editing::Filter;
            st.filter.clear();
            None
        }
        "escape" if !st.filter.is_empty() => {
            st.filter.clear();
            None
        }
        "escape" if st.chats => {
            st.chats = false;
            None
        }
        "escape" if st.screen != MenuScreen::Home => {
            go(st, MenuScreen::Home);
            None
        }
        "escape" | "tab" => Some(Action::Close),
        "ctrl-n" => Some(Action::Run(&["ctrl-n"])),
        "b" => {
            st.sidebar_collapsed = !st.sidebar_collapsed;
            None
        }
        // Only the screens with a collapsible side card (not the inbox's request pane).
        "p" if st.screen == MenuScreen::Home => {
            st.suggested_collapsed = !st.suggested_collapsed;
            None
        }
        "i" if st.screen == MenuScreen::Home => {
            st.details_collapsed = !st.details_collapsed;
            None
        }
        // Star, archive, trash (soft), collection: the workspace under the cursor, or in the chats
        // column the chat under it. Pressing archive or trash again restores.
        "*" if flaggable(st) => flag(st, live, Flag::Star),
        "z" if flaggable(st) => {
            remember_next(st, live);
            flag(st, live, Flag::Archive)
        }
        // `dd`: trash (soft; Trash empties later). In the Trash view it restores.
        "d" if flaggable(st) && was_d => {
            remember_next(st, live);
            flag(st, live, Flag::Trash)
        }
        "d" if flaggable(st) => {
            st.pending_d = true;
            None
        }
        "enter"
            if st.screen == MenuScreen::Home && st.home_view == HomeView::Trash && !st.chats =>
        {
            flag(st, live, Flag::Trash)
        }
        "m" if flaggable(st) && !st.chats => {
            let cx = Ctx::new(live, st);
            let (id, current) = cx.ws().map(|w| (w.p.id, w.p.collection.clone()))?;
            drop(cx);
            st.ws = Some(id);
            st.editing = Editing::Collection;
            st.text = current.unwrap_or_default();
            None
        }
        "v" if st.screen == MenuScreen::Home => {
            st.home_view = st.home_view.next();
            st.ws = None;
            st.row = 0;
            None
        }
        // Home's list: sort by the next column, reverse, open the Status filter.
        "s" if home_list(st) => {
            st.ui.apply(UiAction::SortNext);
            None
        }
        "S" if home_list(st) => {
            st.ui.apply(UiAction::SortFlip);
            None
        }
        "f" if st.screen == MenuScreen::Home => {
            st.ui.apply(UiAction::Open(MenuKind::Filter(STATUS)));
            None
        }
        "j" | "down" => {
            step(st, live, 1);
            None
        }
        "k" | "up" => {
            step(st, live, -1);
            None
        }
        "h" | "left" => {
            out(st);
            None
        }
        "l" | "right" => {
            into(st, live);
            None
        }
        "enter" | "c" => open(st, live, false),
        "r" => open(st, live, true),
        "y" | "a" | "n" | "N" if st.screen == MenuScreen::Inbox => decide(st, live, key),
        _ => None,
    };
    // A new Hub action voids the redo of a taken-back inbox answer (as it voids the stack's).
    if matches!(out, Some(Action::Do { .. })) {
        st.unheld = None;
    }
    out
}

#[derive(Clone, Copy)]
enum Flag {
    Star,
    Archive,
    Trash,
}

/// Where `*`, `z`, `D` and `m` act: Home's table (a workspace) and its chat list (a chat).
fn flaggable(st: &MenuState) -> bool {
    st.screen == MenuScreen::Home
}

/// Before `dd` / `z` on a workspace: the row after it (or before, at the end) becomes the
/// cursor's fallback.
fn remember_next(st: &mut MenuState, live: &Live) {
    if st.chats {
        return;
    }
    let cx = Ctx::new(live, st);
    let next = cx.sel.and_then(|sel| {
        let at = cx.shown.iter().position(|&i| i == sel)?;
        let n = cx
            .shown
            .get(at + 1)
            .or_else(|| cx.shown.get(at.checked_sub(1)?))?;
        Some(cx.all[*n].p.id)
    });
    let ws = cx.ws().map(|w| w.p.id);
    drop(cx);
    st.ws = ws;
    st.ws_next = next;
}

/// What toggling `f` sets: star flips; archive and trash go to that state, or back to active
/// when already there.
fn toggled(f: Flag, starred: bool, state: ItemState) -> (Option<bool>, Option<ItemState>) {
    let flip = |to| Some(if state == to { ItemState::Active } else { to });
    match f {
        Flag::Star => (Some(!starred), None),
        Flag::Archive => (None, flip(ItemState::Archived)),
        Flag::Trash => (None, flip(ItemState::Trashed)),
    }
}

/// The words of an entry's label: "star" / "unstar", "archive" / "unarchive", "trash" /
/// "restore".
fn flag_word(f: Flag, starred: bool, state: ItemState) -> &'static str {
    match f {
        Flag::Star if starred => "unstar",
        Flag::Star => "star",
        Flag::Archive if state == ItemState::Archived => "unarchive",
        Flag::Archive => "archive",
        Flag::Trash if state == ItemState::Trashed => "restore",
        Flag::Trash => "trash",
    }
}

/// `*`, `z`, `dd` on the cursor workspace, or on the chat in the chat list: an undoable
/// [`Action::Do`] whose undo puts back what was there. Trashing a chat also closes it on the
/// canvas (preview `trashChat`); its undo reopens it only if it was open.
fn flag(st: &MenuState, live: &Live, f: Flag) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let w = cx.ws()?;
    if st.chats {
        let th = &w.threads[cx.chat()?];
        let root = th.nodes.first().filter(|n| n.parent_id.is_none())?;
        let (was_starred, was) = (root.content.starred, root.content.state);
        let (starred, state) = toggled(f, was_starred, was);
        let chat = |starred, state| Call::ChatUpdate {
            node_id: root.id,
            title: None,
            description: None,
            by: Author::Owner,
            starred,
            collection: None,
            state,
        };
        let mut redo = vec![chat(starred, state)];
        let mut undo = vec![chat(starred.map(|_| was_starred), state.map(|_| was))];
        // Trashing a chat whose turn runs (in it or any of its branches) stops Claude first:
        // `turn.cancel` by any node of a chat stops that chat's turns. Undo does not restart it.
        if state == Some(ItemState::Trashed) && chat_running(live, w.p.id, root.id) {
            redo.insert(
                0,
                Call::TurnCancel {
                    node_id: Some(root.id),
                },
            );
        }
        if state == Some(ItemState::Trashed) && !root.content.off_canvas {
            redo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: true,
            });
            undo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: false,
            });
        }
        // Restore from the trash reopens it on the canvas (trash closed it).
        if was == ItemState::Trashed && state == Some(ItemState::Active) && root.content.off_canvas
        {
            redo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: false,
            });
            undo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: true,
            });
        }
        return Some(Action::Do {
            label: format!("{} {}", flag_word(f, was_starred, was), th.title),
            undo,
            redo,
        });
    }
    let (starred, state) = toggled(f, w.p.starred, w.p.state);
    let ws = |starred, state| Call::ProjectUpdate {
        project_id: w.p.id,
        starred,
        collection: None,
        state,
    };
    Some(Action::Do {
        label: format!("{} {}", flag_word(f, w.p.starred, w.p.state), w.p.name),
        undo: vec![ws(starred.map(|_| w.p.starred), state.map(|_| w.p.state))],
        redo: vec![ws(starred, state)],
    })
}

/// A turn streams somewhere in the chat rooted at `root` (its main line or a branch).
fn chat_running(live: &Live, project: ProjectId, root: NodeId) -> bool {
    let Some(nodes) = live.nodes.get(&project) else {
        return false;
    };
    let parent: HashMap<NodeId, Option<NodeId>> =
        nodes.iter().map(|n| (n.id, n.parent_id)).collect();
    let root_of = |mut id: NodeId| {
        while let Some(Some(p)) = parent.get(&id) {
            id = *p;
        }
        id
    };
    nodes
        .iter()
        .any(|n| n.status == NodeStatus::Streaming && root_of(n.id) == root)
}

/// The workspace table is what `s` / `S` sort.
fn home_list(st: &MenuState) -> bool {
    st.screen == MenuScreen::Home
}

/// Pin the request the inbox cursor shows, so the next decision key answers that one.
pub fn pin(st: &mut MenuState, live: &Live) {
    let id = Ctx::new(live, st).request().map(|r| r.request_id.clone());
    st.request = id;
}

fn go(st: &mut MenuState, screen: MenuScreen) {
    st.screen = screen;
    st.filter.clear();
    st.row = 0;
    st.chats = false;
}

fn step(st: &mut MenuState, live: &Live, d: isize) {
    let cx = Ctx::new(live, st);
    match st.screen {
        MenuScreen::Home if st.chats => {
            let heads: Vec<NodeId> = cx.ws().map_or(vec![], |w| {
                cx.chats().iter().map(|&i| w.threads[i].head).collect()
            });
            let cur = cx.ws().zip(cx.chat()).map(|(w, i)| w.threads[i].head);
            let next = moved(&heads, cur.as_ref(), d);
            drop(cx);
            st.thread = next.or(st.thread);
        }
        MenuScreen::Home => {
            let ids: Vec<ProjectId> = cx.shown.iter().map(|&i| cx.all[i].p.id).collect();
            let cur = cx.sel.map(|i| cx.all[i].p.id);
            let next = moved(&ids, cur.as_ref(), d);
            drop(cx);
            if next != st.ws {
                st.thread = None;
            }
            st.ws = next.or(st.ws);
        }
        MenuScreen::Inbox => {
            let ids: Vec<String> = cx.pending().iter().map(|r| r.request_id.clone()).collect();
            let cur = cx.request().map(|r| r.request_id.clone());
            drop(cx);
            st.request = moved(&ids, cur.as_ref(), d).or(st.request.take());
        }
    }
}

/// `h`: out of the chat list, back to the table.
fn out(st: &mut MenuState) {
    st.chats = false;
}

/// `l`: Home's table → the cursor workspace's chat list (in the details card, which opens).
fn into(st: &mut MenuState, live: &Live) {
    if st.screen != MenuScreen::Home || st.chats {
        return;
    }
    let cx = Ctx::new(live, st);
    let first = cx
        .ws()
        .zip(cx.chats().first().copied())
        .map(|(w, i)| (w.p.id, w.threads[i].head));
    drop(cx);
    if let Some((ws, head)) = first {
        st.ws = Some(ws);
        st.thread = Some(head);
        st.chats = true;
        st.details_collapsed = false;
    }
}

/// Enter / c / r: the workspace (its own canvas) or the chat under the cursor, on the canvas or
/// in the reader.
fn open(st: &mut MenuState, live: &Live, reader: bool) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let to = |project, node| {
        Some(Action::Open {
            project,
            node,
            reader,
        })
    };
    match st.screen {
        MenuScreen::Home if st.chats => {
            let w = cx.ws()?;
            let th = &w.threads[cx.chat()?];
            to(w.p.id, Some(th.leaf()))
        }
        MenuScreen::Home => cx.ws().and_then(|w| to(w.p.id, None)),
        MenuScreen::Inbox => cx.request().and_then(|r| to(r.project_id, Some(r.node_id))),
    }
}

/// Opening a trashed workspace or chat from the Hub takes it out of the trash first (owner
/// decision, tour v3): the `project.update` / `chat.update` that make it active again. A chat
/// trash also closed on the canvas reopens through the Open itself (`Model::open_node`).
pub fn restore_on_open(live: &Live, project: ProjectId, node: Option<NodeId>) -> Vec<Call> {
    let mut calls = vec![];
    if live
        .projects
        .iter()
        .any(|p| p.id == project && p.state == ItemState::Trashed)
    {
        calls.push(Call::ProjectUpdate {
            project_id: project,
            starred: None,
            collection: None,
            state: Some(ItemState::Active),
        });
    }
    let nodes = live.nodes.get(&project).map_or(&[][..], Vec::as_slice);
    let parent = |id: NodeId| nodes.iter().find(|n| n.id == id);
    let mut root = node.and_then(parent);
    while let Some(p) = root.and_then(|n| n.parent_id).and_then(parent) {
        root = Some(p);
    }
    if let Some(r) = root.filter(|r| r.content.state == ItemState::Trashed) {
        calls.push(Call::ChatUpdate {
            node_id: r.id,
            title: None,
            description: None,
            by: Author::Owner,
            starred: None,
            collection: None,
            state: Some(ItemState::Active),
        });
    }
    calls
}

fn respond(r: &PermissionRequest, decision: Decision, message: Option<String>) -> Action {
    Action::Send(Call::PermissionRespond {
        request_id: r.request_id.clone(),
        decision,
        updated_input: None,
        message,
    })
}

/// y / a / n / N on the inbox's cursor request. An AskUserQuestion is only declined here: its
/// answer needs an option picked on the canvas card.
fn decide(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let Some(r) = cx.exact() else {
        // The pinned request is gone (resolved, timed out): pin the one now under the cursor and
        // answer nothing, so a key meant for one request never answers another.
        drop(cx);
        pin(st, live);
        return None;
    };
    let pending = cx.pending();
    // The cursor moves to the next request, since this one is about to resolve.
    let i = pending.iter().position(|x| x.request_id == r.request_id)?;
    let next = pending
        .get(i + 1)
        .or(i.checked_sub(1).and_then(|j| pending.get(j)))
        .map(|x| x.request_id.clone());
    let question = is_question(r);
    let (decision, word) = match key {
        "y" if !question => (Decision::Allow, "Allowed once"),
        "a" if !question => (Decision::AllowAlways, "Allowed always"),
        "n" => (Decision::Deny, "Denied"),
        "N" => {
            let id = r.request_id.clone();
            drop(cx);
            st.request = Some(id);
            st.editing = Editing::Why;
            st.text.clear();
            return None;
        }
        _ => return None,
    };
    let held = hold(r, decision, None, word);
    drop(cx);
    st.request = next;
    st.toast = Some(format!("{word}: {}, u undoes", ask(&held.request).row));
    st.held.push(held);
    st.unheld = None;
    None
}

/// A held answer to `r` (see [`Held`]).
fn hold(
    r: &PermissionRequest,
    decision: Decision,
    message: Option<String>,
    word: &'static str,
) -> Held {
    let Action::Send(call) = respond(r, decision, message) else {
        unreachable!("respond makes a Send")
    };
    Held {
        request: r.clone(),
        call,
        word,
        ticks: HOLD_TICKS,
    }
}

fn edit_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let field = st.editing;
    match key {
        "escape" => {
            st.editing = Editing::None;
            match field {
                Editing::Filter => st.filter.clear(),
                Editing::Palette => {
                    st.layer = Layer::None;
                    st.text.clear();
                    // Opened over another surface: back there, not to a Hub never shown.
                    if std::mem::take(&mut st.palette_only) {
                        return Some(Action::Close);
                    }
                }
                _ => st.text.clear(),
            }
            None
        }
        "enter" => {
            st.editing = Editing::None;
            match field {
                Editing::Filter => None,
                Editing::Palette => run(st, live),
                Editing::Why => {
                    let msg = std::mem::take(&mut st.text).trim().to_string();
                    let cx = Ctx::new(live, st);
                    // Only the request the reason was typed for; if it resolved meanwhile, the
                    // reason is dropped rather than sent with another request.
                    let r = cx.exact()?;
                    let held = hold(
                        r,
                        Decision::Deny,
                        (!msg.is_empty()).then_some(msg),
                        "Denied",
                    );
                    drop(cx);
                    st.toast = Some(format!("Denied: {}, u undoes", ask(&held.request).row));
                    st.held.push(held);
                    st.unheld = None;
                    None
                }
                Editing::Model => {
                    let m = std::mem::take(&mut st.text).trim().to_string();
                    Some(Action::Send(Call::SettingsSet {
                        scope: s("global"),
                        key: s("model"),
                        value: if m.is_empty() { Value::Null } else { json!(m) },
                    }))
                }
                Editing::Collection => {
                    let c = std::mem::take(&mut st.text).trim().to_string();
                    let id = st.ws?;
                    let p = live.projects.iter().find(|p| p.id == id)?;
                    let before = p.collection.clone().unwrap_or_default();
                    if before == c {
                        return None;
                    }
                    let set = |c: String| Call::ProjectUpdate {
                        project_id: id,
                        starred: None,
                        collection: Some(c),
                        state: None,
                    };
                    Some(Action::Do {
                        label: format!(
                            "move {} to {}",
                            p.name,
                            if c.is_empty() { "no collection" } else { &c }
                        ),
                        undo: vec![set(before)],
                        redo: vec![set(c)],
                    })
                }
                Editing::None => None,
            }
        }
        "down" | "ctrl-n" if field == Editing::Palette => {
            st.row = (st.row + 1).min(matching(&st.text).len().saturating_sub(1));
            None
        }
        "up" | "ctrl-p" if field == Editing::Palette => {
            st.row = st.row.saturating_sub(1);
            None
        }
        k => {
            let text = if field == Editing::Filter {
                &mut st.filter
            } else {
                &mut st.text
            };
            match k {
                "backspace" => {
                    text.pop();
                }
                "space" => text.push(' '),
                // A single char or a multi-codepoint cluster: every key name is ASCII.
                k if k.chars().count() == 1 || !k.is_ascii() => text.push_str(k),
                _ => return None,
            }
            if field == Editing::Palette {
                st.row = 0;
            }
            None
        }
    }
}

/// Enter in the palette: the command under the cursor.
fn run(st: &mut MenuState, live: &Live) -> Option<Action> {
    let found = matching(&st.text);
    let (c, _) = found.get(st.row.min(found.len().checked_sub(1)?))?;
    st.layer = Layer::None;
    st.palette_only = false;
    st.text.clear();
    st.row = 0;
    match c.cmd {
        Cmd::Canvas(keys) => Some(Action::Run(keys)),
        Cmd::Key(keys) => keys.first().and_then(|k| key(st, live, k)),
        Cmd::Screen(screen) => {
            go(st, screen);
            if screen == MenuScreen::Inbox {
                pin(st, live);
            }
            None
        }
        Cmd::List(k) => {
            if st.screen != MenuScreen::Home {
                go(st, MenuScreen::Home);
            }
            key(st, live, k)
        }
        Cmd::ModelList => {
            st.layer = Layer::Settings;
            st.row = 1;
            st.ui.apply(UiAction::Open(MenuKind::Model));
            None
        }
        Cmd::Settings | Cmd::Model => {
            st.layer = Layer::Settings;
            if c.cmd == Cmd::Model {
                st.row = 1;
                st.editing = Editing::Model;
                st.text = live.model.clone().unwrap_or_default();
            }
            None
        }
    }
}

fn settings_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    match key {
        "escape" => {
            st.layer = Layer::None;
            st.row = 0;
            None
        }
        "j" | "down" => {
            st.row = 1;
            None
        }
        "k" | "up" => {
            st.row = 0;
            None
        }
        "h" | "l" | "left" | "right" if st.row == 0 => {
            let v = timeout_of(live);
            let v = if matches!(key, "h" | "left") {
                v.saturating_sub(TIMEOUT_STEP).max(1)
            } else {
                (v + TIMEOUT_STEP).min(TIMEOUT_MAX)
            };
            Some(Action::Send(Call::SettingsSet {
                scope: s("global"),
                key: s("permission_timeout_secs"),
                value: json!(v),
            }))
        }
        "m" => {
            st.ui.apply(UiAction::Open(MenuKind::Model));
            None
        }
        "enter" if st.row == 1 => {
            st.editing = Editing::Model;
            st.text = live.model.clone().unwrap_or_default();
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
