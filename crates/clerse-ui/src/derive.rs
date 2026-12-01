//! The live `Model` as a `Scene` (SPEC §7.7 is the spec). Pure: no gpui.
//!
//! A thread is a chain of nodes from a head to a leaf. Heads: every root, every fork head (made
//! with `f`), and any child that is neither a fork head nor its parent's continuation.
//! A chain continues through the lowest-id child that is not a fork head, except that a retry or
//! edit-and-resend (`content.resend_of`) replaces the message it re-asks: the newest attempt
//! continues the chain and the replaced ones become branches. One window per thread,
//! keyed by its head id, so window ids survive re-derivation.

use std::collections::{BTreeSet, HashMap};

use clerse_protocol::{
    Author, EndReason, Node, NodeId, NodeStatus, PermissionOutcome, PermissionRequest, PlanTask,
    Role, TaskStatus, ToolCall,
};
use serde_json::Value;

use clerse_theme::tokens::{FOLD_BASE, FOLD_TAB};

use crate::layout;
use crate::markdown;
use crate::scene::*;
use crate::state::{Mode, Model, is_question, is_task_tool, questions};
use crate::viewer;

/// One canvas row: the chat's root, its root thread, and (branch thread, parent branch index) pairs.
type ChatRow = (NodeId, Option<usize>, Vec<(usize, Option<usize>)>);

/// UI-only state that shapes the scene but is not in the daemon.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiState {
    /// Nodes that start a new thread window (made with `f`).
    pub fork_heads: BTreeSet<NodeId>,
    /// Thread heads folded to their tab.
    pub parked: BTreeSet<NodeId>,
    /// Local files pinned as read-only viewer windows (`shift-p`): path and its lines as read.
    pub pinned_files: Vec<PinnedFile>,
    pub minimap: bool,
    pub focus: bool,
    pub zoom_percent: u32,
    /// Last known usage per thread head, from live `result` events.
    pub context_tokens: HashMap<NodeId, u64>,
    /// Summary lines opened with a click: (assistant node, index of its first tool use).
    pub tools_open: BTreeSet<(NodeId, usize)>,
    /// Every finished tool line in every chat folded to one chip per reply.
    pub tools_min: bool,
    /// Plan cards the user dismissed, by the reply that carries the list. ponytail: a newer list
    /// lives in a newer reply, so it shows again; per-chat memory if that annoys.
    pub plan_hidden: BTreeSet<NodeId>,
    /// Viewer windows (attachments, pinned files) the user dragged: top-left in canvas px, by
    /// window id. In memory only; Tidy and zoom reset clear it. Chats stay derived unless Tidy tiled them.
    pub win_pos: HashMap<WinId, (f32, f32)>,
    /// Sizes Tidy gave tiled windows (the chat too), by window id, beside `win_pos`.
    pub win_size: HashMap<WinId, (f32, f32)>,
    /// Pinned file windows minimised to tab + base (a View's state is the daemon's).
    pub win_min: BTreeSet<WinId>,
    /// The tab each View shows (index into its tabs; the first if unset or gone).
    pub view_tab: HashMap<clerse_protocol::ViewId, usize>,
    /// The selected View (clicked last), drawn with the lighter tab.
    pub view_sel: Option<clerse_protocol::ViewId>,
    /// Names the user gave renamable windows, by a key that outlives window ids (`TitleKey`).
    /// In memory only: the DAG holds no titles. Applied in `derive`, so every view shows them.
    pub titles: HashMap<TitleKey, String>,
}

/// What a renamed title belongs to: a branch (its head's window id) or a pinned file (its path).
/// Never a position, so closing others cannot move it. A View has no title of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TitleKey {
    /// A chat (root node id): its title lives in the daemon (`chat.update`), not in `titles`.
    Chat(NodeId),
    Branch(WinId),
    File(String),
    /// Not a title: the field of a View's progress tab that adds one of your own items.
    Step(clerse_protocol::ViewId),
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
            Ok(_) => String::from_utf8_lossy(&buf)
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

/// A scene plus the maps the views need to turn input back into model terms.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub scene: Scene,
    /// Which node each thread item shows.
    pub node_of_item: HashMap<(WinId, usize), NodeId>,
    pub win_of_node: HashMap<NodeId, WinId>,
    /// Where `Model.selected` is.
    pub cursor: Option<(WinId, usize)>,
    /// Permission card item → request_id.
    pub request_of_item: HashMap<(WinId, usize), String>,
    /// Renamable windows (chats, branches, pinned files) and the key their title is stored by.
    pub title_key: HashMap<WinId, TitleKey>,
}

/// Window of an empty project: a "New thread" whose composer sends the first prompt (the model
/// makes the root then). No node has id 0.
pub const EMPTY_WIN: WinId = 0;

/// Window id of an open attachment: tagged so it never equals a node id. Stable per tool call.
pub fn attachment_win(node: NodeId, tool: usize) -> WinId {
    (1 << 62) | ((node as u64) << 16) | tool as u64
}

/// Context meter scale.
const CONTEXT_MAX: f64 = 200_000.;

