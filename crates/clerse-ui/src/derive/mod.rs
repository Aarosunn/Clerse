//! The live `Model` as a `Scene`. Pure: no gpui.
//!
//! A thread is a chain of nodes from a head to a leaf. Heads: every root, every fork head (made
//! with `f`), and any child that is neither a fork head nor its parent's continuation.
//! A chain continues through the lowest-id child that is not a fork head (an unsent draft only
//! when no sent message is there to continue with). The retries and
//! edit-and-resends of a message (`content.resend_of`) are attempts of that one message (ADR 0024):
//! the chain continues through the one that stands and the replaced ones (`content.replaced`) are
//! not drawn. One window per thread, keyed by its head id (a message's first attempt), so window
//! ids survive re-derivation.

use crate::state::{IdMap, IdSet};
use std::collections::{BTreeSet, HashMap, HashSet};

use clerse_protocol::{
    AgentStatus, Author, Driver, EndReason, FIRST_ACCOUNT, FileChange, FilePatch, Node, NodeId,
    NodeStatus, PermissionOutcome, PermissionRequest, PlanTask, ProjectId, Role, RuleSource,
    SectionLayout, SectionTile, TaskStatus, ToolCall, ToolKind, ToolStop, WindowKind,
};
use serde_json::Value;

use clerse_theme::tokens::{FOLD_STRIP, FOLD_TAB, MIN_VIEW_W, TAB_SELECTED, TILE_TAB};

use crate::canvas::scene::*;
use crate::canvas::section::{self, Drawn, Home, Open};
use crate::canvas::{layout, views_window};
use crate::chat::pane;
use crate::chat::side::side_win;
use crate::markdown;
use crate::state::{
    Left, Mode, Model, chosen, is_question, is_task_tool, leaves_question, questions, questions_in,
};
use crate::terminal_text::shown;
use crate::viewer;

/// One chat on the canvas: its root, its root thread (`None`: the empty workspace's "New chat"),
/// and its open branches' threads.
type ChatRow = (NodeId, Option<usize>, Vec<usize>);

/// UI-only state that shapes the scene but is not in the daemon.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiState {
    /// Chats (root nodes) folded in place to their head and a strip. In memory only: after a
    /// restart all are open, as on the page.
    pub folded_chats: BTreeSet<NodeId>,
    /// Local files pinned as read-only viewer windows (`shift-p`): path and its lines as read.
    pub pinned_files: Vec<PinnedFile>,
    pub minimap: bool,
    pub focus: bool,
    pub zoom_percent: u32,
    /// Last known usage per thread head, from live `result` events.
    pub context_tokens: HashMap<NodeId, u64>,
    /// Every finished tool line in every chat folded to one chip per reply.
    pub tools_min: bool,
    /// Plan cards the user dismissed, by the reply that carries the list. ponytail: a newer list
    /// lives in a newer reply, so it shows again; per-chat memory if that annoys.
    pub plan_hidden: BTreeSet<NodeId>,
    /// Edit requests whose card shows all of the change, by request id.
    pub asks_open: BTreeSet<String>,
    /// Pinned files the user dragged: top-left in canvas px, by window id. In memory only; a zoom
    /// reset clears it.
    pub win_pos: HashMap<WinId, (f32, f32)>,
    /// The size of a View held by a resize handle, by window id.
    pub win_size: HashMap<WinId, (f32, f32)>,
    /// Where the user put each empty workspace's "New chat" ([`NO_CHAT`]). In memory: there is
    /// no node to save it under until the first message makes one, which takes the box over.
    pub new_chat_boxes: HashMap<ProjectId, SectionLayout>,
    /// The section the pointer holds (moved, or resized), as it is now.
    pub section_hold: Option<SectionLayout>,
    /// Tabs a held card opened on its way (`canvas::carrying`): drawn as shown, not stored. A later
    /// one of the same stack wins.
    pub peeked: Vec<(NodeId, clerse_protocol::ViewsWindowId)>,
    /// Pinned file windows minimised to tab + base (a View's state is the daemon's).
    pub win_min: BTreeSet<WinId>,
    /// The selected View (clicked last), drawn with the lighter tab.
    pub view_sel: Option<clerse_protocol::ViewId>,
    /// Names the user gave pinned files (`TitleKey::File`). In memory only, as the pins are.
    pub titles: HashMap<TitleKey, String>,
    /// A new chat's size (`layout::default_chat_size` of the canvas at the home zoom), kept
    /// current by the workbench; `None` until the canvas is measured (the 860 x 900 caps).
    pub new_chat_size: Option<(f32, f32)>,
    /// Each chat's first layout, fixed the first time it is laid out with its canvas loaded (the
    /// page measures a chat when it is made), so resizing the app does not resize it. By root
    /// node. In memory: the next launch measures again.
    pub homes: HashMap<NodeId, Home>,
    /// The section of each chat that has no stored one, as last drawn: what is open changes it
    /// step by step, so a tile that opens joins the section as it stands. By root node.
    pub laid: HashMap<NodeId, SectionLayout>,
    /// Decoded image tabs cached by `(ViewId, tab)` and content fingerprint across `derive()`s.
    pub image_cache: viewer::ImageCache,
    /// What the file, output and diff cards showed in the last `derive()`.
    pub card_bodies: viewer::Bodies,
    /// The chat windows as the last `derive()` made them.
    pub windows: Windows,
    /// Edited assistant replies currently toggled to show their original text (M26).
    pub reply_show_orig: BTreeSet<NodeId>,
    /// The reply whose display text is being edited: drawn whole, under one editor.
    pub reply_editing: Option<NodeId>,
    /// The line whose context panel is open: only its numbers say how old they are, so no other
    /// window changes with the minute.
    pub context_open: Option<WinId>,
    /// What has the colour instead of the selected chat's or branch's window.
    pub lit: Option<Lit>,
    /// Whose each View is, as last known: the message it was made at may be deleted while the
    /// View stands.
    pub view_owners: HashMap<clerse_protocol::ViewId, ViewOwner>,
    /// The tiled card that fills its Views window (its siblings are not drawn meanwhile).
    pub card_max: Option<clerse_protocol::ViewId>,
    /// The docked branch each message shows in place (M20), by the message's first attempt. In
    /// memory only; it counts while that branch is docked there.
    pub dock_pick: HashMap<NodeId, NodeId>,
    /// What stood in the box of a branch not sent yet when it was put in place, by its head.
    pub unsent: HashMap<NodeId, String>,
    /// The open agents and shells windows and their tabs. In memory only: after a restart all are
    /// closed.
    pub sides: crate::state::side_windows::SideWindows,
}

