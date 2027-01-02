//! A chat's section (ADR 0028): one box that tiles the chat, its branches, its agents and shells
//! windows and its Views windows.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use clerse_protocol::{
    AwayTile, Call, CanvasLayout, NodeId, SectionLayout, SectionTile, SectionWas, SplitDir,
    TileSide, TileTree, TileWidth, ViewId, ViewsWindowId,
};

use crate::canvas::layout;
use crate::canvas::relax::{self, ChatSection, Mover};
use crate::canvas::scene::{Rect, SectionId, WinId, intersects};
use crate::canvas::split_tree::{
    self, Area, Edge, Giving, Mins, beside, cut, lay, min_h, min_w, move_gutter, own_w, push,
    recall, remove, share_widths, split,
};
use crate::canvas::views_window;
use crate::derive::NO_CHAT;
use crate::state::Model;
use crate::viewer::panel::{self, CardLayout, CardTree};

pub const GAP: f64 = 14.;
pub const PAD: f64 = 14.;
pub const HEAD: f64 = 12.;
pub const TAB: f64 = clerse_theme::tokens::TILE_TAB as f64;
pub const CHAT_MIN_W: f64 = 390.;
pub const CHAT_MIN_H: f64 = 300.;
pub const BRANCH_MIN_H: f64 = 440.;
pub const VIEWS_MIN_W: f64 = 340.;
pub const VIEWS_MIN_H: f64 = 200.;
const INNER_MIN_H: f64 = 250.;
const VIEWS_W: f64 = 620.;
const CHAT_PART: f64 = 0.52;
const VIEWS_HOME_H: f64 = 300.;
const AWAY_KEPT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Home {
    pub chat_w: f64,
    pub views_w: f64,
    pub h: f64,
}

impl Home {
    pub fn new(size: (f32, f32), views: bool) -> Self {
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let chat_w = if views {
            ((w + GAP + VIEWS_W) * CHAT_PART).round()
        } else {
            w
        };
        Home {
            chat_w,
            views_w: w + VIEWS_W - chat_w,
            h: h.max(if views { VIEWS_HOME_H } else { 0. }) + HEAD + PAD,
        }
    }

    pub fn layout(&self, root: NodeId, at: (f64, f64)) -> SectionLayout {
        SectionLayout {
            root,
            x: at.0,
            y: at.1,
            w: self.chat_w + 2. * PAD,
            h: self.h,
            chat_w: self.chat_w,
            col: TileTree::Leaf(SectionTile::Chat),
            tree: None,
            widths: vec![TileWidth {
                tile: SectionTile::Chat,
                w: self.chat_w,
            }],
            away: vec![],
            windows: vec![],
            stacks: vec![],
        }
    }