pub fn derive(model: &Model, ui: &UiState, now_ms: i64) -> Derived {
    let mut d = Derived {
        scene: Scene {
            crumb: vec![crumb("clerse", false, true)],
            sections: vec![],
            windows: vec![],
            links: vec![],
            selected: None,
            zoom_percent: ui.zoom_percent,
            inbox: model.permissions.len() as u32,
            minimap: ui.minimap,
            sample_data: false,
            focus: false,
        },
        node_of_item: HashMap::new(),
        win_of_node: HashMap::new(),
        cursor: None,
        request_of_item: HashMap::new(),
        title_key: HashMap::new(),
    };
    let Some(project) = model.current_project() else {
        return d;
    };
    d.scene.crumb = vec![crumb(&project.name, false, false)];

    let mut threads = threads(&model.nodes, &ui.fork_heads);
    let index: HashMap<NodeId, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    // The chat (root node) of every node. Tree order: a head's parent is in an earlier thread.
    let mut chat_of: HashMap<NodeId, NodeId> = HashMap::new();
    for t in &threads {
        let head = &model.nodes[t.nodes[0]];
        let chat = head
            .parent_id
            .and_then(|p| chat_of.get(&p).copied())
            .unwrap_or(head.id);
        for &i in &t.nodes {
            chat_of.insert(model.nodes[i].id, chat);
        }
    }
    // A closed chat (`chat.canvas`) is not drawn at all: no window, no line, no Viewer.
    let off = |id: &NodeId| {
        index
            .get(id)
            .is_some_and(|&i| model.nodes[i].content.off_canvas)
    };
    threads.retain(|t| !chat_of.get(&t.head).is_some_and(off));
    for t in &threads {
        for &i in &t.nodes {
            d.win_of_node.insert(model.nodes[i].id, t.head as WinId);
        }
    }

    // Which windows go where: one row per chat (its root thread), its branches under it.
    let mut parked = vec![];
    // Per chat: (root thread, branch threads with the branch index of their parent window).
    let mut chats: Vec<ChatRow> = vec![];
    for (ti, t) in threads.iter().enumerate() {
        let chat = chat_of[&t.head];
        if t.head == chat {
            chats.push((chat, None, vec![]));
        }
        if ui.parked.contains(&t.head) {
            parked.push(ti);
            continue;
        }
        let Some(c) = chats.iter_mut().find(|c| c.0 == chat) else {
            continue;
        };
        if t.head == chat {
            c.1 = Some(ti);
            continue;
        }
        // The parent window: a branch of this chat already placed, else the chat window.
        let parent_win = model.nodes[t.nodes[0]]
            .parent_id
            .and_then(|p| d.win_of_node.get(&p).copied());
        let parent =
            c.2.iter()
                .position(|&(bt, _)| Some(threads[bt].head as WinId) == parent_win);
        c.2.push((ti, parent));
    }
    // Daemon Views with a window, each in the row of its chat (the root of the node it was made
    // at); none while that chat is parked or its node is gone.
    let views: Vec<(&clerse_protocol::View, usize)> = model
        .views
        .iter()
        .filter(|v| viewer::drawn(v))
        .filter_map(|v| {
            let node = v.node_id?;
            let win = d.win_of_node.get(&node)?;
            if ui.parked.contains(&(*win as NodeId)) {
                return None;
            }
            let chat = chat_of.get(&node)?;
            Some((v, chats.iter().position(|c| c.0 == *chat)?))
        })
        .collect();

    let empty = threads.is_empty();
    let selected_win = model
        .selected
        .and_then(|s| d.win_of_node.get(&s).copied())
        .filter(|w| !ui.parked.contains(&(*w as NodeId)))
        .or(empty.then_some(EMPTY_WIN));
    d.scene.selected = selected_win;
    let ctx = Ctx {
        model,
        ui,
        now_ms,
        selected_win,
    };

    // Windows first (rects come from the layout, which needs the branch windows' heights).
    let empty_w = empty.then(|| thread_win(&ctx, &mut d, None, &[], ZERO));
    let parked_w: Vec<Win> = parked
        .iter()
        .map(|ti| {
            let t = &threads[*ti];
            let mut w = thread_win(&ctx, &mut d, Some(t.head), &t.nodes, ZERO);
            w.folded = true;
            w.body = Body::Empty;
            w.section = Some(layout::PARKED);
            w
        })
        .collect();
    // Parked windows show no items.
    d.node_of_item
        .retain(|(w, _), _| !ui.parked.contains(&(*w as NodeId)));
    d.request_of_item
        .retain(|(w, _), _| !ui.parked.contains(&(*w as NodeId)));
    // Per chat: its window (none while parked) and its branch windows.
    let chat_w: Vec<(Option<Win>, Vec<Win>)> = chats
        .iter()
        .enumerate()
        .map(|(ci, (_, main, branches))| {
            let mut win = |ti: usize| {
                let t = &threads[ti];
                let mut w = thread_win(&ctx, &mut d, Some(t.head), &t.nodes, ZERO);
                w.section = Some(layout::chat_section(ci));
                w
            };
            let m = main.map(&mut win);
            let b = branches.iter().map(|&(ti, _)| win(ti)).collect();
            (m, b)
        })
        .collect();

    let mut slots: Vec<Vec<usize>> = vec![vec![]; chats.len().max(1)];
    for (vi, (_, ci)) in views.iter().enumerate() {
        slots[*ci].push(vi);
    }
    let mut ins: Vec<layout::ChatIn> = chats
        .iter()
        .zip(&chat_w)
        .zip(&slots)
        .map(|(((_, _, branches), (m, bw)), vs)| layout::ChatIn {
            label: m
                .as_ref()
                .map_or_else(|| "Chat".into(), |w| w.title.clone()),
            branches: branches
                .iter()
                .zip(bw)
                .map(|(&(_, parent), w)| layout::BranchIn {
                    parent,
                    h: branch_height(w),
                })
                .collect(),
            // A View shows a side-by-side diff only when it is wide enough (V010 §4).
            viewers: vs
                .iter()
                .map(
                    |&vi| match views[vi].0.tabs.get(shown_tab(ui, views[vi].0)) {
                        Some(t) if t.kind == clerse_protocol::ViewKind::Diff => {
                            clerse_theme::tokens::DIFF_WIN_W
                        }
                        _ => layout::VIEW_W,
                    },
                )
                .collect(),
        })
        .collect();
    if empty {
        ins.push(layout::ChatIn {
            label: "New chat".into(),
            branches: vec![],
            viewers: vec![],
        });
    }
    let l = layout::workbench(parked.len(), &ins, ui.pinned_files.len());
    d.scene.sections = l.sections;
    // View rects by index into `views`.
    let mut viewer_rect: Vec<(Rect, Option<SectionId>)> = vec![(ZERO, None); views.len()];
    for (ci, (vs, out)) in slots.iter().zip(&l.chats).enumerate() {
        for (vi, r) in vs.iter().zip(&out.viewers) {
            viewer_rect[*vi] = (*r, Some(layout::chat_section(ci)));
        }
    }
    let placed = |mut w: Win, r: Rect| {
        w.rect = r;
        w
    };
    if let Some(w) = empty_w {
        d.scene.windows.push(placed(w, l.chats[0].main));
    }
    d.scene.windows.extend(
        parked_w
            .into_iter()
            .zip(&l.parked)
            .map(|(w, r)| placed(w, *r)),
    );
    for ((m, bw), out) in chat_w.into_iter().zip(&l.chats) {
        d.scene.windows.extend(m.map(|w| placed(w, out.main)));
        d.scene.windows.extend(
            bw.into_iter()
                .zip(&out.branches)
                .map(|(w, r)| placed(w, *r)),
        );
    }

    // View windows and their lines; mark the margin icons of their tools open.
    for ((v, _), &(rect, section)) in views.iter().zip(&viewer_rect) {
        let id = viewer::view_win(v.id);
        let mut w = view_window(model, ui, v, rect);
        w.section = section;
        // A shown progress tab takes new items through the rename field (`TitleKey::Step`).
        if matches!(w.body, Body::Progress { .. }) {
            d.title_key.insert(id, TitleKey::Step(v.id));
        }
        // Linked: one solid line from the chat or branch it feeds (from the message it was
        // made at when that is in the window, else the window's last item).
        let linked = v.linked_id.and_then(|n| d.win_of_node.get(&n).copied());
        if let Some(lw) = linked {
            let from_item = v
                .node_id
                .and_then(|n| first_item(&d, lw, n))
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
        for tab in &v.tabs {
            let Some((n, tool)) = viewer::tool_of(model, tab) else {
                continue;
            };
            let Some(&chat) = d.win_of_node.get(&n.id) else {
                continue;
            };
            let Some(from_item) = first_item(&d, chat, n.id) else {
                continue;
            };
            let slot = n.content.tools[..tool]
                .iter()
                .filter(|t| attach_kind(&t.name).is_some())
                .count();
            if let Some(src) = d.scene.windows.iter_mut().find(|w| w.id == chat)
                && let Body::Thread { items, .. } = &mut src.body
                && let Some(Item::Assistant { attachments, .. }) = items.get_mut(from_item)
                && let Some(a) = attachments.get_mut(slot)
            {
                a.opens = Some(id);
                a.active = true;
                if linked.is_none() {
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
        // A View with no tool of a drawn message (notes, images) hangs off the message it was
        // made at.
        if !d.scene.links.iter().any(|l| l.to_win == id)
            && let Some(node) = v.node_id
            && let Some(&chat) = d.win_of_node.get(&node)
            && let Some(from_item) = first_item(&d, chat, node)
        {
            d.scene.links.push(Link {
                kind: LinkKind::Attachment,
                from_win: chat,
                from_item,
                from_attachment: None,
                to_win: id,
            });
        }
        d.scene.windows.push(w);
    }
    // Pinned files follow the attachments in the same column; no chat link (they belong to none).
    for (i, (f, rect)) in ui.pinned_files.iter().zip(&l.pinned).enumerate() {
        let key = TitleKey::File(f.path.clone());
        d.title_key.insert(pinned_win(i), key.clone());
        d.scene.windows.push(Win {
            id: pinned_win(i),
            section: Some(layout::PINNED),
            kind: WinKind::File,
            title: ui
                .titles
                .get(&key)
                .cloned()
                .unwrap_or_else(|| file_name(&f.path)),
            meta: Some("pinned".into()),
            status: TabStatus::None,
            turn_time: None,
            folded: false,
            stack: None,
            dimmed: false,
            scroll_end: false,
            picked: false,
            linked: false,
            tabs: vec![],
            scale: 1.0,
            branch: None,
            rect: *rect,
            body: Body::Terminal {
                lines: f.lines.clone(),
                footer: Some(f.path.clone()),
            },
        });
    }

    // The workspace's saved placements (canvas.get), then this session's drags on top.
    if let Some(saved) = &model.layout {
        crate::placement::apply(saved, &mut d.scene.windows);
    }
    // User overrides of windows (the links below route from the final rects). Chats only ever get
    // one from Tidy's tiling; minimise is for Viewers.
    for w in &mut d.scene.windows {
        if let Some(&(x, y)) = ui.win_pos.get(&w.id) {
            (w.rect.x, w.rect.y) = (x, y);
        }
        if let Some(&(cw, ch)) = ui.win_size.get(&w.id) {
            (w.rect.w, w.rect.h) = (cw, ch);
        }
        if w.kind != WinKind::Thread && (w.folded || ui.win_min.contains(&w.id)) {
            w.folded = true;
            w.body = Body::Empty;
            w.rect.h = FOLD_TAB + FOLD_BASE;
        }
    }

    // Branch lines: from the item showing a thread's parent to the thread's window.
    for t in &threads {
        let parent = model.nodes[t.nodes[0]].parent_id;
        let Some(parent) = parent.filter(|p| index.contains_key(p)) else {
            continue;
        };
        let from_win = d.win_of_node[&parent];
        if ui.parked.contains(&t.head) || ui.parked.contains(&(from_win as NodeId)) {
            continue;
        }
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
    d.scene.focus = ui.focus && selected_win.is_some();
    if d.scene.focus {
        for w in &mut d.scene.windows {
            w.dimmed = Some(w.id) != selected_win;
        }
    }
    if let Some(w) = d.scene.windows.iter().find(|w| Some(w.id) == selected_win) {
        d.scene.crumb.push(crumb(&w.title, false, true));
        d.scene
            .crumb
            .push(crumb(w.branch.as_deref().unwrap_or_default(), true, false));
    } else {
        d.scene.crumb[0].current = true;
    }
    d
}

/// The first item of window `win` that shows `node`.
fn first_item(d: &Derived, win: WinId, node: NodeId) -> Option<usize> {
    d.node_of_item
        .iter()
        .filter(|(k, v)| **v == node && k.0 == win)
        .map(|(k, _)| k.1)
        .min()
}

/// The last item of window `win`.
fn last_item(d: &Derived, win: WinId) -> Option<usize> {
    d.node_of_item
        .keys()
        .filter(|k| k.0 == win)
        .map(|k| k.1)
        .max()
}

/// The tab View `v` shows (UI state; the first one by default).
fn shown_tab(ui: &UiState, v: &clerse_protocol::View) -> usize {
    ui.view_tab
        .get(&v.id)
        .copied()
        .filter(|&i| i < v.tabs.len())
        .unwrap_or(0)
}

/// View `v` as a window: the tab strip names its tabs, the body is the shown tab's. The window
/// tab says "View" and how many tabs it holds; a minimised View is folded (drawn as tab + base).
fn view_window(model: &Model, ui: &UiState, v: &clerse_protocol::View, rect: Rect) -> Win {
    let shown = shown_tab(ui, v);
    let (kind, _, mut body) = viewer::tab_window(model, &v.tabs[shown]);
    if v.tabs[shown].kind == clerse_protocol::ViewKind::Progress {
        body = viewer::progress_body(model, v, &v.tabs[shown]);
    }
    Win {
        id: viewer::view_win(v.id),
        section: None,
        kind,
        title: "View".into(),
        meta: Some(v.tabs.len().to_string()),
        status: TabStatus::None,
        turn_time: None,
        folded: v.state == clerse_protocol::ViewState::Minimised,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: ui.view_sel == Some(v.id),
        linked: v.linked_id.is_some(),
        scale: 1.0,
        branch: None,
        rect,
        body,
        tabs: v
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| WinTab {
                id: viewer::tab_id(v.id, i),
                title: t.title.clone(),
                active: i == shown,
            })
            .collect(),
    }
}

/// Branch window height: tab, its items (estimated, at least three lines) and its composer
/// (the full one when selected), within 220..420; longer threads scroll inside the window.
/// ponytail: a character-count estimate, not a text measurement; off by a line or two only
/// changes how much scrolls.
fn branch_height(w: &Win) -> f32 {
    // The selected tab (the tallest) plus the body's borders.
    const TAB: f32 = clerse_theme::tokens::TAB_SELECTED + 2.;
    const PAD: f32 = 27.; // list padding top and bottom
    const LINE: f32 = 18.;
    const CHARS_PER_LINE: usize = 70;
    const ITEM_GAP: f32 = 14.;
    const COMPOSER_FULL: f32 = 144.;
    const COMPOSER_COMPACT: f32 = 56.;
    let Body::Thread { items, composer } = &w.body else {
        return 220.;
    };
    let lines = |blocks: &[Block]| markdown::estimate_lines(blocks, CHARS_PER_LINE);
    let body: f32 = items
        .iter()
        .map(|it| {
            ITEM_GAP
                + match it {
                    Item::User(s) => lines(s) * LINE + 22.,
                    Item::Assistant { blocks, .. } => lines(blocks) * LINE,
                    Item::Tool(_) | Item::ToolsFolded(_) => 22.,
                    Item::ToolGroup(g) if g.open => 22. * (1 + g.rows.len()) as f32,
                    Item::ToolGroup(_) => 22.,
                    Item::Stopped(_)
                    | Item::Failed(_)
                    | Item::PlanNote { .. }
                    | Item::Description { .. } => 22.,
                    Item::Plan(p) => 30. + 22. * p.len() as f32,
                    Item::Permission(p) => {
                        170. + 20. * (p.preview.len() + (p.preview_more > 0) as usize) as f32
                    }
                }
        })
        .sum();
    let composer = match composer {
        Composer::Full { .. } => COMPOSER_FULL,
        _ => COMPOSER_COMPACT,
    };
    (TAB + PAD + body.max(3. * LINE) + composer).clamp(220., 420.)
}

struct Ctx<'a> {
    model: &'a Model,
    ui: &'a UiState,
    now_ms: i64,
    selected_win: Option<WinId>,
}

const ZERO: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 0.,
    h: 0.,
};

pub(crate) struct Thread {
    pub(crate) head: NodeId,
    /// Indices into `Model::nodes`, head first.
    pub(crate) nodes: Vec<usize>,
}

/// Threads in tree order (see below).
pub(crate) fn threads(nodes: &[Node], fork_heads: &BTreeSet<NodeId>) -> Vec<Thread> {
    let index: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    // A fork head, or a re-ask (`resend_of`) of one: it starts a thread of its own.
    let is_fork = |n: &Node| {
        let mut cur = n;
        loop {
            if fork_heads.contains(&cur.id) {
                return true;
            }
            match cur.content.resend_of.and_then(|r| index.get(&r)) {
                Some(&i) => cur = &nodes[i],
                None => return false,
            }
        }
    };
    // The lowest-id non-fork child of each node: its continuation.
    let mut next: HashMap<NodeId, usize> = HashMap::new();
    // Re-asks of a node (retry, edit-and-resend), by the node they re-ask.
    let mut resends: HashMap<NodeId, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let Some(p) = n.parent_id.filter(|p| index.contains_key(p)) else {
            continue;
        };
        if is_fork(n) {
            continue;
        }
        if let Some(r) = n.content.resend_of {
            resends.entry(r).or_default().push(i);
        }
        let e = next.entry(p).or_insert(i);
        if nodes[*e].id > n.id {
            *e = i;
        }
    }
    // The newest attempt takes the old one's place in the chain (ADR 0005). The replaced
    // attempts stay on the canvas as branches, not hidden: they ran tools.
    for e in next.values_mut() {
        while let Some(&j) = resends
            .get(&nodes[*e].id)
            .and_then(|v| v.iter().max_by_key(|&&j| nodes[j].id))
        {
            *e = j;
        }
    }
    // Heads that hang off each node (roots under None), lowest id first: `nodes` is preorder,
    // and preorder lists siblings by id.
    let mut forks: HashMap<Option<NodeId>, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let p = n.parent_id.filter(|p| index.contains_key(p));
        if p.is_none_or(|p| next.get(&p) != Some(&i)) {
            forks.entry(p).or_default().push(i);
        }
    }
    // Thread-level preorder: a thread, then the threads forked from its chain, top to bottom.
    // (Node preorder would list a fork off an early message after the whole rest of the chain.)
    let mut out = vec![];
    let mut todo: Vec<usize> = forks
        .get(&None)
        .into_iter()
        .flatten()
        .rev()
        .copied()
        .collect();
    while let Some(h) = todo.pop() {
        let mut chain = vec![h];
        while let Some(&c) = next.get(&nodes[*chain.last().unwrap()].id) {
            chain.push(c);
        }
        for &i in chain.iter().rev() {
            todo.extend(forks.get(&Some(nodes[i].id)).into_iter().flatten().rev());
        }
        out.push(Thread {
            head: nodes[h].id,
            nodes: chain,
        });
    }
    out
}