/// The one window with the colour when that is not the selected chat's or branch's: its tab is
/// brick, and that one's is not (`C.selW`). Its text field, if it has one, has the keys
/// (`Workbench::follow_keys`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lit {
    pub on: LitOn,
    /// The chat or branch window selected then: it takes the colour back when another is.
    pub over: Option<WinId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LitOn {
    /// This Views window of this chat (root node).
    Views(NodeId, clerse_protocol::ViewsWindowId),
    /// This agents or shells window.
    Side(crate::state::side_windows::SideKey),
    /// This View, which stands free: only while its text has the keys.
    Card(clerse_protocol::ViewId),
}

impl UiState {
    /// What has the colour while window `selected` is the selected one.
    fn lit_over(&self, selected: Option<WinId>) -> Option<LitOn> {
        self.lit.filter(|l| l.over == selected).map(|l| l.on)
    }
}

/// Whose a View is: the chat (root node) and, when it was made in a branch in its section, that
/// branch's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewOwner {
    pub chat: NodeId,
    /// The name of the chat whose section that is.
    pub chat_name: String,
    pub branch: Option<String>,
}

/// The chat a View was opened from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChatIs {
    Open,
    Closed,
    Deleted,
}

/// The grey words after a card's name, "Opened from" them (`ownerName`): the branch, and before it
/// the chat when the card stands in another one's section. `here`: it stands in its owner's.
/// `gone`: its message was deleted. `None`: it is simply the chat's.
fn owner_text(o: &ViewOwner, here: bool, chat: ChatIs, gone: bool) -> Option<String> {
    let gone = gone && chat != ChatIs::Deleted;
    let branch = (o.branch.as_ref()).map(|b| match gone {
        true => format!("{b} (deleted)"),
        false => b.clone(),
    });
    if here {
        return branch;
    }
    let state = match chat {
        ChatIs::Open => "",
        ChatIs::Closed => " (closed)",
        ChatIs::Deleted => " (deleted)",
    };
    let branch = branch.map_or(String::new(), |b| format!(" / {b}"));
    Some(format!("{}{state}{branch}", o.chat_name))
}

impl UiState {
    /// The size a chat made now gets.
    pub fn new_chat_size(&self) -> (f32, f32) {
        self.new_chat_size
            .unwrap_or((layout::CHAT_MAX_W, layout::CHAT_MAX_H))
    }

    /// Do (or, reversed, take back) the naming step `l`.
    pub fn apply_name(&mut self, l: crate::undo::Local) {
        fn set<K: Eq + std::hash::Hash, V>(m: &mut HashMap<K, V>, k: K, v: Option<V>) {
            match v {
                Some(v) => m.insert(k, v),
                None => m.remove(&k),
            };
        }
        match l {
            crate::undo::Local::Title { key, to, .. } => set(&mut self.titles, key, to),
            crate::undo::Local::Kids { .. }
            | crate::undo::Local::Side { .. }
            | crate::undo::Local::Queue { .. } => {}
        }
    }

    /// Fix the first layout of each chat `d` laid out for the first time.
    pub fn keep_homes(&mut self, d: &Derived) {
        for s in d.sections.iter().filter(|s| s.layout.root != NO_CHAT) {
            self.homes.entry(s.layout.root).or_insert(s.home);
        }
    }

    /// Remember the sections `d` drew that are not stored ([`UiState::laid`]).
    pub fn keep_laid(&mut self, model: &Model, d: &Derived) {
        let stored = |root| {
            (model.layout.as_ref()).is_some_and(|l| l.sections.iter().any(|s| s.root == root))
        };
        for s in d.sections.iter().map(|s| &s.layout) {
            if s.root == NO_CHAT || stored(s.root) {
                self.laid.remove(&s.root);
            } else {
                self.laid.insert(s.root, s.clone());
            }
        }
    }

    /// Drop per-node UI state for nodes that are no longer in the open project (deleted branches,
    /// switched workspaces).
    pub fn retain_nodes(&mut self, nodes: &[Node]) {
        let live: IdSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        self.homes.retain(|id, _| live.contains(id));
        self.laid.retain(|id, _| live.contains(id));
        self.context_tokens.retain(|id, _| live.contains(id));
        self.folded_chats.retain(|id| live.contains(id));
        self.plan_hidden.retain(|id| live.contains(id));
        self.dock_pick.retain(|id, _| live.contains(id));
        self.unsent.retain(|id, _| live.contains(id));
        self.reply_show_orig.retain(|id| live.contains(id));
        self.sides.retain_owners(|id| live.contains(&id));
    }
}

/// What a renamed title belongs to: a branch (its head's window id) or a pinned file (its path).
/// Never a position, so closing others cannot move it. A View has no title of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TitleKey {
    /// A chat or a branch, by its first node: its title is the daemon's (`chat.update`).
    Chat(NodeId),
    Branch(NodeId),
    File(String),
    /// Not a title: the field of a progress or list card that adds one of your own steps.
    Step(clerse_protocol::ViewId),
    /// A chat's Views window (root node): its name is stored with the chat's section.
    ViewsWindow(NodeId, clerse_protocol::ViewsWindowId),
    /// A View card: its name is its item's title (`view.update`).
    Card(clerse_protocol::ViewId),
}

/// The name the user gave chat or branch `head` in its own tab, which shows it from then on; before,
/// the tab says "Chat" or "Branch".
pub fn tab_name(head: &Node) -> Option<&String> {
    (head.content.title.as_ref()).filter(|_| head.content.tab_named)
}

/// A pinned local file, read once when pinned.
#[derive(Debug, Clone, PartialEq)]
pub struct PinnedFile {
    pub path: String,
    pub lines: Vec<String>,
}

impl PinnedFile {
    /// ponytail: one blocking read, capped at 200 KB, no refresh; a read error is shown as the text.
    pub fn read(path: &str) -> Self {
        use std::io::Read;
        let mut buf = vec![];
        let r = std::fs::File::open(path).and_then(|f| f.take(200_000).read_to_end(&mut buf));
        let lines = match r {
            Ok(_) => shown(&String::from_utf8_lossy(&buf))
                .lines()
                .map(str::to_string)
                .collect(),
            Err(e) => vec![format!("cannot read: {e}")],
        };
        PinnedFile {
            path: path.into(),
            lines,
        }
    }
}

/// Window id of a pinned file: tagged apart from node ids and attachments.
pub fn pinned_win(i: usize) -> WinId {
    (1 << 61) | i as u64
}

