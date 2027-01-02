//! The live `Model` as a `Scene`. Pure: no gpui.
//!
//! A thread is a chain of nodes from a head to a leaf, one window each, keyed by its head id (a
//! message's first attempt), so window ids survive re-derivation. Of the attempts at one message
//! (`content.resend_of`, ADR 0024) the chain goes through the one that stands; the replaced ones
//! are not drawn.

use crate::state::{IdMap, IdSet};
use std::collections::{BTreeSet, HashMap, HashSet};

use clerse_protocol::{
    AgentStatus, Author, Card, CardKind, Driver, EndReason, FIRST_ACCOUNT, FileChange, FilePatch,
    Node, NodeId, NodeStatus, PermissionOutcome, PermissionRequest, PlanTask, ProjectId, Role,
    RuleSource, SectionLayout, SectionTile, TaskStatus, ToolCall, ToolKind, ToolStop,
};
use serde_json::Value;

use clerse_theme::tokens::{FOLD_STRIP, TILE_TAB};

use crate::canvas::scene::*;
use crate::canvas::section::{self, Drawn, Home, Open};
use crate::canvas::{layout, views_window};
use crate::chat::agents::is_helper;
use crate::chat::pane;
use crate::chat::remote::Remote;
use crate::chat::side::side_win;
use crate::markdown;
use crate::state::side_windows::SideKind;
use crate::state::{
    FolderWait, LEAVE_EMPTY, Left, Mode, Model, chosen, is_question, is_task_tool, leaves_question,
    questions, questions_in,
};
use crate::terminal_text::shown;
use crate::viewer;