/// A thread window (or the empty project's "New thread" when `head` is None). Fills the item maps.
fn thread_win(
    ctx: &Ctx,
    d: &mut Derived,
    head: Option<NodeId>,
    chain: &[usize],
    rect: Rect,
) -> Win {
    let model = ctx.model;
    let id = head.map_or(EMPTY_WIN, |h| h as WinId);
    let nodes: Vec<&Node> = chain.iter().map(|&i| &model.nodes[i]).collect();
    let mut items = vec![];
    // A chat (a thread that starts at a root node) carries its metadata on that root.
    let chat_root = nodes.first().copied().filter(|n| n.parent_id.is_none());
    if let Some(root) = chat_root
        && let Some(text) = &root.content.description
    {
        d.node_of_item.insert((id, 0), root.id);
        items.push(Item::Description {
            text: text.clone(),
            by_agent: root.content.described_by == Some(Author::Agent),
        });
    }
    // The plan card (V010-SPEC 10) stands where the thread last used a Task tool and shows the
    // daemon's plan at the thread's tip (`Model::plan_at`); Task tool lines are not drawn.
    let plan_anchor = nodes
        .iter()
        .rev()
        .find(|n| n.content.tools.iter().any(|t| is_task_tool(&t.name)))
        .map(|n| n.id);
    let plan = plan_anchor
        .and(nodes.last())
        .and_then(|tip| model.plan_at(tip.id))
        .map(plan_steps)
        .filter(|s| !s.is_empty());
    for n in &nodes {
        let mut push = |items: &mut Vec<Item>, it: Item| {
            d.node_of_item.insert((id, items.len()), n.id);
            items.push(it);
        };
        match n.role {
            Role::User => {
                if !n.content.text.is_empty() {
                    let mut blocks = parsed(n.id, &n.content.text, false);
                    // What was attached rides on the bubble (refs from the daemon, not the bytes).
                    if !n.content.attachments.is_empty() {
                        let names: Vec<_> = n
                            .content
                            .attachments
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect();
                        blocks.extend(markdown::paragraph(vec![markdown::Inline::plain(format!(
                            "Attached: {}",
                            names.join(", ")
                        ))]));
                    }
                    push(&mut items, Item::User(blocks));
                }
            }
            Role::Assistant => {
                let streaming = n.status == NodeStatus::Streaming;
                push(
                    &mut items,
                    Item::Assistant {
                        blocks: parsed(n.id, &n.content.text, streaming),
                        attachments: n
                            .content
                            .tools
                            .iter()
                            .filter_map(|t| attach_kind(&t.name))
                            .map(|kind| Attachment {
                                kind,
                                opens: None,
                                active: false,
                            })
                            .collect(),
                        streaming,
                    },
                );
                let mine: Vec<&PermissionRequest> = model
                    .permissions
                    .iter()
                    .filter(|r| Some(r.project_id) == model.project && r.node_id == n.id)
                    .collect();
                let plan = plan.as_deref().filter(|_| plan_anchor == Some(n.id));
                for it in tool_items(n, ctx.ui, plan, &mine, ctx.now_ms) {
                    push(&mut items, it);
                }
            }
        }
        if n.status == NodeStatus::Error {
            let it = if was_cancelled(n) {
                Item::Stopped(turn_ms(n).map(format_duration))
            } else {
                Item::Failed(failure_text(n))
            };
            push(&mut items, it);
        }
    }
    // Pending requests for this thread's nodes (current project only).
    let mut waiting = false;
    for (qi, req) in model.permissions.iter().enumerate() {
        if Some(req.project_id) != model.project || !nodes.iter().any(|n| n.id == req.node_id) {
            continue;
        }
        waiting = true;
        d.node_of_item.insert((id, items.len()), req.node_id);
        d.request_of_item
            .insert((id, items.len()), req.request_id.clone());
        items.push(Item::Permission(card(model, req, qi == 0, ctx.now_ms)));
    }

    // A branch (a thread forked from another) can be renamed; a root chat cannot.
    let key = TitleKey::Branch(id);
    if chain
        .first()
        .is_some_and(|&i| model.nodes[i].parent_id.is_some())
    {
        d.title_key.insert(id, key.clone());
    }
    if let Some(root) = chat_root {
        d.title_key.insert(id, TitleKey::Chat(root.id));
    }
    let stored = ctx
        .ui
        .titles
        .get(&key)
        .cloned()
        .or_else(|| chat_root.and_then(|n| n.content.title.clone()));
    let title = stored.unwrap_or_else(|| {
        nodes
            .iter()
            .find(|n| n.role == Role::User && !n.content.text.trim().is_empty())
            .map_or_else(|| "New thread".to_string(), |n| title_of(&n.content.text))
    });
    // Every chat's own chain is its "main" (rows = chats); a branch is named after its title.
    let branch = if head.is_none() || chat_root.is_some() {
        "main".to_string()
    } else {
        slug(&title)
    };
    let composer = if ctx.selected_win == Some(id) {
        // The daemon's snapshot at the end of the thread's last finished turn (exact total and
        // window); without one, the header-only meter from the last `result` event.
        let snapshot = nodes.iter().rev().find_map(|n| model.context.get(&n.id));
        let tokens = snapshot
            .map(|u| u.total_tokens)
            .or_else(|| head.and_then(|h| ctx.ui.context_tokens.get(&h)).copied());
        let window = snapshot.map_or(CONTEXT_MAX, |u| u.max_tokens as f64);
        Composer::Full {
            branch: branch.clone(),
            placeholder: "Reply, or press / for commands".into(),
            mode: match model.mode {
                Mode::Normal => "normal",
                Mode::Insert => "insert",
                Mode::Modal => "request",
                Mode::AddProject => "add-project",
            }
            .into(),
            context_tokens: tokens.map(format_tokens).unwrap_or_default(),
            context_fill: tokens.map_or(0., |t| (t as f64 / window).min(1.) as f32),
            context_rows: context_rows(snapshot, tokens),
            model: model.model_label().unwrap_or_else(|| "default".into()),
        }
    } else {
        Composer::Compact {
            placeholder: format!("Reply on {branch}"),
        }
    };
    Win {
        id,
        section: Some(layout::MAIN),
        kind: WinKind::Thread,
        title,
        meta: None,
        status: tab_status(&nodes, waiting, ctx.now_ms),
        // The daemon creates the reply node when the turn starts, so its age is the turn's.
        turn_time: nodes
            .iter()
            .find(|n| n.status == NodeStatus::Streaming)
            .map(|n| format_duration(ctx.now_ms - n.created_at)),
        folded: false,
        stack: None,
        dimmed: false,
        // Live threads grow at the bottom: show the newest part.
        scroll_end: true,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: Some(branch),
        rect,
        body: Body::Thread { items, composer },
    }
}