/// The daemon window a thread window shows. The daemon resolves the window from any node in it,
/// so `chat.get_mode`, `chat.set_mode` and `chat.clear` name the shown chain's `tip`; their
/// answers name the window's head, which keys its stored mode and `/clear` epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonWindow {
    /// The shown chain's last node: what the calls name.
    pub tip: NodeId,
    /// The head the daemon's answer for `tip` named (`Model::daemon_window`); until one came, the
    /// head named for the nearest node before it, else the first attempt of its first message
    /// (`known_or_guessed_head`).
    pub head: NodeId,
    /// The line shown at the window's end, by its window id: the window's own, or the docked
    /// branch that stands in place. Its text box, picks and history are that line's.
    pub line: WinId,
    /// `head` of the window's own line.
    pub own_head: NodeId,
}

/// A scene plus the maps the views need to turn input back into model terms.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub scene: Scene,
    /// Which node each thread item shows.
    pub node_of_item: IdMap<(WinId, usize), NodeId>,
    pub win_of_node: IdMap<NodeId, WinId>,
    /// Where `Model.selected` is.
    pub cursor: Option<(WinId, usize)>,
    /// Permission card item → request_id.
    pub request_of_item: HashMap<(WinId, usize), String>,
    /// Renamable windows (chats, branches, pinned files) and the key their title is stored by.
    pub title_key: HashMap<WinId, TitleKey>,
    /// Each thread window's daemon window (ADR 0013 / 0015, [`DaemonWindow`]). The window id is
    /// its first message's first attempt; an older branch or fork inside the chain may be a window
    /// of its own in the daemon.
    pub daemon_window: HashMap<WinId, DaemonWindow>,
    /// Nodes inside a replaced attempt, and under it (ADR 0024), and those behind a counter: drawn
    /// nowhere, though `win_of_node` still names the window that shows their message.
    pub hidden: std::collections::HashSet<NodeId>,
    /// Every chat's section as drawn, top chat first.
    pub sections: Vec<Drawn>,
    /// Whose each View is whose message is there (`UiState::view_owners`).
    pub view_owners: HashMap<clerse_protocol::ViewId, ViewOwner>,
    /// The branches folded onto a message's version switcher (M52); none has a tile.
    pub docks: Vec<Dock>,
    /// The messages whose counters an item carries, outer first (a branch shown in place stands
    /// where the message was): one per [`Item::User`]'s `attempts`.
    pub counters_of: HashMap<(WinId, usize), Vec<NodeId>>,
    /// Lines that go on in another one on screen, and which: the ones above a branch shown in
    /// place.
    pub in_place: HashMap<NodeId, NodeId>,
    /// The docked branch each of its nodes is in.
    pub folded: IdMap<NodeId, WinId>,
    /// The agents (and shells) of each chat and branch, as their lists show them.
    pub sides: Sides,
}

/// How much work this thread did, for the tests that keep it small.
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Work {
    pub derives: usize,
    /// Chats and branches whose rows were made, and those rows.
    pub windows: usize,
    pub rows: usize,
    /// Bytes of messages compared with what was parsed of them.
    pub read: usize,
    /// Bytes of messages parsed.
    pub parsed: usize,
}

#[cfg(test)]
thread_local! {
    pub(crate) static WORK: std::cell::Cell<Work> = Default::default();
}

#[cfg(test)]
pub(crate) fn worked(f: impl FnOnce(&mut Work)) {
    let mut w = WORK.get();
    f(&mut w);
    WORK.set(w);
}

/// Window of an empty project: a "New chat" whose composer sends the first prompt (the model
/// makes the root then). No node has id 0.
pub const EMPTY_WIN: WinId = 0;
/// The root its section is laid out under. Never saved.
pub const NO_CHAT: NodeId = 0;

/// Context meter scale.
const CONTEXT_MAX: f64 = 200_000.;

/// The scene and lookups for `model`. Images, cards and parsed Markdown of items no longer shown
/// are dropped from their caches afterwards.
pub fn derive(model: &Model, ui: &UiState, now_ms: i64) -> Derived {
    derive_changed(model, ui, now_ms, &Scope::All)
}

/// [`derive`] after a change of `scope`: the same, with the windows of the other chats as they were
/// made last.
pub fn derive_changed(model: &Model, ui: &UiState, now_ms: i64, scope: &Scope) -> Derived {
    let d = derive_scene(model, ui, now_ms, scope);
    ui.image_cache.sweep();
    ui.card_bodies.sweep();
    // A window that was kept did not ask for its texts: only a whole derive tells what is not used.
    if *scope == Scope::All {
        sweep_parsed();
        sweep_test_counts();
    }
    d
}