type ChatRow = (NodeId, Option<usize>, Vec<usize>);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiState {
    pub folded_chats: BTreeSet<NodeId>,
    pub minimap: bool,
    pub focus: bool,
    pub zoom_percent: u32,
    pub context_tokens: HashMap<NodeId, u64>,
    pub tools_min: bool,
    pub plan_hidden: BTreeSet<NodeId>,
    pub asks_open: BTreeSet<String>,
    pub commands_open: HashMap<(NodeId, usize), BTreeSet<usize>>,
    pub win_size: HashMap<WinId, (f32, f32)>,
    pub new_chat_boxes: HashMap<ProjectId, SectionLayout>,
    pub section_hold: Option<SectionLayout>,
    pub view: (f32, f32),
    pub slid: crate::canvas::section::Slid,
    pub peeked: Vec<(NodeId, clerse_protocol::ViewsWindowId)>,
    pub view_sel: Option<clerse_protocol::ViewId>,
    pub new_chat_size: Option<(f32, f32)>,
    pub homes: HashMap<NodeId, Home>,
    pub laid: HashMap<NodeId, SectionLayout>,
    pub image_cache: viewer::ImageCache,
    pub card_bodies: viewer::Bodies,
    pub windows: Windows,
    pub reply_show_orig: BTreeSet<NodeId>,
    pub formulas_as_written: BTreeSet<(NodeId, String)>,
    pub reply_editing: Option<NodeId>,
    pub context_open: Option<WinId>,
    pub lit: Option<Lit>,
    pub keys_in: Option<Card>,
    pub view_owners: HashMap<clerse_protocol::ViewId, ViewOwner>,
    pub card_max: Option<clerse_protocol::ViewId>,
    pub dock_pick: HashMap<NodeId, NodeId>,
    pub unsent: HashMap<NodeId, String>,
    pub sides: crate::state::side_windows::SideWindows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lit {
    pub on: LitOn,
    pub over: Option<WinId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LitOn {
    Views(NodeId, clerse_protocol::ViewsWindowId),
    Side(crate::state::side_windows::SideKey),
    Card(clerse_protocol::ViewId),
}

impl UiState {
    fn lit_over(&self, selected: Option<WinId>) -> Option<LitOn> {
        self.lit.filter(|l| l.over == selected).map(|l| l.on)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewOwner {
    pub chat: NodeId,
    pub chat_name: String,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChatIs {
    Open,
    Closed,
    Deleted,
}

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
    pub fn new_chat_size(&self) -> (f32, f32) {
        self.new_chat_size.unwrap_or(layout::NEW_CHAT)
    }

    pub fn renumber(&mut self, from: NodeId, to: NodeId) {
        if let Some(home) = self.homes.remove(&from) {
            self.homes.insert(to, home);
        }
        if let Some(size) = self.win_size.remove(&(from as WinId)) {
            self.win_size.insert(to as WinId, size);
        }
        if let Some(pick) = self.dock_pick.remove(&from) {
            self.dock_pick.insert(to, pick);
        }
        if self.folded_chats.remove(&from) {
            self.folded_chats.insert(to);
        }
        let laid = std::mem::take(&mut self.laid).into_values();
        self.laid = laid
            .map(|mut s| {
                crate::state::wipe::renumber_section(&mut s, from, to);
                (s.root, s)
            })
            .collect();
    }

    pub fn keep_homes(&mut self, d: &Derived) {
        for s in d.sections.iter().filter(|s| s.layout.root != NO_CHAT) {
            self.homes.entry(s.layout.root).or_insert(s.home);
        }
    }

    pub fn keep_laid(&mut self, model: &Model, d: &Derived) {
        let stored = |root| {
            (model.layout.as_ref()).is_some_and(|l| l.sections.iter().any(|s| s.root == root))
        };
        for s in d.sections.iter().map(|s| &s.layout) {
            if s.root == NO_CHAT || stored(s.root) {
                self.laid.remove(&s.root);
            } else {
                self.laid.entry(s.root).or_insert_with(|| s.clone());
            }
        }
    }

    pub fn changed_since_laid(&self, drawn: &[Drawn]) -> Vec<SectionLayout> {
        let changed = |now: &&SectionLayout| {
            self.laid.get(&now.root).is_some_and(|was| {
                let there = SectionLayout {
                    x: now.x,
                    y: now.y,
                    ..was.clone()
                };
                there != **now
            })
        };
        (drawn.iter().map(|s| &s.layout))
            .filter(changed)
            .cloned()
            .collect()
    }

    pub fn retain_nodes(&mut self, model: &Model) {
        let live: IdSet<NodeId> = model.nodes.iter().map(|n| n.id).collect();
        self.homes.retain(|id, _| live.contains(id));
        self.laid.retain(|id, _| live.contains(id));
        self.context_tokens.retain(|id, _| live.contains(id));
        self.folded_chats.retain(|id| live.contains(id));
        self.plan_hidden.retain(|id| live.contains(id));
        self.dock_pick.retain(|id, _| live.contains(id));
        self.unsent.retain(|id, _| live.contains(id));
        self.reply_show_orig.retain(|id| live.contains(id));
        (self.formulas_as_written).retain(|(id, _)| live.contains(id));
        self.sides.retain_owners(|id| live.contains(&id));
        (self.commands_open).retain(|(id, _), _| model.message(*id).is_some());
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TitleKey {
    Chat(NodeId),
    Branch(NodeId),
    Step(clerse_protocol::ViewId),
    ViewsWindow(NodeId, clerse_protocol::ViewsWindowId),
    Card(clerse_protocol::ViewId),
}

pub fn tab_name(head: &Node) -> Option<&String> {
    (head.content.title.as_ref()).filter(|_| head.content.tab_named)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonWindow {
    pub tip: NodeId,
    pub head: NodeId,
    pub line: WinId,
    pub own_head: NodeId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub scene: Scene,
    pub node_of_item: IdMap<(WinId, usize), NodeId>,
    pub win_of_node: IdMap<NodeId, WinId>,
    pub cursor: Option<(WinId, usize)>,
    pub request_of_item: HashMap<(WinId, usize), String>,
    pub helper_cards: std::collections::HashSet<(WinId, usize)>,
    pub title_key: HashMap<WinId, TitleKey>,
    pub daemon_window: HashMap<WinId, DaemonWindow>,
    pub hidden: std::collections::HashSet<NodeId>,
    pub sections: Vec<Drawn>,
    pub view_owners: HashMap<clerse_protocol::ViewId, ViewOwner>,
    pub section_of_copy_card: HashMap<clerse_protocol::ViewId, NodeId>,
    pub docks: Vec<Dock>,
    pub counters_of: HashMap<(WinId, usize), Vec<NodeId>>,
    pub in_place: HashMap<NodeId, NodeId>,
    pub folded: IdMap<NodeId, WinId>,
    pub sides: Sides,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Work {
    pub derives: usize,
    pub windows: usize,
    pub rows: usize,
    pub read: usize,
    pub parsed: usize,
    pub searched_for_address: usize,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static WORK: std::cell::Cell<Work> = Default::default();
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn worked(f: impl FnOnce(&mut Work)) {
    let mut w = WORK.get();
    f(&mut w);
    WORK.set(w);
}

pub const EMPTY_WIN: WinId = 0;
pub const NO_CHAT: NodeId = 0;

const CONTEXT_MAX: f64 = 200_000.;

pub fn derive(model: &Model, ui: &UiState, now_ms: i64) -> Derived {
    derive_changed(model, ui, now_ms, &Scope::All)
}

pub fn derive_changed(model: &Model, ui: &UiState, now_ms: i64, scope: &Scope) -> Derived {
    let d = derive_scene(model, ui, now_ms, scope);
    ui.image_cache.sweep();
    ui.card_bodies.sweep();
    if *scope == Scope::All {
        sweep_parsed();
        sweep_test_counts();
        sweep_command_lines();
    }
    d
}

fn remote(model: &Model, daemon: Option<&DaemonWindow>, win: WinId) -> Remote {
    let head = daemon.map(|w| w.head);
    Remote {
        look: (head.and_then(|h| model.remote_control(h))).map(crate::chat::remote::look),
        open: model.remote_popup() == Some(win as NodeId),
        waits: head.is_some_and(|h| model.remote_switching(h)),
    }
}

fn derive_scene(model: &Model, ui: &UiState, now_ms: i64, scope: &Scope) -> Derived {
    #[cfg(any(test, feature = "test-support"))]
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
            inbox: model.waiting_count() as u32,
            numbers: vec![],
            minimap: ui.minimap,
            sample_data: false,
            focus: false,
            expanded: None,
        },
        node_of_item: IdMap::default(),
        win_of_node: IdMap::default(),
        cursor: None,
        request_of_item: HashMap::new(),
        helper_cards: Default::default(),
        title_key: HashMap::new(),
        daemon_window: HashMap::new(),
        hidden: Default::default(),
        sections: vec![],
        view_owners: HashMap::new(),
        section_of_copy_card: HashMap::new(),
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
    let mut chat_of: IdMap<NodeId, NodeId> = IdMap::default();
    for t in map.list.iter().chain(closed_threads) {
        let chat = (t.from.and_then(|p| chat_of.get(&p).copied())).unwrap_or(t.head);
        for &i in &t.nodes {
            chat_of.insert(model.nodes[i].id, chat);
        }
    }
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
    let docks = docked::docks(&model.nodes, &index, map);
    let owner_of: HashMap<NodeId, NodeId> = docks.iter().map(|k| (k.head, k.owner)).collect();
    for k in &docks {
        let mut host = k.owner;
        while let Some(&o) = owner_of.get(&host) {
            host = o;
        }
        for t in map.list.iter().filter(|t| t.head == k.head) {
            for &i in &t.nodes {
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
    let mut lines: HashMap<NodeId, Vec<Stretch>> = HashMap::new();
    for t in map.list.iter().filter(|t| !owner_of.contains_key(&t.head)) {
        let seen = |t: &Thread| seen_and_cleared(model, &index, t);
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

    let section_of = |chat: NodeId| section_of(model, &index, chat);
    let (heads, others): (Vec<_>, Vec<_>) = (threads.iter().enumerate())
        .filter(|(_, t)| !owner_of.contains_key(&t.head))
        .map(|(ti, t)| (ti, t.head, section_of(chat_of[&t.head])))
        .partition(|(_, head, chat)| head == chat);
    let mut chats: Vec<ChatRow> = (heads.into_iter())
        .map(|(ti, chat, _)| (chat, Some(ti), vec![]))
        .collect();
    for (ti, _, chat) in others {
        if let Some(c) = chats.iter_mut().find(|c| c.0 == chat) {
            c.2.push(ti);
        }
    }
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
    let views: Vec<(&clerse_protocol::View, usize)> = (model.views.iter())
        .filter(|v| viewer::drawn(v))
        .filter_map(|v| {
            let chat = owner(v)?;
            Some((v, chats.iter().position(|c| c.0 == chat)?))
        })
        .collect();

    let mut resting: HashMap<NodeId, Vec<clerse_protocol::ViewId>> = HashMap::new();
    for v in model.views.iter().filter(|v| viewer::resting(v)) {
        if let Some(chat) = owner(v) {
            resting.entry(chat).or_default().push(v.id);
        }
    }

    d.section_of_copy_card = (model.cards_of_copies())
        .filter_map(|(_, v)| Some((v.id, owner(v)?)))
        .collect();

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

    if empty {
        chats.push((NO_CHAT, None, vec![]));
    }
    let touched = match scope {
        Scope::All => None,
        Scope::Chats(nodes) => {
            let chats = nodes.iter().filter_map(|n| chat_of.get(n));
            Some(chats.map(|&c| section_of(c)).collect())
        }
    };
    let mut making = ui.windows.making(&ctx, touched);
    let mut chat_w: Vec<(Win, Vec<Win>)> = chats
        .iter()
        .enumerate()
        .map(|(ci, (chat, main, branches))| {
            let mut win = |ti: Option<usize>| {
                let mut w = making.window(&ctx, &mut d, ti.map(|ti| threads[ti].head), *chat);
                w.section = Some(layout::chat_section(ci));
                w
            };
            let mut m = win(*main);
            m.folded = ui.folded_chats.contains(&(m.id as NodeId));
            (m, branches.iter().map(|&ti| win(Some(ti))).collect())
        })
        .collect();
    making.done();

    let windows = (chats.iter()).flat_map(|(_, main, branches)| main.iter().chain(branches));
    let roots: BTreeSet<NodeId> = windows.map(|&ti| chat_of[&threads[ti].head]).collect();
    d.sides = sides::lists(&ctx, roots.into_iter());
    for w in (chat_w.iter_mut()).flat_map(|(m, b)| std::iter::once(m).chain(b)) {
        sides::show_on(&ctx, &d.sides, w);
        w.remote = Some(remote(model, d.daemon_window.get(&w.id), w.id));
    }
    let open_sides: Vec<_> = (sides::open(ui, &d.sides).into_iter())
        .filter_map(|s| Some((section_of(*chat_of.get(&s.0.owner)?), s)))
        .collect();

    let branch_name_of: HashMap<WinId, String> = (threads.iter())
        .filter(|t| t.head != section_of(chat_of[&t.head]))
        .map(|t| (t.head as WinId, branch_label(&ctx, t)))
        .collect();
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
            None if standing.contains(&v.id) => (closed_threads.iter())
                .find(|t| t.nodes.iter().any(|&i| model.nodes[i].id == shown_as(node)))
                .filter(|t| t.head != chat)
                .map(|t| branch_label(&ctx, t)),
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
    let mut view_rect: Vec<Option<(Rect, Option<SectionId>)>> = vec![None; views.len()];
    let mut chat_of: HashMap<WinId, NodeId> = (chats.iter().zip(&chat_w))
        .flat_map(|((root, ..), (main, branches))| {
            (std::iter::once(main).chain(branches)).map(|w| (w.id, *root))
        })
        .chain((views.iter()).map(|(v, ci)| (viewer::view_win(v.id), chats[*ci].0)))
        .chain((open_sides.iter()).map(|(chat, (k, w))| (side_win(k.kind, w.shown), *chat)))
        .collect();
    let placed_chats = model.has_places();
    let mut top = layout::FLOW_Y;
    let mut standing_in = vec![];
    for (ci, (root, _, branches)) in chats.iter().enumerate() {
        let own: Vec<usize> = (0..views.len()).filter(|&i| views[i].1 == ci).collect();
        let flow = (layout::FLOW_X, top);
        let id = layout::chat_section(ci);
        let mut free: Vec<(usize, Rect)> = vec![];
        let mut tiled: Vec<usize> = vec![];
        for &i in &own {
            match views[i].0.place {
                Some(p) => free.push((i, viewer::place::rect_of(p))),
                None => tiled.push(i),
            }
        }
        let mut open_branches: Vec<NodeId> = branches.iter().map(|&ti| threads[ti].head).collect();
        open_branches.sort_unstable();
        let ids = tiled.iter().map(|&i| Card::View(views[i].0.id)).collect();
        let mut open = Open {
            branches: open_branches,
            agents: (open_sides.iter())
                .filter(|(chat, _)| chat == root)
                .map(|(_, (k, _))| k.tile())
                .collect(),
            views: ids,
            resting: (resting.remove(root).unwrap_or_default().into_iter())
                .map(Card::View)
                .collect(),
        };
        let home = (ui.homes.get(root).copied())
            .unwrap_or_else(|| Home::new(ui.new_chat_size(), !open.views.is_empty()));
        let at = (f64::from(flow.0), f64::from(flow.1));
        let stored = stored_section(model, ui, *root);
        let flows = stored.is_none() && !placed_chats;
        let mut base = stored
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
        open.views.extend(windows::terminals_in(model, &base));
        let mut layout = section::settle(&base, &home, &open);
        if flows {
            let saved = model.layout.iter().flat_map(|l| &l.sections);
            let others: Vec<_> = saved
                .filter(|s| chat_of.contains_key(&(s.root as WinId)))
                .collect();
            section::go_below(&mut layout, &others);
            top = layout.y as f32;
        }
        top = section::top_under(top + layout.h as f32) as f32;
        let drawn = Drawn {
            id,
            layout,
            home,
            open,
            views: own
                .iter()
                .map(|&i| viewer::view_win(views[i].0.id))
                .collect(),
            flows,
            way: None,
        };
        standing_in.push((drawn, free, tiled));
    }
    if placed_chats {
        let sections = standing_in.iter_mut().map(|(s, free, _)| (s, &free[..]));
        stand_chats(model, ui, sections.collect());
    }

    let rows = chats.iter().zip(chat_w).zip(standing_in);
    for (((root, ..), (main, bw)), (drawn, free, tiled)) in rows {
        let id = drawn.id;
        let solved = section::solve(&ui.slid.drawn(&drawn).layout);
        let mut views_wins = views_window::drawn(&drawn.layout, &drawn.open, &solved);
        let sel = match ui.lit_over(selected_win) {
            Some(LitOn::Views(chat, id)) if chat == *root => {
                Some(views_window::top(&drawn.layout, &drawn.open, id))
            }
            _ => None,
        };
        let has_keys = ui.keys_in.map(viewer::card_win);
        for w in &mut views_wins {
            w.sel = match w.kind {
                CardKind::View => Some(w.id) == sel && has_keys.is_none(),
                CardKind::Terminal => has_keys.is_some_and(|id| w.cards.contains(&id)),
            };
            d.scene.views_lit |= w.sel;
            for tab in w.tabs.iter_mut().filter(|t| t.id != w.id) {
                tab.running = views_window::find(&drawn.layout, tab.id)
                    .is_some_and(|w| windows::is_busy(model, w));
            }
        }
        let mut symbols = views_window::symbols(&drawn.layout, &drawn.open);
        for m in &mut symbols {
            m.running =
                views_window::find(&drawn.layout, m.id).is_some_and(|w| windows::is_busy(model, w));
        }
        let max = (ui.card_max).and_then(|m| {
            let (id, _) = solved
                .cards
                .iter()
                .find(|(_, c)| c.rect(Card::View(m)).is_some())?;
            let frame = views_wins.iter().find(|w| w.id == *id)?.frame;
            Some((m, *id, viewer::panel::room(frame)))
        });
        for &i in &tiled {
            let v = views[i].0.id;
            let home = solved
                .cards
                .iter()
                .find(|(_, c)| c.rect(Card::View(v)).is_some());
            view_rect[i] = match (max, home) {
                (Some((m, _, room)), _) if m == v => Some(room),
                (Some((_, w, _)), Some((id, _))) if w == *id => None,
                (_, home) => home.and_then(|(_, c)| c.rect(Card::View(v))),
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
        if main.folded {
            let hidden = chat.h - (TILE_TAB + FOLD_STRIP);
            chat.h -= hidden;
            if solved.tiles.is_empty() {
                frame.h -= hidden;
            }
        }
        d.scene.sections.push(Section {
            id,
            label: main.title.clone().into(),
            count: None,
            rect: frame,
            tiled: Some(Tiled {
                chat: *root,
                state: section_state(&main, &bw),
                pinned: model.pinned(*root),
                gutters: solved.gutters.clone(),
                views: views_wins,
                symbols,
            }),
        });
        for (i, r) in free {
            let r = drawn
                .way
                .map_or(r, |(dx, dy)| r.moved((dx as f32, dy as f32)));
            view_rect[i] = Some((r, None));
        }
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
        for (card, r) in solved.cards.iter().flat_map(|(_, c)| &c.cards) {
            if let Some(mut w) = windows::terminal_window(model, *card, *r) {
                w.section = Some(id);
                chat_of.insert(w.id, *root);
                d.scene.windows.push(w);
            }
        }
        d.sections.push(drawn);
    }

    if let Some(LitOn::Card(id)) = ui.lit_over(selected_win) {
        d.scene.views_lit |= (model.views.iter()).any(|v| v.id == id && viewer::drawn(v));
    }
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
            w.is_some_and(|w| (w.cards.iter().filter_map(|c| c.view())).any(|v| own.contains(&v)))
        };
        for tab in s.views.iter_mut().flat_map(|v| &mut v.tabs) {
            tab.own = holds(tab.id);
        }
        for m in &mut s.symbols {
            m.own = holds(m.id);
        }
    }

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
        if matches!(w.body, Body::Progress { .. }) {
            d.title_key.insert(id, TitleKey::Step(v.id));
        } else {
            d.title_key.insert(id, TitleKey::Card(v.id));
        }
        let linked = v.linked_id.and_then(|n| d.win_of_node.get(&n).copied());
        let made_by = viewer::tool_of(model, &v.item);
        if let Some(lw) = linked {
            let from = made_by
                .and_then(|(n, tool)| row_of_call(&d, lw, n.id, tool))
                .or_else(|| words_item(&d, lw, made_by?.0.id))
                .or_else(|| first_item(&d, lw, shown_as(v.node_id?)))
                .or_else(|| last_item(&d, lw));
            if let Some(from_item) = from {
                d.scene.links.push(Link {
                    kind: LinkKind::ViewLinked,
                    from_win: lw,
                    from_item,
                    from_attachment: None,
                    to_win: id,
                });
            }
        }
        if let Some((n, tool)) = made_by
            && let Some(chat) = (d.win_of_node.get(&n.id).copied())
                .or_else(|| Some(side_win(SideKind::Agents, n.content.agent_id?)))
            && let Some(from_item) = reply_item(&d, chat, n.id)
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
                for i in n.content.diff_of(tool) {
                    if let Some(a) = attachments.get_mut(slot(i)) {
                        a.opens = Some(id);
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

    for w in &mut d.scene.windows {
        if let Some(&(cw, ch)) = ui.win_size.get(&w.id) {
            (w.rect.w, w.rect.h) = (cw, ch);
        }
    }

    items::mark_shared_edits(&mut d.scene.windows, &d.daemon_window);
    copies::show(model, &mut d);
    copy_cards::fill(model, &mut d);

    for t in threads.iter().filter(|t| !owner_of.contains_key(&t.head)) {
        let Some(parent) = t.from else {
            continue;
        };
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
    let order: HashMap<WinId, usize> = d
        .scene
        .windows
        .iter()
        .enumerate()
        .map(|(i, w)| (w.id, i))
        .collect();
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
        let root = crate::state::root_of(model, w.id as NodeId) as WinId;
        let chat = (d.scene.windows.iter())
            .find(|c| w.kind == WinKind::Thread && c.kind == WinKind::Thread && c.id == root)
            .unwrap_or(w);
        let side = (d.scene.windows.iter())
            .find(|w| w.side.head.as_ref().is_some_and(|h| h.lit))
            .map(|w| w.title.as_str());
        let last = side.or(w.branch.as_deref()).unwrap_or_default();
        let named = [crumb(&chat.title, false, true), crumb(last, true, false)];
        d.scene.crumb.extend(named);
    } else if let Some(s) = model.selected {
        let root = crate::state::root_of(model, s);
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
    d.scene.numbers = numbers::numbers(model, &d.scene.sections);
    d
}

fn closed(model: &Model, index: &IdMap<NodeId, usize>, chat: NodeId) -> bool {
    (index.get(&chat)).is_some_and(|&i| model.nodes[i].content.off_canvas)
}

fn section_of(model: &Model, index: &IdMap<NodeId, usize>, chat: NodeId) -> NodeId {
    let node = |id: NodeId| index.get(&id).map(|&i| &model.nodes[i]);
    match clerse_protocol::section_chat(node, chat) {
        at if closed(model, index, at) => chat,
        at => at,
    }
}

fn cards_stored(
    saved: Option<&clerse_protocol::CanvasLayout>,
) -> HashMap<clerse_protocol::ViewId, NodeId> {
    (saved.iter().flat_map(|l| &l.sections))
        .flat_map(|s| s.windows.iter().map(move |w| (s.root, w)))
        .flat_map(|(root, w)| (w.cards.iter()).filter_map(move |c| Some((c.view()?, root))))
        .collect()
}

pub(crate) fn kept_in(
    saved: Option<&clerse_protocol::CanvasLayout>,
    view: clerse_protocol::ViewId,
) -> Option<NodeId> {
    let has = |s: &&SectionLayout| views_window::of_card(s, Card::View(view)).is_some();
    saved?.sections.iter().find(has).map(|s| s.root)
}

fn stored_section(model: &Model, ui: &UiState, root: NodeId) -> Option<SectionLayout> {
    let saved = model.layout.as_ref();
    let held = ui.section_hold.as_ref().filter(|s| s.root == root);
    let stored = || match root {
        NO_CHAT => ui.new_chat_boxes.get(&model.project?),
        _ => saved?.sections.iter().find(|s| s.root == root),
    };
    held.or_else(stored).cloned()
}

type Sections<'a> = Vec<(&'a mut Drawn, &'a [(usize, Rect)])>;

fn stand_chats(model: &Model, ui: &UiState, mut sections: Sections) {
    let standing = |(s, loose): &(&mut Drawn, &[(usize, Rect)])| {
        let corner = model.stored_corner(s.layout.root);
        let from_corner = (-corner.0 as f32, -corner.1 as f32);
        let (frame, chat) = (s.frame(), section::solve(&s.layout).chat);
        layout::Standing {
            place: model.place_of(s.layout.root),
            size: (frame.w, frame.h),
            chat_middle: (
                chat.x + chat.w / 2. - frame.x,
                chat.y + chat.h / 2. - frame.y,
            ),
            loose_from_corner: loose.iter().map(|(_, r)| r.moved(from_corner)).collect(),
        }
    };
    let all: Vec<layout::Standing> = sections.iter().map(standing).collect();
    for ((s, _), (x, y)) in sections
        .iter_mut()
        .zip(layout::stand_as_a_plus(&all, ui.view))
    {
        let root = s.layout.root;
        if ui.section_hold.as_ref().is_none_or(|h| h.root != root) {
            (s.layout.x, s.layout.y) = (x.into(), y.into());
        }
        let stored = model.stored_corner(root);
        s.way = Some((s.layout.x - stored.0, s.layout.y - stored.1));
    }
}

fn works_on(w: &Win) -> bool {
    w.side.helpers > 0
}

fn section_state(main: &Win, branches: &[Win]) -> clerse_theme::components::SectionState {
    use clerse_theme::components::SectionState as S;
    let any =
        |f: fn(&TabStatus) -> bool| std::iter::once(main).chain(branches).any(|w| f(&w.status));
    if any(|s| *s == TabStatus::Waiting) {
        S::Waiting
    } else if any(TabStatus::live) || works_on(main) || branches.iter().any(works_on) {
        S::Working
    } else if any(|s| *s != TabStatus::None) {
        S::Done
    } else {
        S::Idle
    }
}

fn first_item(d: &Derived, win: WinId, node: NodeId) -> Option<usize> {
    d.node_of_item
        .iter()
        .filter(|(k, v)| **v == node && k.0 == win)
        .map(|(k, _)| k.1)
        .min()
}

fn items_of_node(d: &Derived, win: WinId, node: NodeId) -> impl Iterator<Item = (usize, &Item)> {
    let w = d.scene.windows.iter().find(|w| w.id == win);
    let items = w.map_or(&[][..], |w| match &w.body {
        Body::Thread { items, .. } => items,
        _ => &[],
    });
    (items.iter().enumerate()).filter(move |&(i, _)| d.node_of_item.get(&(win, i)) == Some(&node))
}

fn row_of_call(d: &Derived, win: WinId, node: NodeId, tool: usize) -> Option<usize> {
    let shows = |it: &Item| match it {
        Item::Tool(r) => r.index == tool,
        Item::ToolGroup(g) => g.rows.iter().any(|r| r.index == tool),
        _ => false,
    };
    items_of_node(d, win, node)
        .find(|(_, it)| shows(it))
        .map(|(i, _)| i)
}

fn words_item(d: &Derived, win: WinId, node: NodeId) -> Option<usize> {
    items_of_node(d, win, node)
        .find(|(_, it)| matches!(it, Item::Assistant { blocks, .. } if !blocks.is_empty()))
        .map(|(i, _)| i)
}

fn reply_item(d: &Derived, win: WinId, node: NodeId) -> Option<usize> {
    items_of_node(d, win, node)
        .find(|(_, it)| matches!(it, Item::Assistant { .. }))
        .map(|(i, _)| i)
}

fn last_item(d: &Derived, win: WinId) -> Option<usize> {
    d.node_of_item
        .keys()
        .filter(|k| k.0 == win)
        .map(|k| k.1)
        .max()
}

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
mod cleared_tests;
pub mod command;
mod command_parts;
mod command_risks;
mod command_rows;
pub mod command_words;
#[cfg(test)]
mod compacted_tests;
mod context;
mod copies;
mod copy_cards;
pub(crate) use copies::branch_of;
mod docked;
mod folder;
mod format;
mod items;
mod kept;
mod lacks;
mod limit;
#[cfg(test)]
mod moved_tests;
mod numbers;
mod parse_cache;
mod quiet;
mod repos;
mod shells;
mod sides;
mod tested;
mod tool_rows;
mod windows;
pub use ask::*;
pub use attachment::*;
use attempts::AttemptGroups;
pub use attempts::FLIP_REFUSED;
pub use command_parts::question_about;
use command_rows::{asked_command, command_row, sweep_command_lines};
pub use context::context_data;
pub use docked::Stretch;
pub use docked::branch_name;
pub use docked::{Dock, can_dock, pull_out};
pub(crate) use folder::folder_title;
pub use folder::{FOLDERS_LINE, folder_card};
pub use format::*;
pub use items::*;
pub use items::{CUT_TIP, branch_point};
#[cfg(any(test, feature = "test-support"))]
pub use kept::assert_whole;
use kept::{Clock, Made};
pub use kept::{Scope, Windows};
pub use lacks::{Lack, lacks, not_with};
use parse_cache::{parsed, sweep_parsed, written_by_you};
use repos::RanIn;
pub use repos::gone_words;
pub use shells::command_line;
pub use shells::{run_time, tool_run_time};
pub(crate) use shells::{shell_ran, shell_word};
pub use sides::Sides;
pub use sides::agent_text;
use tested::{sweep_test_counts, test_counts};
pub use tool_rows::*;
pub use windows::written;
pub(crate) use windows::*;
pub use windows::{KeptThreads, terminal_name};

#[cfg(test)]
mod abroad_tests;