/// What a chat's tab says. A pending request wins; a streaming node is one of the four live
/// states, guessed from what it holds so far; otherwise how the last node ended, or its age.
fn tab_status(nodes: &[&Node], waiting: bool, now_ms: i64) -> TabStatus {
    if waiting {
        return TabStatus::Waiting;
    }
    if let Some(n) = nodes.iter().find(|n| n.status == NodeStatus::Streaming) {
        return match n.content.tools.last() {
            None if n.content.text.is_empty() => TabStatus::Thinking,
            Some(t) if t.result.is_none() => match t.name.as_str() {
                "Read" | "Grep" | "Glob" => TabStatus::Reading,
                _ => TabStatus::Running,
            },
            _ => TabStatus::Writing,
        };
    }
    match nodes.last() {
        Some(n) if n.status == NodeStatus::Error => {
            if was_cancelled(n) {
                TabStatus::Stopped
            } else {
                TabStatus::Failed
            }
        }
        Some(n) if n.status == NodeStatus::Draft && nodes.len() == 1 => TabStatus::None,
        Some(n) => TabStatus::Idle(relative_time(n.created_at, now_ms)),
        None => TabStatus::None,
    }
}

/// The daemon's plan (`PlanTask`s, built from Claude's Task tools) as card rows.
pub(crate) fn plan_steps(tasks: &[PlanTask]) -> Vec<PlanStep> {
    tasks
        .iter()
        .map(|t| PlanStep {
            text: t.subject.clone(),
            state: match t.status {
                TaskStatus::Completed => PlanState::Done,
                TaskStatus::InProgress => PlanState::Doing,
                TaskStatus::Pending | TaskStatus::Unknown => PlanState::Todo,
            },
        })
        .collect()
}