fn derive_scene(model: &Model, ui: &UiState, now_ms: i64, scope: &Scope) -> Derived {
    #[cfg(test)]
    worked(|w| w.derives += 1);
    let mut d = Derived {
        scene: Scene {
            crumb: vec![crumb("clerse", false, true)],
            sections: vec![],
            windows: vec![],
            links: vec![],
            selected: None,
            views_lit: false,
            zoom_percent: ui.zoom_percent,
            inbox: model.permissions.len() as u32,
            minimap: ui.minimap,
            sample_data: false,
            focus: false,
            // The workbench owns full screen (it keeps the camera to go back to) and puts it
            // on the scene after each derive.
            expanded: None,
        },
        node_of_item: IdMap::default(),
        win_of_node: IdMap::default(),
        cursor: None,
        request_of_item: HashMap::new(),
        title_key: HashMap::new(),
        daemon_window: HashMap::new(),
        hidden: Default::default(),
        sections: vec![],
        view_owners: HashMap::new(),
        docks: vec![],
        counters_of: HashMap::new(),
        in_place: HashMap::new(),
        folded: IdMap::default(),
        sides: Sides::new(),
    };
    let Some(project) = model.current_project() else {
        return d;
    };
    d.scene.crumb = vec![crumb(&project.name, false, false)];

    // A closed chat (`chat.canvas`) is not drawn at all: no window, no line, no Viewer.
    let found = ui.windows.threads(&model.nodes);
    let (map, closed_threads) = (&found.open, &found.closed);
    d.hidden = map.stand_in.keys().copied().collect();
    let shown_as = |id: NodeId| map.stand_in.get(&id).copied().unwrap_or(id);
    let index: IdMap<NodeId, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    // The chat (root node) of every node. Tree order: what a head hangs off is in an earlier thread.
    let mut chat_of: IdMap<NodeId, NodeId> = IdMap::default();
    for t in map.list.iter().chain(closed_threads) {
        let chat = (t.from.and_then(|p| chat_of.get(&p).copied())).unwrap_or(t.head);
        for &i in &t.nodes {
            chat_of.insert(model.nodes[i].id, chat);
        }
    }
    // A node inside a hidden attempt belongs where the attempt shown in its place does.
    for (&hidden, &s) in &map.stand_in {
        if let Some(&chat) = chat_of.get(&s) {
            chat_of.insert(hidden, chat);
        }
    }
    let threads = &map.list;
    for t in threads {
        for &i in &t.nodes {
            d.win_of_node.insert(model.nodes[i].id, t.head as WinId);
        }
    }
    // A docked branch has no window: its nodes belong to the window of the message it sits on.
    let docks = docked::docks(&model.nodes, &index, map);
    let owner_of: HashMap<NodeId, NodeId> = docks.iter().map(|k| (k.head, k.owner)).collect();
    for k in &docks {
        let mut host = k.owner;
        while let Some(&o) = owner_of.get(&host) {
            host = o;
        }
        for t in map.list.iter().filter(|t| t.head == k.head) {
            for &i in &t.nodes {
                // A View stays its branch's while it is docked.
                d.folded.insert(model.nodes[i].id, k.head as WinId);
                d.win_of_node.insert(model.nodes[i].id, host as WinId);
                d.hidden.insert(model.nodes[i].id);
            }
        }
    }
    for (&hidden, &s) in &map.stand_in {
        if let Some(&w) = d.win_of_node.get(&s) {
            d.win_of_node.insert(hidden, w);
        }
        if let Some(&b) = d.folded.get(&s) {
            d.folded.insert(hidden, b);
        }
    }
    // What each window shows; what a branch in place covers is hidden, the branch is not.
    let mut lines: HashMap<NodeId, Vec<Stretch>> = HashMap::new();
    for t in map.list.iter().filter(|t| !owner_of.contains_key(&t.head)) {
        let seen = |t: &Thread| seen_of(model, &index, t);
        let line = docked::line(&docks, &map.list, &ui.dock_pick, t.head, seen);
        if let [above @ .., last] = &line[..]
            && !above.is_empty()
        {
            for s in &line {
                let own = map.list.iter().find(|t| t.head == s.head);
                for &i in own.iter().flat_map(|t| &t.nodes) {
                    let id = model.nodes[i].id;
                    if s.nodes.contains(&i) || s.head == last.head {
                        d.hidden.remove(&id);
                    } else {
                        d.hidden.insert(id);
                    }
                }
            }
            (d.in_place).extend(above.iter().map(|s| (s.head, last.head)));
        }
        lines.insert(t.head, line);
    }
    d.docks = docks.clone();

    // Which windows go where: one row per chat with a section of its own (its root thread), and
    // what stands in that section with it: its branches, and those `/clear` cut loose from it.
    let section_of = |chat: NodeId| section_of(model, &index, chat);
    let mut chats: Vec<ChatRow> = vec![];
    for (ti, t) in threads.iter().enumerate() {
        if owner_of.contains_key(&t.head) {
            continue;
        }
        let chat = section_of(chat_of[&t.head]);
        if t.head == chat {
            chats.push((chat, Some(ti), vec![]));
        } else if let Some(c) = chats.iter_mut().find(|c| c.0 == chat) {
            c.2.push(ti);
        }
    }
    // Where a View's card stands: the chat of that section. The section whose stored layout has the
    // card says it: a card may stand in another chat's, is hidden while that chat is closed, and
    // goes back to its owner's when it is deleted. Any other card stands with the window its message
    // is in; one whose message was deleted stays in its chat's section, with no window of its own.
    let stored = cards_stored(model.layout.as_ref());
    let node_at = |id: NodeId| index.get(&id).map(|&i| &model.nodes[i]);
    let owner = |v: &clerse_protocol::View| -> Option<NodeId> {
        let node = v.node_id?;
        let own = chat_of.get(&node).copied();
        let kept = (stored.get(&v.id).copied()).filter(|c| index.contains_key(c));
        let abroad =
            kept.filter(|&c| own.is_none_or(|o| clerse_protocol::section_chat(node_at, o) != c));
        let chat = match (abroad, own) {
            (Some(c), _) => section_of(c),
            (None, Some(o)) => {
                d.win_of_node.get(&node)?;
                section_of(o)
            }
            (None, None) if index.contains_key(&node) => return None,
            (None, None) => section_of(ui.view_owners.get(&v.id)?.chat),
        };
        chats.iter().any(|c| c.0 == chat).then_some(chat)
    };
    // Daemon Views with a window, each in the row of its chat.
    let views: Vec<(&clerse_protocol::View, usize)> = (model.views.iter())
        .filter(|v| viewer::drawn(v))
        .filter_map(|v| {
            let chat = owner(v)?;
            Some((v, chats.iter().position(|c| c.0 == chat)?))
        })
        .collect();

    // Their minimised and hidden cards: a Views window lives on with them.
    let mut resting: HashMap<NodeId, Vec<clerse_protocol::ViewId>> = HashMap::new();
    for v in model.views.iter().filter(|v| viewer::resting(v)) {
        if let Some(chat) = owner(v) {
            resting.entry(chat).or_default().push(v.id);
        }
    }

    let empty = threads.is_empty();
    let selected_win = model
        .selected
        .and_then(|s| d.win_of_node.get(&s).copied())
        .or(empty.then_some(EMPTY_WIN));
    d.scene.selected = selected_win;
    let ctx = Ctx {
        model,
        index: &index,
        scope,
        groups: &map.groups,
        docks: &docks,
        lines: &lines,
        threads: &map.list,
        ui,
        clock: Clock::at(now_ms),
        selected_win,
        shells: model.shells_by_reply(),
        agent_calls: model.agent_calls(),
        said_model: Default::default(),
    };

    // Windows first (rects come from the layout, which needs the branch windows' heights).
    if empty {
        chats.push((NO_CHAT, None, vec![]));
    }
    // The chats (of sections) in which something changed.
    let touched = match scope {
        Scope::All => None,
        Scope::Chats(nodes) => {
            let chats = nodes.iter().filter_map(|n| chat_of.get(n));
            Some(chats.map(|&c| section_of(c)).collect())
        }
    };
    let mut making = ui.windows.making(&ctx, touched);
    // Per chat: its window and its branch windows.
    let mut chat_w: Vec<(Win, Vec<Win>)> = chats
        .iter()
        .enumerate()
        .map(|(ci, (chat, main, branches))| {
            let mut win = |ti: Option<usize>| {
                let mut w = making.window(&ctx, &mut d, ti.map(|ti| threads[ti].head), *chat);
                // The empty workspace's "New chat" stands in its section as every chat does.
                w.section = Some(layout::chat_section(ci));
                w
            };
            let mut m = win(*main);
            m.folded = ui.folded_chats.contains(&(m.id as NodeId));
            (m, branches.iter().map(|&ti| win(Some(ti))).collect())
        })
        .collect();
    making.done();

    d.sides = sides::lists(&ctx, &d, chats.iter().map(|c| c.0));
    for w in (chat_w.iter_mut()).flat_map(|(m, b)| std::iter::once(m).chain(b)) {
        w.side.chips = sides::chips(&ctx, &d.sides, w.id);
    }
    // The open agents and shells windows, each with the chat it is in.
    let open_sides: Vec<_> = (sides::open(ui, &d.sides).into_iter())
        .filter_map(|s| Some((*chat_of.get(&s.0.owner)?, s)))
        .collect();

    // The branches' names, for the cards opened from them: a folded one has no window.
    let folded_names = (threads.iter())
        .filter(|t| owner_of.contains_key(&t.head))
        .map(|t| (t.head as WinId, folded_branch(&ctx, t)));
    let branch_name_of: HashMap<WinId, String> = (chat_w.iter().flat_map(|(_, b)| b))
        .filter_map(|w| Some((w.id, w.branch.clone()?)))
        .chain(folded_names)
        .map(|(id, word)| {
            let named = index.get(&(id as NodeId)).map(|&i| &model.nodes[i]);
            (id, named.and_then(tab_name).cloned().unwrap_or(word))
        })
        .collect();
    // The chat or branch a message is in, folded or not.
    let made_in = |d: &Derived, n: &NodeId| d.folded.get(n).or(d.win_of_node.get(n)).copied();
    let chat_name = |chat: NodeId| {
        let mut windows = (chat_w.iter()).flat_map(|(m, b)| std::iter::once(m).chain(b));
        let win = windows.find(|w| w.id == chat as WinId);
        win.map(|w| w.title.clone())
            .or_else(|| node_at(chat).map(branch_name))
    };
    let standing: HashSet<clerse_protocol::ViewId> = views.iter().map(|(v, _)| v.id).collect();
    for v in &model.views {
        let Some((node, &chat)) = v.node_id.and_then(|n| Some((n, chat_of.get(&n)?))) else {
            continue;
        };
        let at = section_of(chat);
        let branch = match made_in(&d, &node) {
            Some(win) if win == at as WinId => None,
            Some(win) => branch_name_of.get(&win).cloned(),
            // Its chat is closed: only a card that stands in another one's section names it.
            None if standing.contains(&v.id) => (closed_threads.iter())
                .find(|t| t.nodes.iter().any(|&i| model.nodes[i].id == shown_as(node)))
                .filter(|t| t.head != chat)
                .map(|t| {
                    let named = node_at(t.head).and_then(tab_name).cloned();
                    named.unwrap_or_else(|| folded_branch(&ctx, t))
                }),
            None => continue,
        };
        let owner = ViewOwner {
            chat,
            chat_name: chat_name(at).unwrap_or_default(),
            branch,
        };
        d.view_owners.insert(v.id, owner);
    }

    let placed = |mut w: Win, r: Rect| {
        w.rect = r;
        w
    };
    // View rects by index into `views`; `None`: not drawn (under a card that fills its Views window).
    let mut view_rect: Vec<Option<(Rect, Option<SectionId>)>> = vec![None; views.len()];
    let mut top = layout::FLOW_Y;
    let mut widest = 0f32;
    let chat_of: HashMap<WinId, NodeId> = (chats.iter().zip(&chat_w))
        .flat_map(|((root, ..), (main, branches))| {
            (std::iter::once(main).chain(branches)).map(|w| (w.id, *root))
        })
        .chain((views.iter()).map(|(v, ci)| (viewer::view_win(v.id), chats[*ci].0)))
        .chain((open_sides.iter()).map(|(chat, (k, w))| (side_win(k.kind, w.shown), *chat)))
        .collect();
    for (ci, ((root, _, branches), (main, bw))) in chats.iter().zip(chat_w).enumerate() {
        let own: Vec<usize> = (0..views.len()).filter(|&i| views[i].1 == ci).collect();
        let flow = (layout::FLOW_X, top);
        let id = layout::chat_section(ci);
        // A loose View (`View::place`) stands free; the others are cards in the Views window.
        let (free, tiled): (Vec<usize>, Vec<usize>) =
            (own.iter()).partition(|&&i| views[i].0.place.is_some());
        let mut open_branches: Vec<NodeId> = branches.iter().map(|&ti| threads[ti].head).collect();
        open_branches.sort_unstable();
        let ids: Vec<clerse_protocol::ViewId> = tiled.iter().map(|&i| views[i].0.id).collect();
        let open = Open {
            branches: open_branches,
            agents: (open_sides.iter())
                .filter(|(chat, _)| chat == root)
                .map(|(_, (k, _))| k.tile())
                .collect(),
            views: ids,
            resting: resting.remove(root).unwrap_or_default(),
        };
        let home = (ui.homes.get(root).copied())
            .unwrap_or_else(|| Home::new(ui.new_chat_size(), !open.views.is_empty()));
        let at = (f64::from(flow.0), f64::from(flow.1));
        let mut base = stored_section(model, ui, *root)
            .or_else(|| {
                let was = ui.laid.get(root)?.clone();
                Some(SectionLayout {
                    x: at.0,
                    y: at.1,
                    ..was
                })
            })
            .unwrap_or_else(|| home.layout(*root, at));
        for (_, tab) in ui.peeked.iter().filter(|(chat, _)| chat == root) {
            views_window::show(&mut base, *tab);
        }
        let drawn = Drawn {
            id,
            layout: section::settle(&base, &home, &open),
            home,
            open,
            views: own
                .iter()
                .map(|&i| viewer::view_win(views[i].0.id))
                .collect(),
        };
        let solved = section::solve(&drawn.layout);
        let mut views_wins = views_window::drawn(&drawn.layout, &drawn.open, &solved);
        // The window with the colour; in a stack the tab that shows has it.
        let sel = match ui.lit_over(selected_win) {
            Some(LitOn::Views(chat, id)) if chat == *root => {
                Some(views_window::top(&drawn.layout, &drawn.open, id))
            }
            _ => None,
        };
        for w in views_wins.iter_mut().filter(|w| Some(w.id) == sel) {
            w.sel = true;
            d.scene.views_lit = true;
        }
        // A card that fills its window covers its siblings: only it is drawn.
        let max = (ui.card_max).and_then(|m| {
            let (id, _) = solved.cards.iter().find(|(_, c)| c.rect(m).is_some())?;
            let frame = views_wins.iter().find(|w| w.id == *id)?.frame;
            Some((m, *id, viewer::panel::room(frame)))
        });
        for &i in &tiled {
            let v = views[i].0.id;
            let home = solved.cards.iter().find(|(_, c)| c.rect(v).is_some());
            view_rect[i] = match (max, home) {
                (Some((m, _, room)), _) if m == v => Some(room),
                (Some((_, w, _)), Some((id, _))) if w == *id => None,
                (_, home) => home.and_then(|(_, c)| c.rect(v)),
            }
            .map(|r| (r, Some(id)));
        }
        for w in &views_wins {
            let key = TitleKey::ViewsWindow(*root, w.id);
            d.title_key
                .insert(views_window::window_id(*root, w.id), key);
        }
        let mut chat = solved.chat;
        let mut frame = solved.frame;
        let alone = section::alone(&drawn.layout);
        // Folded, it keeps its tile: only the window in it is its head and a strip. Alone, its
        // section closes round that.
        if main.folded {
            let head = if alone { TAB_SELECTED } else { TILE_TAB };
            chat.h = head + FOLD_STRIP;
            if alone {
                frame = section::around(chat);
            }
        }
        let foot = section::footprint(&drawn.layout);
        let below = foot.y + foot.h - drawn.layout.y as f32;
        top = section::top_under(top + below) as f32;
        widest = widest.max(layout::right(&solved.frame));
        d.scene.sections.push(Section {
            id,
            label: main.title.clone(),
            count: None,
            detail: None,
            dot: Dot::None,
            label_inset: 0.,
            rect: frame,
            tiled: Some(Tiled {
                chat: *root,
                alone: alone.then_some(chat),
                state: section_state(&main, &bw),
                gutters: solved.gutters.clone(),
                views: views_wins,
                symbols: views_window::symbols(&drawn.layout, &drawn.open),
            }),
        });
        for i in free {
            let p = views[i].0.place.expect("a loose View has its place");
            let r = Rect {
                x: p.x as f32,
                y: p.y as f32,
                w: p.w as f32,
                h: p.h as f32,
            };
            view_rect[i] = Some((r, None));
        }
        // An agents window whose branch is not open has no tile (`Open::tiles`).
        let mut side_wins = vec![];
        for (_, (key, tabs)) in open_sides.iter().filter(|(chat, _)| chat == root) {
            let owner = (std::iter::once(&main).chain(&bw)).find(|w| w.id == key.owner as WinId);
            let at = solved.tile(key.tile()).zip(owner).zip(d.sides.remove(key));
            let Some(((r, owner), list)) = at else {
                continue;
            };
            let w = sides::window(&ctx, &mut d, &list, (*key, tabs.clone()), owner, r);
            d.sides.insert(*key, list);
            side_wins.extend(w);
        }
        d.scene.views_lit |=
            (side_wins.iter()).any(|w| w.side.head.as_ref().is_some_and(|h| h.lit));
        d.scene.windows.push(placed(main, chat));
        d.scene.windows.extend(side_wins);
        for w in bw {
            let r = solved.tile(SectionTile::Branch(w.id as NodeId));
            let r = r.expect("every open branch is a tile");
            d.scene.windows.push(placed(w, r));
        }
        d.sections.push(drawn);
    }
    let pinned = layout::pinned(ui.pinned_files.len(), widest);
    let pinned_rects = pinned.as_ref().map_or(vec![], |c| c.rects.clone());
    d.scene.sections.extend(pinned.map(|c| c.section));

    if let Some(LitOn::Card(id)) = ui.lit_over(selected_win) {
        d.scene.views_lit |= (model.views.iter()).any(|v| v.id == id && viewer::drawn(v));
    }
    // The cards of the selected window, wherever they are: none while a Views window has the
    // colour.
    let own: HashSet<clerse_protocol::ViewId> = (model.views.iter())
        .filter(|v| !d.scene.views_lit && (viewer::drawn(v) || viewer::resting(v)))
        .filter(|v| {
            let win = v.node_id.and_then(|n| made_in(&d, &n));
            win.is_some() && win == selected_win
        })
        .map(|v| v.id)
        .collect();
    for (s, drawn) in (d.scene.sections.iter_mut())
        .filter_map(|s| Some((s.tiled.as_mut()?, s.id)))
        .filter_map(|(t, id)| Some((t, d.sections.iter().find(|x| x.id == id)?)))
    {
        let holds = |id| {
            let w = views_window::find(&drawn.layout, id);
            w.is_some_and(|w| w.cards.iter().any(|c| own.contains(c)))
        };
        for tab in s.views.iter_mut().flat_map(|v| &mut v.tabs) {
            tab.own = holds(tab.id);
        }
        for m in &mut s.symbols {
            m.own = holds(m.id);
        }
    }

    // View windows and their lines; mark the margin icons of their tools open.
    for ((v, row), at) in views.iter().zip(&view_rect) {
        let Some((rect, section)) = *at else {
            continue;
        };
        let id = viewer::view_win(v.id);
        let mut w = view_window(model, ui, v, rect);
        w.section = section;
        w.own = own.contains(&v.id);
        let gone = !d.view_owners.contains_key(&v.id);
        w.meta = match (d.view_owners.get(&v.id)).or_else(|| ui.view_owners.get(&v.id)) {
            Some(o) => {
                let at = section_of(o.chat);
                let chat = match index.contains_key(&at) {
                    false => ChatIs::Deleted,
                    true if closed(model, &index, at) => ChatIs::Closed,
                    true => ChatIs::Open,
                };
                owner_text(o, chats[*row].0 == at, chat, gone)
            }
            None => Some("Branch (deleted)".into()),
        };
        // A progress or list card takes new items through the rename field (`TitleKey::Step`).
        if matches!(w.body, Body::Progress { .. }) {
            d.title_key.insert(id, TitleKey::Step(v.id));
        } else {
            d.title_key.insert(id, TitleKey::Card(v.id));
        }
        // Linked: one solid line from the chat or branch it feeds (from the message it was
        // made at when that is in the window, else the window's last item).
        let linked = v.linked_id.and_then(|n| d.win_of_node.get(&n).copied());
        if let Some(lw) = linked {
            let from_item = v
                .node_id
                .and_then(|n| first_item(&d, lw, shown_as(n)))
                .or_else(|| last_item(&d, lw));
            if let Some(from_item) = from_item {
                d.scene.links.push(Link {
                    kind: LinkKind::ViewLinked,
                    from_win: lw,
                    from_item,
                    from_attachment: None,
                    to_win: id,
                });
            }
        }
        if let Some((n, tool)) = viewer::tool_of(model, &v.item)
            && let Some(&chat) = d.win_of_node.get(&n.id)
            && let Some(from_item) = icons_item(&d, chat, n.id)
        {
            let slot = |tool: usize| {
                n.content.tools[..tool]
                    .iter()
                    .filter(|t| attach_kind(t.kind).is_some())
                    .count()
            };
            if let Some(src) = d.scene.windows.iter_mut().find(|w| w.id == chat)
                && let Body::Thread { items, .. } = &mut src.body
                && let Some(Item::Assistant { attachments, .. }) = items.get_mut(from_item)
            {
                // A diff shows several edits of its file: the icon of each is open.
                for i in n.content.diff_of(tool) {
                    if let Some(a) = attachments.get_mut(slot(i)) {
                        a.opens = Some(id);
                        a.active = true;
                    }
                }
                let slot = slot(tool);
                if linked.is_none() && slot < attachments.len() {
                    d.scene.links.push(Link {
                        kind: LinkKind::Attachment,
                        from_win: chat,
                        from_item,
                        from_attachment: Some(slot),
                        to_win: id,
                    });
                }
            }
        }
        d.scene.windows.push(w);
    }
    // Pinned files follow the attachments in the same column; no chat link (they belong to none).
    for (i, (f, rect)) in ui.pinned_files.iter().zip(&pinned_rects).enumerate() {
        let key = TitleKey::File(f.path.clone());
        d.title_key.insert(pinned_win(i), key.clone());
        d.scene.windows.push(Win {
            section: Some(layout::PINNED),
            meta: Some("pinned".into()),
            ..Win::new(
                pinned_win(i),
                WinKind::File,
                ui.titles
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| file_name(&f.path)),
                *rect,
                Body::Terminal {
                    lines: f.lines.clone().into(),
                    footer: Some(f.path.clone()),
                },
            )
        });
    }

    // What the pointer holds, or put somewhere.
    for w in &mut d.scene.windows {
        if let Some(&(x, y)) = ui.win_pos.get(&w.id) {
            (w.rect.x, w.rect.y) = (x, y);
        }
        if let Some(&(cw, ch)) = ui.win_size.get(&w.id) {
            (w.rect.w, w.rect.h) = (cw, ch);
        }
        if w.kind != WinKind::Thread && ui.win_min.contains(&w.id) {
            // A minimised pinned file shrinks to its tab (with restore beside it).
            w.folded = true;
            w.body = Body::Empty;
            (w.rect.w, w.rect.h) = (MIN_VIEW_W, FOLD_TAB);
        }
    }

    items::mark_shared_edits(&mut d.scene.windows);

    // Branch lines: from the item showing what a thread hangs off to the thread's window.
    for t in threads.iter().filter(|t| !owner_of.contains_key(&t.head)) {
        let Some(parent) = t.from else {
            continue;
        };
        // A thread of a closed chat has no window to leave from.
        let Some(&from_win) = d.win_of_node.get(&parent) else {
            continue;
        };
        let from_item = d
            .node_of_item
            .iter()
            .filter(|(k, v)| **v == parent && k.0 == from_win)
            .map(|(k, _)| k.1)
            .min();
        if let Some(from_item) = from_item {
            d.scene.links.push(Link {
                kind: LinkKind::Branch,
                from_win,
                from_item,
                from_attachment: None,
                to_win: t.head as WinId,
            });
        }
    }
    // Stable line order for the router: source window order, then item.
    let order: HashMap<WinId, usize> = d
        .scene
        .windows
        .iter()
        .enumerate()
        .map(|(i, w)| (w.id, i))
        .collect();
    // A folded section's windows are not drawn: neither are their lines.
    d.scene
        .links
        .retain(|l| order.contains_key(&l.from_win) && order.contains_key(&l.to_win));
    d.scene
        .links
        .sort_by_key(|l| (order[&l.from_win], l.from_item, l.from_attachment));

    if let Some(s) = model.selected {
        d.cursor = d
            .node_of_item
            .iter()
            .filter(|(_, v)| **v == s)
            .map(|(k, _)| *k)
            .min_by_key(|k| k.1);
    }
    // The other chats' windows recede to clay (UX page `.dim`).
    if let Some(chat) = selected_win.and_then(|w| chat_of.get(&w)) {
        for w in &mut d.scene.windows {
            w.clay = chat_of.get(&w.id).is_some_and(|c| c != chat);
        }
    }
    d.scene.focus = ui.focus && selected_win.is_some();
    if d.scene.focus {
        for w in &mut d.scene.windows {
            w.dimmed = Some(w.id) != selected_win;
        }
    }
    if let Some(w) = d.scene.windows.iter().find(|w| Some(w.id) == selected_win) {
        // workspace / chat / branch: a branch's middle segment is its chat's (root window's)
        // title, not its own.
        let root = crate::btw::root_of(model, w.id as NodeId) as WinId;
        let chat = (d.scene.windows.iter())
            .find(|c| w.kind == WinKind::Thread && c.kind == WinKind::Thread && c.id == root)
            .unwrap_or(w);
        // An agent's or shell's window with the colour is what is selected: its name stands there.
        let side = (d.scene.windows.iter())
            .find(|w| w.side.head.as_ref().is_some_and(|h| h.lit))
            .map(|w| w.title.as_str());
        let last = side.or(w.branch.as_deref()).unwrap_or_default();
        let named = [crumb(&chat.title, false, true), crumb(last, true, false)];
        d.scene.crumb.extend(named);
    } else if let Some(s) = model.selected {
        // Folded sections hide their windows, but the selected chat's breadcrumb stays visible
        // (UX `canvas-tiles-folded`: `clerse / <chat title> / main`).
        let root = crate::btw::root_of(model, s);
        if let Some(sec) = d
            .scene
            .sections
            .iter()
            .find(|sec| sec.tiled.as_ref().is_some_and(|t| t.chat == root))
        {
            d.scene.crumb.push(crumb(&sec.label, false, true));
            d.scene.crumb.push(crumb("main", true, false));
        } else {
            d.scene.crumb[0].current = true;
        }
    } else {
        d.scene.crumb[0].current = true;
    }
    d
}