    pub fn reset(&self, s: &SectionLayout) -> SectionLayout {
        let mut windows = s.windows.clone();
        for w in &mut windows {
            (w.tree, w.away) = (None, vec![]);
        }
        SectionLayout {
            windows,
            stacks: s.stacks.clone(),
            ..self.layout(s.root, (s.x, s.y))
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Open {
    pub branches: Vec<NodeId>,
    pub agents: Vec<SectionTile>,
    pub views: Vec<ViewId>,
    pub resting: Vec<ViewId>,
}

impl Open {
    fn tiles(&self, s: &SectionLayout) -> Vec<SectionTile> {
        let views = (s.windows.iter())
            .filter(|w| views_window::shown(s, self, w.id))
            .map(|w| SectionTile::Views(w.id));
        let agents = (self.agents.iter()).copied().filter(|t| match owner(*t) {
            Some(n) => n == s.root || self.branches.contains(&n),
            None => false,
        });
        (self.branches.iter().map(|&b| SectionTile::Branch(b)))
            .chain(views)
            .chain(agents)
            .collect()
    }
}

fn owner(t: SectionTile) -> Option<NodeId> {
    match t {
        SectionTile::Agents(n) | SectionTile::Shells(n) => Some(n),
        _ => None,
    }
}

fn is_views(t: &SectionTile) -> bool {
    matches!(t, SectionTile::Views(_))
}

const TILES: Mins<SectionTile> = Mins {
    w: |t| match t {
        SectionTile::Views(_) => VIEWS_MIN_W,
        _ => CHAT_MIN_W,
    },
    h: |t| match t {
        SectionTile::Views(_) => VIEWS_MIN_H,
        SectionTile::Chat => CHAT_MIN_H,
        _ => BRANCH_MIN_H,
    },
    gap: GAP,
};

fn own(widths: &[TileWidth], t: SectionTile) -> f64 {
    (widths.iter().find(|w| w.tile == t)).map_or(0., |w| w.w)
}

pub(super) fn set_own(s: &mut SectionLayout, t: SectionTile, w: f64) {
    match s.widths.iter_mut().find(|o| o.tile == t) {
        Some(o) => o.w = w,
        None => s.widths.push(TileWidth { tile: t, w }),
    }
}

pub(super) fn chat_own(s: &SectionLayout) -> f64 {
    own(&s.widths, SectionTile::Chat)
}

fn leaves(s: &SectionLayout) -> Vec<SectionTile> {
    (s.col.leaves().into_iter())
        .chain(s.tree.iter().flat_map(|t| t.leaves()))
        .copied()
        .collect()
}

pub(super) fn has(s: &SectionLayout, t: SectionTile) -> bool {
    s.col.leaves().contains(&&t) || s.tree.as_ref().is_some_and(|n| n.leaves().contains(&&t))
}

fn areas(s: &SectionLayout) -> (Area, Area) {
    let col = Area {
        x: s.x + PAD,
        y: s.y + HEAD,
        w: s.chat_w,
        h: s.h - HEAD - PAD,
    };
    let tree = Area {
        x: col.x + s.chat_w + GAP,
        w: s.w - 2. * PAD - GAP - s.chat_w,
        ..col
    };
    (col, tree)
}

fn boxes(s: &SectionLayout) -> Vec<(SectionTile, Area)> {
    let (col, right) = areas(s);
    let mut out = lay(&s.col, col, &TILES).tiles;
    if let Some(t) = &s.tree {
        out.extend(lay(t, right, &TILES).tiles);
    }
    out
}

/// The rule for widths of ADR 0028. `had`: a tile stood right of the chat before the change.
fn fit(s: &mut SectionLayout, had: bool) {
    let mc = min_w(&s.col, &TILES);
    let widths = std::mem::take(&mut s.widths);
    let own = |t: &SectionTile| own(&widths, *t);
    let inner = s.w - 2. * PAD;
    match &mut s.tree {
        None => s.chat_w = inner.max(mc),
        Some(tree) => {
            let (mt, all) = (min_w(tree, &TILES), own_w(tree, &own, &TILES));
            let chat = own(&SectionTile::Chat);
            let want = if had { inner } else { chat.max(mc) + GAP + all };
            let inner = want.max(mc + GAP + mt);
            let free = inner - GAP;
            s.chat_w = cut((chat, mc), (all, mt), free, Giving::SecondFirst);
            s.w = inner + 2. * PAD;
            share_widths(tree, free - s.chat_w, &own, &TILES);
        }
    }
    if s.tree.is_none() {
        s.w = s.chat_w + 2. * PAD;
    }
    share_widths(&mut s.col, s.chat_w, &own, &TILES);
    s.widths = widths;
}

fn fit_height(s: &mut SectionLayout) {
    s.h = s.h.max(least_h(s, 0.) + HEAD + PAD);
}

fn least_h(s: &SectionLayout, alone: f64) -> f64 {
    let col = match &s.col {
        TileTree::Leaf(_) => alone,
        n => min_h(n, &TILES).max(alone),
    };
    (s.tree.as_ref()).map_or(col, |t| col.max(min_h(t, &TILES)))
}

fn leave(s: &mut SectionLayout, t: SectionTile) {
    let mut away = if s.col.leaves().contains(&&t) {
        let (rest, away) = remove(s.col.clone(), t);
        s.col = rest.unwrap_or(TileTree::Leaf(SectionTile::Chat));
        away
    } else {
        let Some(tree) = s.tree.take() else {
            return;
        };
        let (rest, away) = remove(tree, t);
        s.tree = rest;
        away
    };
    if s.tree.is_none() && away.is_none() {
        away = Some(AwayTile {
            tile: t,
            beside: vec![],
            side: TileSide::Right,
            share: 0.5,
            section: Some(SectionWas {
                w: s.w,
                chat_w: chat_own(s),
            }),
        });
    }
    s.away.retain(|a| a.tile != t);
    s.away.extend(away);
}

fn come_back(s: &mut SectionLayout, t: SectionTile, had: &mut bool) -> bool {
    let Some(i) = s.away.iter().position(|a| a.tile == t) else {
        return false;
    };
    let mut m = s.away.remove(i);
    if s.tree.is_none()
        && let Some(was) = m.section
        && was.chat_w == chat_own(s)
    {
        s.w = was.w;
        *had = true;
    }
    if s.tree.is_none() && m.beside.is_empty() {
        s.tree = Some(TileTree::Leaf(t));
        return true;
    }
    let in_col = (m.beside.first()).is_some_and(|k| s.col.leaves().contains(&k));
    let here: Vec<SectionTile> = if in_col {
        s.col.leaves().into_iter().copied().collect()
    } else {
        (s.tree.iter()).flat_map(|n| n.leaves()).copied().collect()
    };
    m.beside.retain(|k| !is_views(k) || here.contains(k));
    if in_col {
        recall(&mut s.col, &m)
    } else {
        s.tree.as_mut().is_some_and(|n| recall(n, &m))
    }
}

pub fn forget(s: &mut SectionLayout, t: SectionTile) {
    s.away.retain(|a| a.tile != t);
    forget_old(s);
}

fn join(tree: Option<TileTree<SectionTile>>, t: SectionTile) -> TileTree<SectionTile> {
    let new = TileTree::Leaf(t);
    let Some(tree) = tree else {
        return new;
    };
    let all_views = |n: &TileTree<SectionTile>| n.leaves().into_iter().all(is_views);
    if !is_views(&t) {
        if all_views(&tree) {
            return split(SplitDir::Row, 0.5, new, tree);
        }
        if let TileTree::Split(s) = tree {
            let s = *s;
            return if s.dir == SplitDir::Row && all_views(&s.b) {
                split(s.dir, s.share, join(Some(s.a), t), s.b)
            } else {
                let tree = split(s.dir, s.share, s.a, s.b);
                split(SplitDir::Row, 0.5, tree, new)
            };
        }
    }
    split(SplitDir::Row, 0.5, tree, new)
}

fn sound(s: &mut SectionLayout) {
    let all = leaves(s);
    if !s.col.chat_on_top() || all.iter().collect::<HashSet<_>>().len() != all.len() {
        s.col = TileTree::Leaf(SectionTile::Chat);
        s.tree = None;
    }
    let here = leaves(s);
    s.away.retain(|a| !here.contains(&a.tile));
}

pub fn settle(s: &SectionLayout, home: &Home, open: &Open) -> SectionLayout {
    settle_from(s.clone(), s.tree.is_some(), home, open)
}

pub(super) fn settle_from(
    mut s: SectionLayout,
    mut had: bool,
    home: &Home,
    open: &Open,
) -> SectionLayout {
    sound(&mut s);
    let bare = |s: &SectionLayout, t| s.widths.iter().all(|w| w.tile != t);
    if leaves(&s).into_iter().any(|t| bare(&s, t)) {
        for (t, r) in boxes(&s) {
            if bare(&s, t) {
                set_own(&mut s, t, r.w);
            }
        }
    }
    views_window::settle(&mut s, open);

    let tiles = open.tiles(&s);
    for t in leaves(&s).into_iter().skip(1) {
        if !tiles.contains(&t) {
            leave(&mut s, t);
        }
    }
    let known: Vec<SectionTile> = (s.away.iter().rev())
        .map(|a| a.tile)
        .filter(|t| tiles.contains(t))
        .collect();
    for t in known {
        come_back(&mut s, t, &mut had);
    }
    for t in tiles {
        if has(&s, t) {
            continue;
        }
        if bare(&s, t) {
            let w = if is_views(&t) {
                home.views_w
            } else {
                chat_own(&s)
            };
            set_own(&mut s, t, w);
        }
        let by = owner(t).map(SectionTile::Branch);
        let tree = s.tree.take();
        s.tree = Some(match (by, tree) {
            (Some(b), Some(n)) if n.leaves().contains(&&b) => {
                split_tree::insert_at(n, b, t, TileSide::Right)
            }
            (Some(_), Some(n)) => beside(n, t, TileSide::Left, 0.5),
            (_, n) => join(n, t),
        });
    }
    if had && s.tree.is_none() {
        s.w = home.chat_w + 2. * PAD;
    }
    fit(&mut s, had);
    fit_height(&mut s);
    settle_cards(&mut s, open);
    forget_old(&mut s);
    s
}

fn settle_cards(s: &mut SectionLayout, open: &Open) {
    for (t, r) in boxes(s) {
        let SectionTile::Views(id) = t else {
            continue;
        };
        if let Some(w) = s.windows.iter_mut().find(|w| w.id == id) {
            let cards = views_window::open_cards(w, open);
            let mut tree = CardTree::of(w);
            tree.settle(&cards, card_room(r));
            tree.store(w);
        }
    }
}

fn card_room(tile: Area) -> Rect {
    panel::room(under_tab(tile).into())
}

fn under_tab(r: Area) -> Area {
    Area {
        y: r.y + TAB,
        h: (r.h - TAB).max(0.),
        ..r
    }
}

fn forget_old(s: &mut SectionLayout) {
    let old = s.away.len().saturating_sub(AWAY_KEPT);
    s.away.drain(..old);
    let here = leaves(s);
    let away = &s.away;
    (s.widths).retain(|w| here.contains(&w.tile) || away.iter().any(|a| a.tile == w.tile));
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gutter {
    pub which: GutterId,
    pub dir: SplitDir,
    pub rect: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GutterId {
    Chat,
    Col(usize),
    Tree(usize),
    Card(ViewsWindowId, usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Solved {
    pub frame: Rect,
    pub chat: Rect,
    pub tiles: Vec<(SectionTile, Rect)>,
    pub cards: Vec<(ViewsWindowId, CardLayout)>,
    pub gutters: Vec<Gutter>,
}

impl Solved {
    pub fn tile(&self, t: SectionTile) -> Option<Rect> {
        if t == SectionTile::Chat {
            return Some(self.chat);
        }
        self.tiles.iter().find(|(k, _)| *k == t).map(|(_, r)| *r)
    }

    pub fn all(&self) -> impl Iterator<Item = (SectionTile, Rect)> + '_ {
        std::iter::once((SectionTile::Chat, self.chat)).chain(self.tiles.iter().copied())
    }

    pub fn card(&self, v: ViewId) -> Option<Rect> {
        self.cards.iter().find_map(|(_, c)| c.rect(v))
    }
}

pub fn solve(s: &SectionLayout) -> Solved {
    let (col, right) = areas(s);
    let left = lay(&s.col, col, &TILES);
    let rest = s.tree.as_ref().map(|t| lay(t, right, &TILES));
    let gutter = |which, dir, area| Gutter {
        which,
        dir,
        rect: match dir {
            SplitDir::Row => under_tab(area),
            SplitDir::Column => area,
        }
        .into(),
    };
    let mut gutters = vec![];
    if rest.is_some() {
        let area = Area {
            x: right.x - GAP,
            w: GAP,
            ..right
        };
        gutters.push(gutter(GutterId::Chat, SplitDir::Row, area));
    }
    let splits = |l: &split_tree::Laid<SectionTile>, id: fn(usize) -> GutterId| -> Vec<Gutter> {
        (l.splits.iter().enumerate())
            .map(|(i, p)| gutter(id(i), p.dir, p.area))
            .collect()
    };
    gutters.extend(splits(&left, GutterId::Col));
    gutters.extend(rest.iter().flat_map(|l| splits(l, GutterId::Tree)));

    let mut chat = col.into();
    let mut tiles = vec![];
    let mut cards = vec![];
    for (t, r) in left
        .tiles
        .into_iter()
        .chain(rest.into_iter().flat_map(|l| l.tiles))
    {
        if t == SectionTile::Chat {
            chat = r.into();
            continue;
        }
        tiles.push((t, r.into()));
        let SectionTile::Views(id) = t else {
            continue;
        };
        if let Some(w) = s.windows.iter().find(|w| w.id == id) {
            let laid = CardTree::of(w).lay(card_room(r));
            gutters.extend(laid.gutters.iter().enumerate().map(|(i, g)| Gutter {
                which: GutterId::Card(id, i),
                dir: g.dir,
                rect: g.rect,
            }));
            cards.push((id, laid));
        }
    }
    Solved {
        frame: frame(s),
        chat,
        tiles,
        cards,
        gutters,
    }
}

fn set_col(s: &mut SectionLayout, start: &SectionLayout, cw: f64, edge: Edge) {
    let right = |s: &SectionLayout, cw: f64| s.w - 2. * PAD - GAP - cw;
    let was = (start.chat_w, right(start, start.chat_w));
    let now = (cw, right(s, cw));
    s.chat_w = cw;
    let row = SplitDir::Row;
    push(
        &mut s.col,
        &start.col,
        (was.0, now.0),
        Edge::Last,
        row,
        &TILES,
    );
    if let (Some(n), Some(o)) = (&mut s.tree, &start.tree) {
        push(n, o, (was.1, now.1), edge, row, &TILES);
    }
}

fn col_range(s: &SectionLayout) -> (f64, f64) {
    let least = min_w(&s.col, &TILES);
    let rest = (s.tree.as_ref()).map_or(0., |t| GAP + min_w(t, &TILES));
    (least, least.max(s.w - 2. * PAD - rest))
}

fn by_hand(s: &mut SectionLayout, start: &SectionLayout) {
    let (was, now) = (boxes(start), boxes(s));
    if was.iter().zip(&now).any(|(a, b)| a.1.w != b.1.w) {
        for (t, r) in now {
            set_own(s, t, r.w);
        }
        fit(s, s.tree.is_some());
    }
}

pub fn drag_gutter(start: &SectionLayout, g: GutterId, by: (f64, f64)) -> SectionLayout {
    let mut s = start.clone();
    let (col, right) = areas(start);
    let (lo, hi) = col_range(start);
    let to = |over: f64| (start.chat_w + over).clamp(lo, hi);
    match g {
        GutterId::Chat if start.tree.is_none() => return s,
        GutterId::Chat => {
            let cw = (start.chat_w + by.0).round().clamp(lo, hi);
            if by.0 != 0. {
                set_col(&mut s, start, cw, Edge::First);
            }
        }
        GutterId::Col(i) => {
            let mut n = s.col.clone();
            let size = (col.w, col.h);
            move_gutter(&mut n, &start.col, size, i, by, &TILES, &mut |n, over| {
                if over < 0. || start.tree.is_none() {
                    return 0.;
                }
                set_col(&mut s, start, to(over), Edge::First);
                n.clone_from(&s.col);
                s.chat_w - start.chat_w
            });
            s.col = n;
        }
        GutterId::Tree(i) => {
            let Some(from) = &start.tree else {
                return s;
            };
            let mut n = from.clone();
            let size = (right.w, right.h);
            move_gutter(&mut n, from, size, i, by, &TILES, &mut |n, over| {
                if over > 0. {
                    return 0.;
                }
                set_col(&mut s, start, to(over), Edge::First);
                if let Some(t) = &s.tree {
                    n.clone_from(t);
                }
                s.chat_w - start.chat_w
            });
            s.tree = Some(n);
        }
        GutterId::Card(id, i) => {
            let tile = (boxes(start).into_iter()).find(|(t, _)| *t == SectionTile::Views(id));
            let window = s.windows.iter_mut().find(|w| w.id == id);
            if let (Some((_, r)), Some(w)) = (tile, window) {
                let mut cards = CardTree::of(w);
                cards.move_gutter(i, by, card_room(r));
                cards.store(w);
            }
            return s;
        }
    }
    by_hand(&mut s, start);
    s
}

pub fn drag_edges(start: &SectionLayout, (dx, dy): (f64, f64)) -> SectionLayout {
    let mut s = start.clone();
    let (_, right) = areas(start);
    if dx != 0. {
        let col = min_w(&start.col, &TILES);
        let rest = start.tree.as_ref().map(|t| min_w(t, &TILES));
        let least = col + rest.map_or(0., |r| GAP + r) + 2. * PAD;
        s.w = (start.w + dx).round().max(least);
        let inner = s.w - 2. * PAD;
        let cw = rest.map_or(inner, |r| inner - GAP - (right.w + s.w - start.w).max(r));
        set_col(&mut s, start, cw, Edge::Last);
    }
    if dy != 0. {
        s.h = ((start.h + dy).round()).max(least_h(start, INNER_MIN_H) + HEAD + PAD);
        let size = (right.h, s.h - HEAD - PAD);
        let down = SplitDir::Column;
        push(&mut s.col, &start.col, size, Edge::Last, down, &TILES);
        if let (Some(n), Some(o)) = (&mut s.tree, &start.tree) {
            push(n, o, size, Edge::Last, down, &TILES);
        }
    }
    by_hand(&mut s, start);
    s
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub id: SectionId,
    pub layout: SectionLayout,
    pub home: Home,
    pub open: Open,
    pub views: Vec<WinId>,
    pub flows: bool,
    pub way: Option<(f64, f64)>,
}

impl Drawn {
    pub fn frame(&self) -> Rect {
        frame(&self.layout)
    }

    pub fn renumber(&mut self, from: NodeId, to: NodeId) {
        crate::state::wipe::renumber_section(&mut self.layout, from, to);
        for id in self.open.branches.iter_mut().filter(|id| **id == from) {
            *id = to;
        }
        for tile in &mut self.open.agents {
            match tile {
                SectionTile::Agents(id) | SectionTile::Shells(id) if *id == from => *id = to,
                _ => {}
            }
        }
    }

    pub fn same_tiles(&self, other: &Drawn) -> bool {
        let set = |d: &Drawn| -> HashSet<SectionTile> {
            let place = |t| match t {
                SectionTile::Views(w) => {
                    let stack = d.layout.stacks.iter().find(|k| k.tabs.contains(&w));
                    let first = stack.and_then(|k| k.tabs.iter().copied().min());
                    SectionTile::Views(first.unwrap_or(w))
                }
                t => t,
            };
            leaves(&d.layout).into_iter().map(place).collect()
        };
        set(self) == set(other)
    }
}

pub fn moved_by_itself(was: &[Drawn], now: &Drawn) -> Option<(f32, f32)> {
    let before = was.iter().find(|w| w.layout.root == now.layout.root)?;
    let (at, from) = (now.frame(), before.frame());
    let by = (at.x - from.x, at.y - from.y);
    let itself = now.way.is_some() || before.flows && now.flows;
    (itself && by != (0., 0.)).then_some(by)
}

pub fn refitted(was: &[Drawn], now: &Drawn) -> Option<Rect> {
    let before = was.iter().find(|w| w.layout.root == now.layout.root)?;
    let wider = before.layout.w != now.layout.w;
    (wider && !before.same_tiles(now)).then(|| now.frame())
}

pub fn chats_changed(
    was: &[Drawn],
    all: &[Drawn],
    now: &Drawn,
    was_closed: &BTreeSet<NodeId>,
    left: Option<NodeId>,
) -> Option<Rect> {
    let roots = |d: &[Drawn]| -> BTreeSet<NodeId> {
        (d.iter().map(|s| s.layout.root))
            .filter(|&r| r != NO_CHAT)
            .collect()
    };
    let (before, after) = (roots(was), roots(all));
    let closed = left.is_some_and(|r| before.contains(&r) && !after.contains(&r));
    let opened = !before.contains(&now.layout.root);
    let reopened = !was.is_empty() && was_closed.contains(&now.layout.root);
    ((!before.is_empty() && (closed || opened)) || reopened).then(|| now.frame())
}

pub fn below(new: &SectionLayout, others: &[SectionLayout]) -> Option<SectionLayout> {
    let others = || others.iter().filter(|s| s.root != new.root);
    let bottom = (others().map(frame).map(|r| r.y + r.h)).reduce(f32::max)?;
    Some(SectionLayout {
        x: others().map(|s| s.x).reduce(f64::min)?,
        y: top_under(bottom),
        ..new.clone()
    })
}

pub fn go_below(s: &mut SectionLayout, others: &[&SectionLayout]) {
    while let Some(r) = (others.iter().map(|o| frame(o))).find(|r| intersects(*r, frame(s))) {
        s.y = top_under(r.y + r.h);
    }
}

pub fn top_under(bottom: f32) -> f64 {
    f64::from(layout::next_top(bottom)) - HEAD
}

pub fn frame(s: &SectionLayout) -> Rect {
    Rect {
        x: s.x as f32,
        y: s.y as f32,
        w: s.w as f32,
        h: s.h as f32,
    }
}

pub fn inside(frame: Rect) -> Rect {
    let (pad, head) = (PAD as f32, HEAD as f32);
    Rect {
        x: frame.x + pad,
        y: frame.y + head,
        w: frame.w - 2. * pad,
        h: frame.h - head - pad,
    }
}

pub fn pushed(
    all: &[Drawn],
    changed: &[SectionLayout],
    mover: Option<Mover>,
) -> Vec<SectionLayout> {
    if all.iter().any(|d| d.way.is_some()) {
        return vec![];
    }
    let now = |d: &Drawn| {
        let c = changed.iter().find(|c| c.root == d.layout.root);
        c.unwrap_or(&d.layout).clone()
    };
    let boxes: Vec<ChatSection> = (all.iter())
        .map(|d| ChatSection {
            id: d.id,
            rects: vec![frame(&now(d))],
        })
        .collect();
    let deltas = relax::relax(&boxes, mover);
    (all.iter())
        .filter_map(|d| {
            let &(dx, dy) = deltas.get(&d.id)?;
            let mut s = now(d);
            s.x += f64::from(dx);
            s.y += f64::from(dy);
            Some(s)
        })
        .collect()
}

pub fn arrange(
    model: &mut Model,
    sections: &[Drawn],
    was: &SectionLayout,
    changed: SectionLayout,
    mover: Mover,
    label: &str,
) -> Vec<Call> {
    let (drawn, new) = moves(sections, std::slice::from_ref(was), vec![changed], mover);
    model.arrange(&drawn, &new, Some(label))
}

pub fn moves(
    sections: &[Drawn],
    was: &[SectionLayout],
    changed: Vec<SectionLayout>,
    mover: Mover,
) -> (Vec<SectionLayout>, Vec<SectionLayout>) {
    let mut new = pushed(sections, &changed, Some(mover));
    for c in changed {
        if new.iter().all(|n| n.root != c.root) {
            new.push(c);
        }
    }
    let before = |s: &SectionLayout| was.iter().find(|w| w.root == s.root).unwrap_or(s).clone();
    let drawn = sections.iter().map(|s| before(&s.layout)).collect();
    (drawn, new)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub(crate) home: f64,
    pub(crate) by: f32,
}

impl Shift {
    pub fn by(self) -> f32 {
        self.by
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slid(pub(crate) HashMap<NodeId, Shift>);

impl Slid {
    pub(crate) fn own(&self, s: &SectionLayout) -> Option<Shift> {
        self.0.get(&s.root).filter(|to| to.home == s.x).copied()
    }

    pub fn by(&self, s: &SectionLayout) -> f32 {
        self.own(s).map_or(0., Shift::by)
    }

    pub fn drawn<'a>(&self, d: &'a Drawn) -> Cow<'a, Drawn> {
        let by = self.by(&d.layout);
        if by == 0. {
            return Cow::Borrowed(d);
        }
        let mut aside = d.clone();
        aside.layout.x += f64::from(by);
        Cow::Owned(aside)
    }

    pub fn take(&mut self, root: NodeId) -> Option<Shift> {
        self.0.remove(&root)
    }

    pub fn put_back(&mut self, root: NodeId, to: Shift) {
        self.0.insert(root, to);
    }
}

pub fn store(layout: &CanvasLayout, new: &[SectionLayout]) -> CanvasLayout {
    let mut out = layout.clone();
    for s in new {
        match out.sections.iter_mut().find(|o| o.root == s.root) {
            Some(o) => *o = s.clone(),
            None => out.sections.push(s.clone()),
        }
    }
    let new: Vec<NodeId> = new.iter().map(|s| s.root).collect();
    out.one_place(&new);
    out
}

#[cfg(test)]
pub(super) mod tests;