/// Rows of an edit's diff a permission card shows.
const PREVIEW_ROWS: usize = 8;

/// An edit as diff rows: the old lines removed, then the new lines added, each numbered from 1
/// in its own text (the file is not read, so these are relative to the edit, not the file).
pub(crate) fn unified(old: &str, new: &str) -> Vec<DiffLine> {
    let rows = |s: &str, kind| {
        s.lines()
            .enumerate()
            .map(|(i, l)| DiffLine {
                number: i as u32 + 1,
                text: l.to_string(),
                kind,
            })
            .collect::<Vec<_>>()
    };
    let mut v = rows(old, DiffKind::Removed);
    v.extend(rows(new, DiffKind::Added));
    v
}

/// `turn.cancel` ends the turn as an error whose typed end reason is `cancelled`.
pub(crate) fn was_cancelled(n: &Node) -> bool {
    n.status == NodeStatus::Error && n.content.end == Some(EndReason::Cancelled)
}

/// How long a finished turn took (daemon clock), when the daemon recorded its end.
pub(crate) fn turn_ms(n: &Node) -> Option<i64> {
    n.content.finished_at.map(|f| (f - n.created_at).max(0))
}

/// The failed row's text: the typed end reason picks the wording; the CLI's own text is the detail.
fn failure_text(n: &Node) -> String {
    let detail = n.content.error.as_deref().unwrap_or("turn failed");
    let detail = detail.lines().next().unwrap_or(detail);
    let label = match n.content.end {
        Some(EndReason::Overloaded) => "Overloaded",
        Some(EndReason::RateLimited) => "Rate limited",
        Some(EndReason::Auth) => "Not signed in",
        Some(EndReason::ApiError) => "API error",
        Some(EndReason::SpawnFailed) => "Could not start claude",
        Some(EndReason::Crashed) => "claude exited early",
        Some(EndReason::DaemonRestarted) => "Daemon restarted",
        Some(EndReason::Internal) => "Internal error",
        // cli_error, unknown, completed, cancelled and rows with no reason: the text alone.
        _ => return detail.to_string(),
    };
    format!("{label} \u{b7} {detail}")
}