/// Chat `chat` was closed (`chat.canvas`).
fn closed(model: &Model, index: &IdMap<NodeId, usize>, chat: NodeId) -> bool {
    (index.get(&chat)).is_some_and(|&i| model.nodes[i].content.off_canvas)
}

/// The chat in whose section the windows of chat `chat` stand: its own, but a branch `/clear` cut
/// loose stays where it was while that chat is on the canvas. Only the place: what is sent, the
/// mode, the title and the lists go by the chat itself (`chat_of`, `Model::root_of`).
fn section_of(model: &Model, index: &IdMap<NodeId, usize>, chat: NodeId) -> NodeId {
    let node = |id: NodeId| index.get(&id).map(|&i| &model.nodes[i]);
    match clerse_protocol::section_chat(node, chat) {
        at if closed(model, index, at) => chat,
        at => at,
    }
}

/// The chat of each card that a stored section has in one of its Views windows.
fn cards_stored(
    saved: Option<&clerse_protocol::CanvasLayout>,
) -> HashMap<clerse_protocol::ViewId, NodeId> {
    (saved.iter().flat_map(|l| &l.sections))
        .flat_map(|s| s.windows.iter().map(move |w| (s.root, w)))
        .flat_map(|(root, w)| w.cards.iter().map(move |c| (*c, root)))
        .collect()
}

/// The chat whose stored section has card `view` in one of its Views windows.
pub(crate) fn kept_in(
    saved: Option<&clerse_protocol::CanvasLayout>,
    view: clerse_protocol::ViewId,
) -> Option<NodeId> {
    let has = |s: &&SectionLayout| views_window::of_card(s, view).is_some();
    saved?.sections.iter().find(has).map(|s| s.root)
}

/// The layout chat `root`'s section starts from: the one the pointer holds, else the stored one,
/// else the place a canvas saved before there were sections gave the chat's window.
fn stored_section(model: &Model, ui: &UiState, root: NodeId) -> Option<SectionLayout> {
    let saved = model.layout.as_ref();
    let held = ui.section_hold.as_ref().filter(|s| s.root == root);
    let stored = || match root {
        NO_CHAT => ui.new_chat_boxes.get(&model.project?),
        _ => saved?.sections.iter().find(|s| s.root == root),
    };
    if let Some(s) = held.or_else(stored) {
        return Some(s.clone());
    }
    let p = (saved?.windows.iter()).find(|p| p.kind == WindowKind::Chat && p.id == root)?;
    let size = if p.w > 0. && p.h > 0. {
        (p.w as f32, p.h as f32)
    } else {
        ui.new_chat_size()
    };
    let at = (p.x - section::PAD, p.y - section::HEAD);
    Some(Home::new(size, false).layout(root, at))
}