fn card(model: &Model, req: &PermissionRequest, front: bool, now_ms: i64) -> PermissionCard {
    let opt = |key: &str, label: &str, primary| PermOption {
        key: key.into(),
        label: label.into(),
        primary,
    };
    let seconds_left = ((req.deadline_ms - now_ms).max(0) as u64).div_ceil(1000) as u32;
    if is_question(req) {
        // The model answers one question at a time; only the front request has a cursor.
        let qs = questions(req);
        let q = &qs[if front { model.question_index() } else { 0 }.min(qs.len() - 1)];
        let mut options: Vec<PermOption> = q
            .options
            .iter()
            .enumerate()
            .map(|(i, (label, _))| {
                opt(
                    &(i + 1).to_string(),
                    label,
                    front && i == model.option_cursor,
                )
            })
            .collect();
        options.push(opt("n", "Decline", false));
        return PermissionCard {
            title: q.question.clone(),
            command: q.header.clone(),
            seconds_left,
            options,
            preview: vec![],
            preview_more: 0,
        };
    }
    let (title, command) = match req.tool_name.as_str() {
        "Bash" => (
            "Allow Claude to run this command?".into(),
            str_of(&req.input, "command"),
        ),
        "Edit" | "Write" | "MultiEdit" => (
            "Allow Claude to edit this file?".into(),
            str_of(&req.input, "file_path"),
        ),
        t => (format!("Allow Claude to use {t}?"), String::new()),
    };
    let command = if command.is_empty() {
        serde_json::to_string(&req.input).unwrap_or_default()
    } else {
        command
    };
    // An edit shows what it would change.
    let mut preview = match req.tool_name.as_str() {
        "Edit" | "Write" | "MultiEdit" => {
            let (old, new) = edit_pair(&req.tool_name, &req.input);
            unified(&old, &new)
        }
        _ => vec![],
    };
    let preview_more = preview.len().saturating_sub(PREVIEW_ROWS);
    preview.truncate(PREVIEW_ROWS);
    PermissionCard {
        title,
        command,
        seconds_left,
        preview,
        preview_more,
        options: vec![
            opt("y", "Allow once", true),
            opt("a", &format!("Always allow {}", req.tool_name), false),
            opt("n", "Deny", false),
            opt("d", "Defer", false),
        ],
    }
}

/// A reply's tool uses as thread items, in order: reads and searches that follow each other
/// fold into one summary line, and so do file edits (a lone one stays a plain line); every
/// other tool is its own line.
fn tool_items(
    n: &Node,
    ui: &UiState,
    plan: Option<&[PlanStep]>,
    pending: &[&PermissionRequest],
    now_ms: i64,
) -> Vec<Item> {
    // 1: reads and searches, 2: file edits.
    let class = |name: &str| match name {
        "Read" | "Grep" | "Glob" => 1,
        "Edit" | "Write" | "MultiEdit" => 2,
        _ => 0,
    };
    let mut items = vec![];
    let mut run: Vec<(ToolRow, &ToolCall)> = vec![];
    let flush = |run: &mut Vec<(ToolRow, &ToolCall)>, items: &mut Vec<Item>| match run.len() {
        0 => {}
        1 => items.push(Item::Tool(run.remove(0).0)),
        _ => {
            let (rows, tools): (Vec<_>, Vec<_>) = std::mem::take(run).into_iter().unzip();
            let mut g = tool_group(rows, &tools);
            g.open = ui.tools_open.contains(&(n.id, g.rows[0].index));
            items.push(Item::ToolGroup(g));
        }
    };
    let last_task = n.content.tools.iter().rposition(|t| is_task_tool(&t.name));
    for (i, t) in n.content.tools.iter().enumerate() {
        if is_task_tool(&t.name) {
            // The card takes the place of the reply's last Task tool line; the others draw nothing.
            if let Some(steps) = plan
                && Some(i) == last_task
            {
                flush(&mut run, &mut items);
                items.push(if ui.plan_hidden.contains(&n.id) {
                    let done = steps.iter().filter(|s| s.state == PlanState::Done).count();
                    Item::PlanNote {
                        done,
                        total: steps.len(),
                    }
                } else {
                    Item::Plan(steps.to_vec())
                });
            }
            continue;
        }
        let row = tool_row(n, i, t, pending, now_ms);
        let c = class(&t.name);
        if c == 0 || run.first().is_some_and(|(_, f)| class(&f.name) != c) {
            flush(&mut run, &mut items);
        }
        if c == 0 {
            items.push(Item::Tool(row));
        } else {
            run.push((row, t));
        }
    }
    flush(&mut run, &mut items);
    if !ui.tools_min {
        return items;
    }
    // Folded: only what still runs stays; the rest is one chip at the end of the reply.
    let finished = |it: &Item| match it {
        Item::Tool(r) => !r.state.busy(),
        Item::ToolGroup(g) => !g.state.busy(),
        _ => false,
    };
    let count = items
        .iter()
        .map(|it| match it {
            Item::ToolGroup(g) if finished(it) => g.rows.len(),
            _ => finished(it) as usize,
        })
        .sum();
    items.retain(|it| !finished(it));
    if count > 0 {
        items.push(Item::ToolsFolded(count));
    }
    items
}