/// What the chat of window `main` and its branches are doing, for its section's dot.
fn section_state(main: &Win, branches: &[Win]) -> clerse_theme::components::SectionState {
    use clerse_theme::components::SectionState as S;
    let any =
        |f: fn(&TabStatus) -> bool| std::iter::once(main).chain(branches).any(|w| f(&w.status));
    if any(|s| *s == TabStatus::Waiting) {
        S::Waiting
    } else if any(TabStatus::live) {
        S::Working
    } else if any(|s| *s != TabStatus::None) {
        S::Done
    } else {
        S::Idle
    }
}

/// The first item of window `win` that shows `node`.
fn first_item(d: &Derived, win: WinId, node: NodeId) -> Option<usize> {
    d.node_of_item
        .iter()
        .filter(|(k, v)| **v == node && k.0 == win)
        .map(|(k, _)| k.1)
        .min()
}

/// The item of window `win` the margin icons of reply `node` hang beside: its first piece of text.
fn icons_item(d: &Derived, win: WinId, node: NodeId) -> Option<usize> {
    let w = d.scene.windows.iter().find(|w| w.id == win)?;
    let Body::Thread { items, .. } = &w.body else {
        return None;
    };
    (items.iter().enumerate())
        .filter(|(_, it)| matches!(it, Item::Assistant { .. }))
        .map(|(i, _)| i)
        .find(|&i| d.node_of_item.get(&(win, i)) == Some(&node))
}

/// The last item of window `win`.
fn last_item(d: &Derived, win: WinId) -> Option<usize> {
    d.node_of_item
        .keys()
        .filter(|k| k.0 == win)
        .map(|k| k.1)
        .max()
}

/// Every attempt of the message whose first attempt is `first` (ADR 0024), oldest first. Just
/// `[first]` when it was never retried.
pub(crate) fn attempts_of(nodes: &[Node], first: NodeId) -> Vec<NodeId> {
    let index: IdMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let groups = AttemptGroups::new(nodes, &index);
    match groups.members(first) {
        [] => vec![first],
        m => m.iter().map(|&i| nodes[i].id).collect(),
    }
}

mod ask;
mod attachment;
mod attempts;
#[cfg(test)]
mod compacted_tests;
mod context;
mod docked;
mod folder;
mod format;
mod items;
mod kept;
mod lacks;
mod limit;
#[cfg(test)]
mod moved_tests;
mod parse_cache;
mod quiet;
mod shells;
mod sides;
mod tested;
mod tool_rows;
mod windows;
pub(crate) use ask::*;
pub(crate) use attachment::*;
use attempts::AttemptGroups;
pub use attempts::FLIP_REFUSED;
pub use context::{LINKED_ROW, context_data};
pub(crate) use docked::Stretch;
pub(crate) use docked::branch_name;
pub use docked::{Dock, can_dock, pull_out};
pub(crate) use folder::folder_card;
pub use format::*;
pub(crate) use items::*;
pub use items::{CUT_TIP, branch_point};
#[cfg(test)]
pub(crate) use kept::assert_whole;
use kept::{Clock, Made};
pub use kept::{Scope, Windows};
pub use lacks::{Lack, lacks, not_with};
use parse_cache::{parsed, sweep_parsed, written_by_you};
pub use shells::command_line;
pub(crate) use shells::{run_time, shell_ran, shell_word};
pub use sides::Sides;
pub(crate) use sides::agent_text;
use tested::{sweep_test_counts, test_counts};
pub(crate) use tool_rows::*;
pub use windows::KeptThreads;
pub(crate) use windows::written;
pub(crate) use windows::*;

#[cfg(test)]
mod abroad_tests;