fn tool_row(
    n: &Node,
    index: usize,
    t: &ToolCall,
    pending: &[&PermissionRequest],
    now_ms: i64,
) -> ToolRow {
    // It waits while an approval card names this tool use, or the node says it is still asking.
    let waits = pending
        .iter()
        .any(|r| r.tool_use_id.as_deref() == Some(t.id.as_str()))
        || t.permission
            .as_ref()
            .is_some_and(|p| p.outcome == PermissionOutcome::Pending);
    let running = t.result.is_none() && n.status == NodeStatus::Streaming && !waits;
    let (verb, target) = match t.name.as_str() {
        // One line only: a heredoc would make the row several lines tall.
        "Bash" => (
            "$".to_string(),
            str_of(&t.input, "command")
                .lines()
                .next()
                .unwrap_or("")
                .to_string(),
        ),
        "MultiEdit" => ("Edit".to_string(), str_of(&t.input, "file_path")),
        "Grep" | "Glob" => ("Search".to_string(), str_of(&t.input, "pattern")),
        name => (name.to_string(), target(&t.input)),
    };
    ToolRow {
        verb,
        target,
        // A denied edit says so where its counts were.
        stat: if rejected(t) {
            Some("rejected".into())
        } else if failed_edit(t) {
            Some(format!("did not apply \u{b7} {}", reason(t)))
        } else {
            stat(t)
        },
        time: tool_time(t, running, now_ms),
        state: match (&t.result, t.is_error) {
            (_, true) => ToolState::Failed,
            (Some(_), _) => ToolState::Done,
            (None, _) if n.status == NodeStatus::Streaming && waits => ToolState::Waiting,
            (None, _) if n.status == NodeStatus::Streaming => ToolState::Running,
            (None, _) => ToolState::Stopped,
        },
        index,
        opens: attach_kind(&t.name).is_some(),
    }
}

/// The user denied the tool, or the approval timed out (the daemon's typed outcome).
fn rejected(t: &ToolCall) -> bool {
    matches!(
        t.permission.as_ref().map(|p| p.outcome),
        Some(PermissionOutcome::Denied | PermissionOutcome::TimedOut)
    )
}

/// An edit tool that errored for a reason other than the user's denial: it changed nothing.
fn failed_edit(t: &ToolCall) -> bool {
    attach_kind(&t.name) == Some(WinKind::Diff) && t.is_error && !rejected(t)
}

/// The first line of a failed tool's result, cut to fit a row.
fn reason(t: &ToolCall) -> String {
    let line = t
        .result
        .as_deref()
        .and_then(|r| r.lines().next())
        .unwrap_or("");
    match line.char_indices().nth(40) {
        Some((i, _)) => format!("{}\u{2026}", &line[..i]),
        None => line.to_string(),
    }
}

/// A tool's time as its row shows it: "1.2s" once it ended, "running 12s" while it runs. Run time
/// starts when the owner answered the approval (waiting is not running), else at `tool_use`.
fn tool_time(t: &ToolCall, running: bool, now_ms: i64) -> Option<String> {
    let start = t
        .permission
        .as_ref()
        .and_then(|p| p.resolved_at)
        .or(t.started_at)?;
    match t.finished_at {
        Some(end) => Some(format!("{:.1}s", (end - start).max(0) as f64 / 1000.)),
        // UNVERIFIED against the real CLI: the system:task_started / task_notification lines that
        // might report subagent progress are in no recorded fixture; this is the daemon's own clock.
        None if running => Some(format!("running {}", format_duration(now_ms - start))),
        None => None,
    }
}

fn tool_group(rows: Vec<ToolRow>, tools: &[&ToolCall]) -> ToolGroup {
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let running = rows.iter().find(|r| r.state.busy());
    let editing = rows[0].verb != "Read" && rows[0].verb != "Search";
    let (lead, rest, stat) = if editing {
        // Repeat edits of one file are one file.
        let files: BTreeSet<&str> = rows.iter().map(|r| r.target.as_str()).collect();
        let (add, del) = tools.iter().fold((0, 0), |(a, d), t| {
            let (x, y) = line_counts(t);
            (a + x, d + y)
        });
        let stat = Some(format!("+{add} \u{2212}{del}"));
        match running {
            Some(r) => ("Editing".to_string(), file_name(&r.target), stat),
            None => (
                format!("Edited {}", plural(files.len(), "file", "files")),
                String::new(),
                stat,
            ),
        }
    } else {
        let files = rows.iter().filter(|r| r.verb == "Read").count();
        let searches = rows.len() - files;
        let (lead, rest) = match running {
            Some(r) if r.verb == "Read" => ("Reading".to_string(), file_name(&r.target)),
            Some(r) => ("Searching".to_string(), r.target.clone()),
            None if files == 0 => (plural(searches, "search", "searches"), String::new()),
            None if searches == 0 => (
                format!("Read {}", plural(files, "file", "files")),
                String::new(),
            ),
            None => (
                format!("Read {}", plural(files, "file", "files")),
                format!("\u{b7} {}", plural(searches, "search", "searches")),
            ),
        };
        (lead, rest, None)
    };
    let has = |s: ToolState| rows.iter().any(|r| r.state == s);
    let state = if let Some(r) = running {
        r.state
    } else if has(ToolState::Failed) {
        ToolState::Failed
    } else if has(ToolState::Stopped) {
        ToolState::Stopped
    } else {
        ToolState::Done
    };
    ToolGroup {
        lead,
        rest,
        stat,
        state,
        rows,
        open: false,
    }
}

pub(crate) fn attachment_window(id: WinId, t: &ToolCall, rect: Rect) -> Win {
    let kind = attach_kind(&t.name).unwrap_or(WinKind::File);
    let lines = |s: &str| s.lines().map(str::to_string).collect::<Vec<_>>();
    let (title, body) = match kind {
        WinKind::Diff => {
            let (old, new) = edit_strings(t);
            let path = str_of(&t.input, "file_path");
            (
                file_name(&path),
                Body::Unified {
                    rows: unified(&old, &new),
                    path,
                    banner: failed_edit(t)
                        .then(|| "Edit did not apply \u{b7} Nothing changed".into()),
                },
            )
        }
        WinKind::Terminal => {
            let cmd = str_of(&t.input, "command");
            let mut out = vec![format!("$ {cmd}")];
            out.extend(t.result.as_deref().map(lines).unwrap_or_default());
            let footer = t
                .result
                .as_ref()
                .map(|_| if t.is_error { "failed" } else { "ok" }.to_string());
            (cmd, Body::Terminal { lines: out, footer })
        }
        // ponytail: a Read shows as plain lines in a terminal body; Body has no file variant.
        _ => (
            file_name(&str_of(&t.input, "file_path")),
            Body::Terminal {
                lines: t.result.as_deref().map(lines).unwrap_or_default(),
                footer: None,
            },
        ),
    };
    Win {
        id,
        section: None,
        kind,
        title,
        meta: stat(t),
        status: TabStatus::None,
        turn_time: None,
        folded: false,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: None,
        rect,
        body,
    }
}

pub(crate) fn attach_kind(tool: &str) -> Option<WinKind> {
    match tool {
        "Edit" | "Write" | "MultiEdit" => Some(WinKind::Diff),
        "Bash" => Some(WinKind::Terminal),
        "Read" => Some(WinKind::File),
        _ => None,
    }
}

pub(crate) fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// (old, new) text of an edit tool: Edit's strings, Write's content (all new), MultiEdit's edits
/// joined.
pub(crate) fn edit_strings(t: &ToolCall) -> (String, String) {
    edit_pair(&t.name, &t.input)
}

/// [`edit_strings`] for a tool's name and input (a permission request has no `ToolCall`).
pub(crate) fn edit_pair(name: &str, input: &Value) -> (String, String) {
    match name {
        "Write" => (String::new(), str_of(input, "content")),
        "MultiEdit" => {
            let edits = input.get("edits").and_then(Value::as_array);
            let join = |k: &str| {
                edits
                    .into_iter()
                    .flatten()
                    .map(|e| str_of(e, k))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            (join("old_string"), join("new_string"))
        }
        _ => (str_of(input, "old_string"), str_of(input, "new_string")),
    }
}

pub(crate) fn target(input: &Value) -> String {
    ["file_path", "command", "path", "pattern", "url"]
        .iter()
        .map(|k| str_of(input, k))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// Lines an edit adds and removes.
fn line_counts(t: &ToolCall) -> (usize, usize) {
    let (old, new) = edit_strings(t);
    (new.lines().count(), old.lines().count())
}

/// "+3 \u{2212}2" for an edit tool. Failure is the row's state, not a stat.
fn stat(t: &ToolCall) -> Option<String> {
    match t.name.as_str() {
        "Edit" | "Write" | "MultiEdit" => {
            let (a, r) = line_counts(t);
            Some(if r == 0 {
                format!("+{a}")
            } else {
                format!("+{a} \u{2212}{r}")
            })
        }
        _ => None,
    }
}

pub(crate) fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |f| f.to_string_lossy().into_owned())
}

/// A node's last parse: its text and the blocks.
type Parse = (String, Vec<markdown::Block>);

thread_local! {
    static PARSED: std::cell::RefCell<HashMap<(NodeId, bool), Parse>> = Default::default();
}

/// `markdown::parse`, remembered per node while its text is unchanged: a streaming reply
/// re-parses only its own node on each delta, not every finished message of every thread.
/// Measured (debug build): a 770-byte reply parses in ~0.2 ms, so 40 messages cost ~8 ms a derive
/// without this. ponytail: a thread-local map cleared past 4096 entries, not an LRU.
fn parsed(id: NodeId, text: &str, streaming: bool) -> Vec<markdown::Block> {
    PARSED.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 4096 {
            c.clear();
        }
        let e = c.entry((id, streaming)).or_default();
        if e.0 != text || e.1.is_empty() && !text.is_empty() {
            *e = (text.to_string(), markdown::parse(text, streaming));
        }
        e.1.clone()
    })
}

pub(crate) fn title_of(prompt: &str) -> String {
    let line = prompt.trim().lines().next().unwrap_or("").trim();
    if line.chars().count() > 40 {
        let cut: String = line.chars().take(39).collect();
        format!("{}…", cut.trim_end())
    } else {
        line.to_string()
    }
}

/// Branch name from a title: lowercase words joined by dashes, at most three words.
fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(3)
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        return "branch".into();
    }
    // Capped so the crumb and the composer tab stay short.
    let s = words.join("-");
    match s.char_indices().nth(SLUG_MAX) {
        Some((cut, _)) => s[..cut].trim_end_matches('-').to_string(),
        None => s,
    }
}

const SLUG_MAX: usize = 24;

/// "11.8k" for 11 800 tokens.
/// The context panel's rows. With a snapshot: a header ("42.3k of 1M · 4%"), then its categories,
/// used ones biggest first, then deferred, the auto-compact buffer and free space last. Without: the header-only
/// view (whatever the last `result` gave) and a line saying the breakdown is missing.
pub fn context_rows(
    snapshot: Option<&clerse_protocol::ContextUsage>,
    tokens: Option<u64>,
) -> Vec<(String, String)> {
    use clerse_protocol::ContextKind;
    let Some(u) = snapshot else {
        return match tokens {
            Some(t) => vec![
                ("Context".into(), format_tokens(t)),
                ("Breakdown".into(), "not available".into()),
            ],
            None => vec![("Context".into(), "no turn yet".into())],
        };
    };
    let pct = (u.total_tokens as f64 * 100. / u.max_tokens.max(1) as f64).round();
    let mut rows = vec![
        (
            "Context".to_string(),
            format!(
                "{} of {} · {pct}%",
                format_tokens(u.total_tokens),
                format_window(u.max_tokens)
            ),
        ),
        ("As of the last finished turn".into(), String::new()),
    ];
    let rank = |k: ContextKind| match k {
        ContextKind::Deferred => 1, // listed, but not part of the total
        ContextKind::Buffer => 2,
        ContextKind::Free => 3,
        _ => 0,
    };
    let mut cats: Vec<_> = u.categories.iter().collect();
    cats.sort_by_key(|c| (rank(c.kind), std::cmp::Reverse(c.tokens)));
    rows.extend(
        cats.into_iter()
            .map(|c| (c.name.clone(), format_tokens(c.tokens))),
    );
    rows
}

/// A context window: "1M", "200k".
fn format_window(t: u64) -> String {
    if t >= 1_000_000 {
        let m = format!("{:.1}", t as f64 / 1_000_000.);
        format!("{}M", m.strip_suffix(".0").unwrap_or(&m))
    } else {
        format_tokens(t)
    }
}

pub fn format_tokens(t: u64) -> String {
    if t < 1000 {
        return t.to_string();
    }
    let k = format!("{:.1}", t as f64 / 1000.);
    format!("{}k", k.strip_suffix(".0").unwrap_or(&k))
}

/// How long a turn took or has taken: "4s", "1m 12s" (whole seconds, like a shell prompt timer).
pub fn format_duration(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

/// "just now", "4 min ago", "1 h ago", "yesterday", "Nov 25" (UTC dates).
pub fn relative_time(at_ms: i64, now_ms: i64) -> String {
    let mins = (now_ms - at_ms).max(0) / 60_000;
    match mins {
        0 => "just now".into(),
        1..60 => format!("{mins} min ago"),
        60..1440 => format!("{} h ago", mins / 60),
        1440..2880 => "yesterday".into(),
        _ => {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let (m, d) = month_day(at_ms.div_euclid(86_400_000));
            format!("{} {d}", MONTHS[m as usize - 1])
        }
    }
}

/// Month (1-12) and day of a day count since 1970-01-01 (Hinnant's civil_from_days).
fn month_day(days: i64) -> (i64, i64) {
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m, d)
}

fn crumb(text: &str, mono: bool, current: bool) -> Crumb {
    Crumb {
        text: text.into(),
        mono,
        current,
    }
}
