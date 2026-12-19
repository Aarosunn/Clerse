//! A chat's section: one box that tiles the chat, its open branches and its Views (UX page
//! `C.sect`, `tileNow`). Pure geometry over the stored [`SectionLayout`]; no gpui, no model.
//!
//! The chat is one whole column, at the left end (the right one when flipped). Every other tile
//! is a leaf of the section's split tree: each open branch, and one Views window. The same tree
//! functions serve the cards inside the Views window ([`CARDS`]).
//!
//! Two steps, both pure:
//! - [`settle`] fits a stored layout to the tiles that are open now. A tile that is gone leaves
//!   (its place is remembered in `away`), a new one joins the row: a branch after the last
//!   branch, the Views window last. The section grows and shrinks by what came and went, so every
//!   other tile keeps its size, and it never gets smaller than its tiles' minimums.
//! - [`solve`] turns the settled layout into rects and gutters.
//!
//! The stored layout changes only when the owner arranges the section (a gutter, an edge, a move)
//! or it is pushed: until then every frame settles the same stored layout, so a tile that closes
//! and opens again is back exactly where it was.

use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;

use clerse_protocol::{
    AwayTile, CanvasLayout, NodeId, SectionLayout, SectionTile, SplitDir, TileSide, TileSplit,
    TileTree,
};

use crate::canvas::layout;
use crate::canvas::relax::{self, ChatSection, Mover};
use crate::canvas::scene::{Rect, SectionId, WinId};
use crate::derive::NO_CHAT;

/// Between tiles (`TG`), and between the tiles and the section's edges (`TPAD`).
pub const GAP: f64 = 14.;
pub const PAD: f64 = 14.;
/// Above the tiles, under the section's top edge (`THEAD`); a chat's subagent strip adds to it.
pub const HEAD: f64 = 12.;
/// The folder tab every tile starts with (`T_CTAB`).
pub const TAB: f64 = clerse_theme::tokens::TILE_TAB as f64;
/// A chat or a branch is at least this wide (`T_CHAT_MIN`), a branch this tall (`T_BR_MIN`).
pub const CHAT_MIN_W: f64 = 390.;
pub const BRANCH_MIN_H: f64 = 440.;
/// The Views window's least size (`T_COL_MIN`, `T_TILE_MIN`), and its height folded (`FOLD_P`).
pub const VIEWS_MIN_W: f64 = 340.;
pub const VIEWS_MIN_H: f64 = 200.;
pub const VIEWS_FOLDED_H: f64 = TAB + 22.;
/// A section folded to its tab is this tall (`SFOLD_H`).
pub const FOLDED_H: f64 = 56.;
/// A held tile or chat starts moving after the pointer travelled this far (screen px).
pub const DRAG_SLOP: f32 = 6.;
/// A section alone with its chat is at least this tall inside (`tMin`).
const INNER_MIN_H: f64 = 250.;
/// Default width for a Views window beside a chat, and the chat's part when the section is first
/// laid out with Views already open (`cw0`).
const VIEWS_W: f64 = 620.;
const CHAT_PART: f64 = 0.52;
/// With Views, the default section is at least this tall inside.
const VIEWS_HOME_H: f64 = 300.;

/// A chat's first layout (`S.def`): what a double-click on a gutter or an edge puts back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Home {
    pub chat_w: f64,
    pub views_w: f64,
    /// The section's height.
    pub h: f64,
}

impl Home {
    /// For a chat made at `size`; `views`: it already has Views when it is first laid out.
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

    /// The layout of a chat `root` nobody arranged yet, its section's top-left at `at`.
    pub fn layout(&self, root: NodeId, at: (f64, f64)) -> SectionLayout {
        SectionLayout {
            root,
            x: at.0,
            y: at.1,
            w: self.chat_w + 2. * PAD,
            h: self.h,
            chat_w: self.chat_w,
            tree: None,
            away: vec![],
            flipped: false,
            folded: false,
            views_open: false,
            views_folded: false,
            views_name: String::new(),
            views_tree: None,
            views_away: vec![],
        }
    }

    /// `s` back at its first layout where it stands (`layoutDefault`): every tile in the row at
    /// its first size, the chat first. What is folded and the Views window's name stay.
    pub fn reset(&self, s: &SectionLayout) -> SectionLayout {
        SectionLayout {
            folded: s.folded,
            views_open: s.views_open,
            views_folded: s.views_folded,
            views_name: s.views_name.clone(),
            ..self.layout(s.root, (s.x, s.y))
        }
    }
}

/// What is open in a section now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Open {
    /// Its open branches, in the order they join the row: oldest first.
    pub branches: Vec<NodeId>,
    /// It has an open View.
    pub views: bool,
    /// The room the chat's subagent strip takes above the tiles.
    pub strip_h: f64,
}

impl Open {
    /// The room between the section's top edge and its tiles.
    fn head(&self) -> f64 {
        HEAD + self.strip_h
    }

    fn tiles(&self, s: &SectionLayout) -> Vec<SectionTile> {
        let views = (self.views || s.views_open).then_some(SectionTile::Views);
        (self.branches.iter().map(|&b| SectionTile::Branch(b)))
            .chain(views)
            .collect()
    }
}

// ---------------------------------------------------------------- split trees

/// The least sizes of a tree's tiles and the gap between them.
pub struct Mins<T> {
    pub w: fn(&T) -> f64,
    pub h: fn(&T) -> f64,
    pub gap: f64,
}

/// The tiles beside the chat. `views_folded`: the Views window is only its tab.
fn tile_mins(views_folded: bool) -> Mins<SectionTile> {
    fn w(t: &SectionTile) -> f64 {
        match t {
            SectionTile::Branch(_) => CHAT_MIN_W,
            SectionTile::Views => VIEWS_MIN_W,
        }
    }
    fn h(t: &SectionTile) -> f64 {
        match t {
            SectionTile::Branch(_) => BRANCH_MIN_H,
            SectionTile::Views => VIEWS_MIN_H,
        }
    }
    fn h_folded(t: &SectionTile) -> f64 {
        match t {
            SectionTile::Branch(_) => BRANCH_MIN_H,
            SectionTile::Views => VIEWS_FOLDED_H,
        }
    }
    Mins {
        w,
        h: if views_folded { h_folded } else { h },
        gap: GAP,
    }
}

/// The cards inside a Views window (`VM`).
pub const CARDS: Mins<clerse_protocol::ViewId> = Mins {
    w: |_| 170.,
    h: |_| 120.,
    gap: 8.,
};

/// A box in section maths (f64, so a stored layout comes back exactly).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl From<Area> for Rect {
    fn from(a: Area) -> Rect {
        Rect {
            x: a.x as f32,
            y: a.y as f32,
            w: a.w as f32,
            h: a.h as f32,
        }
    }
}

/// The room between a split's two children.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitRoom {
    pub dir: SplitDir,
    pub area: Area,
    /// The first child's size along the split, and the least and most it may take.
    pub a: f64,
    pub a_min: f64,
    pub a_max: f64,
    /// What both children share.
    pub free: f64,
}

/// A laid-out tree: each tile's box, and each split's room in the order [`set_share`] counts.
#[derive(Debug, Clone, PartialEq)]
pub struct Laid<T> {
    pub tiles: Vec<(T, Area)>,
    pub splits: Vec<SplitRoom>,
}

pub fn min_w<T>(n: &TileTree<T>, m: &Mins<T>) -> f64 {
    match n {
        TileTree::Leaf(t) => (m.w)(t),
        TileTree::Split(s) => {
            let (a, b) = (min_w(&s.a, m), min_w(&s.b, m));
            match s.dir {
                SplitDir::Row => a + m.gap + b,
                SplitDir::Column => a.max(b),
            }
        }
    }
}

pub fn min_h<T>(n: &TileTree<T>, m: &Mins<T>) -> f64 {
    match n {
        TileTree::Leaf(t) => (m.h)(t),
        TileTree::Split(s) => {
            let (a, b) = (min_h(&s.a, m), min_h(&s.b, m));
            match s.dir {
                SplitDir::Row => a.max(b),
                SplitDir::Column => a + m.gap + b,
            }
        }
    }
}

/// Lay tree `n` out in `area` (`tLay`). A share never takes a child under its minimum.
pub fn lay<T: Copy>(n: &TileTree<T>, area: Area, m: &Mins<T>) -> Laid<T> {
    let mut out = Laid {
        tiles: vec![],
        splits: vec![],
    };
    lay_into(n, area, m, &mut out);
    out
}

fn lay_into<T: Copy>(n: &TileTree<T>, r: Area, m: &Mins<T>, out: &mut Laid<T>) {
    let s = match n {
        TileTree::Leaf(t) => return out.tiles.push((*t, r)),
        TileTree::Split(s) => s,
    };
    let (free, a_min, b_min) = match s.dir {
        SplitDir::Row => (r.w - m.gap, min_w(&s.a, m), min_w(&s.b, m)),
        SplitDir::Column => (r.h - m.gap, min_h(&s.a, m), min_h(&s.b, m)),
    };
    let a_max = a_min.max(free - b_min);
    let a = (free * s.share).clamp(a_min, a_max).round();
    let (ra, gap, rb) = match s.dir {
        SplitDir::Row => (
            Area { w: a, ..r },
            Area {
                x: r.x + a,
                w: m.gap,
                ..r
            },
            Area {
                x: r.x + a + m.gap,
                w: free - a,
                ..r
            },
        ),
        SplitDir::Column => (
            Area { h: a, ..r },
            Area {
                y: r.y + a,
                h: m.gap,
                ..r
            },
            Area {
                y: r.y + a + m.gap,
                h: free - a,
                ..r
            },
        ),
    };
    lay_into(&s.a, ra, m, out);
    lay_into(&s.b, rb, m, out);
    out.splits.push(SplitRoom {
        dir: s.dir,
        area: gap,
        a,
        a_min,
        a_max,
        free,
    });
}

/// Set the share of split `i`, counted as [`Laid::splits`] lists them.
pub fn set_share<T>(n: &mut TileTree<T>, i: usize, share: f64) {
    fn walk<T>(n: &mut TileTree<T>, left: &mut usize, share: f64) -> bool {
        let TileTree::Split(s) = n else {
            return false;
        };
        if walk(&mut s.a, left, share) || walk(&mut s.b, left, share) {
            return true;
        }
        if *left == 0 {
            s.share = share;
            return true;
        }
        *left -= 1;
        false
    }
    walk(n, &mut { i }, share);
}

fn split<T>(dir: SplitDir, share: f64, a: TileTree<T>, b: TileTree<T>) -> TileTree<T> {
    TileTree::Split(Box::new(TileSplit { dir, share, a, b }))
}

/// `new` beside `old` on `side`, with `share` of the room (`tInsert`).
fn beside<T>(old: TileTree<T>, new: T, side: TileSide, share: f64) -> TileTree<T> {
    let new = TileTree::Leaf(new);
    match side {
        TileSide::Left => split(SplitDir::Row, share, new, old),
        TileSide::Right => split(SplitDir::Row, 1. - share, old, new),
        TileSide::Top => split(SplitDir::Column, share, new, old),
        TileSide::Bottom => split(SplitDir::Column, 1. - share, old, new),
    }
}

/// `t` out of tree `n` (`tForget`): what is left, and the place it had (`None` when it was the
/// only tile). Its neighbour takes its room. `w`: the width it had.
pub fn remove<T: Copy + PartialEq>(
    n: TileTree<T>,
    t: T,
    w: f64,
) -> (Option<TileTree<T>>, Option<AwayTile<T>>) {
    let s = match n {
        TileTree::Leaf(k) => return ((k != t).then_some(TileTree::Leaf(k)), None),
        TileTree::Split(s) => *s,
    };
    let away = |rest: &TileTree<T>, first: bool| AwayTile {
        tile: t,
        beside: rest.leaves().into_iter().copied().collect(),
        side: match (s.dir, first) {
            (SplitDir::Row, true) => TileSide::Left,
            (SplitDir::Row, false) => TileSide::Right,
            (SplitDir::Column, true) => TileSide::Top,
            (SplitDir::Column, false) => TileSide::Bottom,
        },
        share: if first { s.share } else { 1. - s.share },
        w,
    };
    if s.a == TileTree::Leaf(t) {
        let left = away(&s.b, true);
        return (Some(s.b), Some(left));
    }
    if s.b == TileTree::Leaf(t) {
        let left = away(&s.a, false);
        return (Some(s.a), Some(left));
    }
    // It is further down (or not here at all): neither side can become empty.
    let (a, left_a) = remove(s.a, t, w);
    let (b, left_b) = remove(s.b, t, w);
    let rest = match (a, b) {
        (Some(a), Some(b)) => Some(split(s.dir, s.share, a, b)),
        (a, b) => a.or(b),
    };
    (rest, left_a.or(left_b))
}

/// The tile `m` remembers goes back beside the tiles it left, if they still stand together
/// (`tRecall`). False: they do not, and the tree is as it was.
pub fn recall<T: Copy + Eq + Hash>(n: &mut TileTree<T>, m: &AwayTile<T>) -> bool {
    let want: std::collections::HashSet<T> = m.beside.iter().copied().collect();
    let here = n.leaves();
    if here.len() == want.len() && here.iter().all(|t| want.contains(t)) {
        let old = n.clone();
        *n = beside(old, m.tile, m.side, m.share);
        return true;
    }
    match n {
        TileTree::Leaf(_) => false,
        TileTree::Split(s) => recall(&mut s.a, m) || recall(&mut s.b, m),
    }
}

/// Shares for tiles that keep their widths in px (`tFixW`); returns the tree's whole width.
fn fix_widths<T: Copy + Eq + Hash>(n: &mut TileTree<T>, width: &HashMap<T, f64>, gap: f64) -> f64 {
    match n {
        TileTree::Leaf(t) => width[t],
        TileTree::Split(s) => {
            let a = fix_widths(&mut s.a, width, gap);
            let b = fix_widths(&mut s.b, width, gap);
            match s.dir {
                SplitDir::Row => {
                    s.share = a / (a + b);
                    a + b + gap
                }
                SplitDir::Column => a.max(b),
            }
        }
    }
}

/// Tile `t` joins the row (`tAddTop`): the Views window last, a branch before it.
fn join(tree: Option<TileTree<SectionTile>>, t: SectionTile) -> TileTree<SectionTile> {
    let new = TileTree::Leaf(t);
    let Some(tree) = tree else {
        return new;
    };
    let views = TileTree::Leaf(SectionTile::Views);
    if t != SectionTile::Views {
        if tree == views {
            return split(SplitDir::Row, 0.5, new, views);
        }
        if let TileTree::Split(s) = &tree
            && s.dir == SplitDir::Row
            && s.b == views
        {
            let TileTree::Split(s) = tree else {
                unreachable!("matched a split above")
            };
            let s = *s;
            return split(
                SplitDir::Row,
                s.share,
                split(SplitDir::Row, 0.5, s.a, new),
                views,
            );
        }
    }
    split(SplitDir::Row, 0.5, tree, new)
}

// ---------------------------------------------------------------- the section

/// Fit stored layout `s` to what is open now.
pub fn settle(s: &SectionLayout, home: &Home, open: &Open) -> SectionLayout {
    let mut s = s.clone();
    if open.views {
        // With Views in it the window lives and goes with them.
        s.views_open = false;
    }
    let mins = tile_mins(s.views_folded);
    let mut width: HashMap<SectionTile, f64> = match &s.tree {
        Some(t) => (lay(t, tiles_area(&s, open.head()), &mins).tiles.iter())
            .map(|(t, r)| (*t, r.w))
            .collect(),
        None => HashMap::new(),
    };
    let tiles = open.tiles(&s);
    let mut resized = false;

    let gone: Vec<SectionTile> = (s.tree.iter().flat_map(|t| t.leaves()))
        .filter(|t| !tiles.contains(t))
        .copied()
        .collect();
    for t in gone {
        let Some(tree) = s.tree.take() else {
            break;
        };
        let (rest, away) = remove(tree, t, width[&t]);
        // A tile beside its neighbour takes its width with it; a stacked one leaves its room.
        resized |=
            (away.as_ref()).is_none_or(|a| matches!(a.side, TileSide::Left | TileSide::Right));
        s.tree = rest;
        s.away.retain(|a| a.tile != t);
        s.away.extend(away);
    }
    let here = |s: &SectionLayout, t: SectionTile| {
        (s.tree.as_ref()).is_some_and(|tree| tree.leaves().contains(&&t))
    };
    for t in tiles {
        if here(&s, t) {
            continue;
        }
        let at = s.away.iter().position(|a| a.tile == t);
        let memory = at.map(|i| s.away.remove(i));
        if let (Some(tree), Some(m)) = (&mut s.tree, &memory)
            && recall(tree, m)
        {
            width.insert(t, m.w);
            resized |= matches!(m.side, TileSide::Left | TileSide::Right);
            continue;
        }
        let first = match t {
            SectionTile::Branch(_) => s.chat_w,
            SectionTile::Views => home.views_w,
        };
        width.insert(t, first);
        s.tree = Some(join(s.tree.take(), t));
        resized = true;
    }
    if resized {
        let beside = (s.tree.as_mut()).map_or(0., |t| GAP + fix_widths(t, &width, GAP));
        s.w = s.chat_w + beside + 2. * PAD;
    }
    // Never under what its tiles need: the section grows instead.
    if let Some(tree) = &s.tree {
        let (w, h) = (min_w(tree, &mins), min_h(tree, &mins));
        s.w = s.w.max(CHAT_MIN_W + GAP + w + 2. * PAD);
        s.h = s.h.max(h + open.head() + PAD);
        s.chat_w = (s.chat_w.round()).clamp(CHAT_MIN_W, s.w - 2. * PAD - GAP - w);
    } else {
        s.chat_w = s.w - 2. * PAD;
    }
    s
}

/// Where the tiles beside the chat go, the tiles starting `head` under the section's top.
fn tiles_area(s: &SectionLayout, head: f64) -> Area {
    Area {
        x: s.x + PAD + if s.flipped { 0. } else { s.chat_w + GAP },
        y: s.y + head,
        w: s.w - 2. * PAD - GAP - s.chat_w,
        h: s.h - head - PAD,
    }
}

/// A gutter the pointer can drag: the room between two neighbours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gutter {
    pub which: GutterId,
    pub dir: SplitDir,
    pub rect: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GutterId {
    /// Between the chat and the rest.
    Chat,
    /// Between the two children of a split (its place in [`Laid::splits`]).
    Split(usize),
}

/// A settled section as it is drawn (canvas px).
#[derive(Debug, Clone, PartialEq)]
pub struct Solved {
    /// The section's box; its folder tab stands above it.
    pub frame: Rect,
    /// The chat's tile. A tile's box starts with its folder tab.
    pub chat: Rect,
    pub tiles: Vec<(SectionTile, Rect)>,
    pub gutters: Vec<Gutter>,
}

impl Solved {
    pub fn tile(&self, t: SectionTile) -> Option<Rect> {
        self.tiles.iter().find(|(k, _)| *k == t).map(|(_, r)| *r)
    }
}

/// The rects of settled layout `s`.
pub fn solve(s: &SectionLayout, open: &Open) -> Solved {
    let head = open.head();
    let area = tiles_area(s, head);
    let chat = Area {
        x: s.x + PAD + if s.flipped { area.w + GAP } else { 0. },
        y: area.y,
        w: s.chat_w,
        h: area.h,
    };
    // Between two columns the gutter starts under their tabs.
    let under_tabs = |r: Area| Area {
        y: r.y + TAB,
        h: r.h - TAB,
        ..r
    };
    let mut out = Solved {
        frame: Area {
            x: s.x,
            y: s.y,
            w: s.w,
            h: s.h,
        }
        .into(),
        chat: chat.into(),
        tiles: vec![],
        gutters: vec![],
    };
    out.frame.h = frame(s).h;
    let Some(tree) = (s.tree.as_ref()).filter(|_| !s.folded) else {
        return out;
    };
    let laid = lay(tree, area, &tile_mins(s.views_folded));
    out.tiles = (laid.tiles.into_iter())
        .map(|(t, mut r)| {
            if t == SectionTile::Views && s.views_folded {
                r.h = VIEWS_FOLDED_H;
            }
            (t, r.into())
        })
        .collect();
    out.gutters.push(Gutter {
        which: GutterId::Chat,
        dir: SplitDir::Row,
        rect: under_tabs(Area {
            x: if s.flipped {
                area.x + area.w
            } else {
                area.x - GAP
            },
            w: GAP,
            ..area
        })
        .into(),
    });
    out.gutters
        .extend(laid.splits.iter().enumerate().map(|(i, p)| {
            Gutter {
                which: GutterId::Split(i),
                dir: p.dir,
                rect: match p.dir {
                    SplitDir::Row => under_tabs(p.area),
                    SplitDir::Column => p.area,
                }
                .into(),
            }
        }));
    out
}

// ---------------------------------------------------------------- gestures

/// `s` (as pressed) with gutter `g` moved by `(dx, dy)` canvas px.
pub fn drag_gutter(
    s: &SectionLayout,
    open: &Open,
    g: GutterId,
    (dx, dy): (f64, f64),
) -> SectionLayout {
    let mut s = s.clone();
    let mins = tile_mins(s.views_folded);
    let area = tiles_area(&s, open.head());
    let Some(tree) = &mut s.tree else {
        return s;
    };
    match g {
        GutterId::Chat => {
            let most = (s.w - 2. * PAD - GAP - min_w(tree, &mins)).max(CHAT_MIN_W);
            let dx = if s.flipped { -dx } else { dx };
            s.chat_w = (s.chat_w + dx).round().clamp(CHAT_MIN_W, most);
        }
        GutterId::Split(i) => {
            let laid = lay(tree, area, &mins);
            if let Some(p) = laid.splits.get(i) {
                let d = match p.dir {
                    SplitDir::Row => dx,
                    SplitDir::Column => dy,
                };
                set_share(tree, i, (p.a + d).clamp(p.a_min, p.a_max) / p.free);
            }
        }
    }
    s
}

/// `s` (as pressed) with its right edge moved by `dx` and its bottom edge by `dy`, not under what
/// its tiles need (`tMin`); the chat keeps its part of the width.
pub fn drag_edges(s: &SectionLayout, open: &Open, (dx, dy): (f64, f64)) -> SectionLayout {
    let mut s = s.clone();
    let mins = tile_mins(s.views_folded);
    let (w, h) = (s.tree.as_ref()).map_or((0., 0.), |t| (GAP + min_w(t, &mins), min_h(t, &mins)));
    let part = s.chat_w / (s.w - 2. * PAD);
    s.w = (s.w + dx).round().max(CHAT_MIN_W + w + 2. * PAD);
    s.h = (s.h + dy)
        .round()
        .max(INNER_MIN_H.max(h) + open.head() + PAD);
    s.chat_w = ((s.w - 2. * PAD) * part).round();
    settled_width(&mut s, w);
    s
}

/// Keep the chat's column between its minimum and what leaves the other tiles theirs
/// (`beside`: their least width with the gap, 0 alone).
fn settled_width(s: &mut SectionLayout, beside: f64) {
    let inner = s.w - 2. * PAD;
    s.chat_w = s.chat_w.clamp(CHAT_MIN_W.min(inner), inner - beside);
}

/// What a held tile is dropped onto: the chat, or another tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Onto {
    Chat,
    Tile(SectionTile),
}

/// Which of `cands` the pointer at `at` points to and which of its edges is nearest
/// (`dropSide`): the nearest box (0 when inside), then the nearest of its four edges, in the
/// order left, right, top, bottom on a tie. `None` while the pointer is on `own`, the held
/// tile's place (it stays).
pub fn drop_side(cands: &[(Onto, Rect)], at: (f32, f32), own: Rect) -> Option<(Onto, TileSide)> {
    let inside = |r: Rect| r.x <= at.0 && at.0 <= r.x + r.w && r.y <= at.1 && at.1 <= r.y + r.h;
    if inside(own) {
        return None;
    }
    let mut best = None;
    let mut best_d = f32::INFINITY;
    for &(k, r) in cands.iter().filter(|(_, r)| r.w > 0. && r.h > 0.) {
        let dx = (r.x - at.0).max(0.).max(at.0 - r.x - r.w);
        let dy = (r.y - at.1).max(0.).max(at.1 - r.y - r.h);
        let d = dx * dx + dy * dy;
        if d >= best_d {
            continue;
        }
        best_d = d;
        let nx = ((at.0 - r.x) / r.w).clamp(0., 1.);
        let ny = ((at.1 - r.y) / r.h).clamp(0., 1.);
        let m = nx.min(1. - nx).min(ny).min(1. - ny);
        let side = if m == nx {
            TileSide::Left
        } else if m == 1. - nx {
            TileSide::Right
        } else if m == ny {
            TileSide::Top
        } else {
            TileSide::Bottom
        };
        best = Some((k, side));
    }
    best
}

/// Tree `n` with leaf `at` split to hold `new` on `side` of it, half each (`tInsert`).
fn insert_at<T: Copy + PartialEq>(n: TileTree<T>, at: T, new: T, side: TileSide) -> TileTree<T> {
    match n {
        TileTree::Leaf(k) if k == at => beside(TileTree::Leaf(k), new, side, 0.5),
        TileTree::Leaf(k) => TileTree::Leaf(k),
        TileTree::Split(s) => {
            let s = *s;
            split(
                s.dir,
                s.share,
                insert_at(s.a, at, new, side),
                insert_at(s.b, at, new, side),
            )
        }
    }
}

/// `tree` with tile `t` taken out and put on `side` of `onto` (`tMove`). Onto the chat it takes
/// the first place beside it, half the room: the row's first tile (its last when the section is
/// flipped, so it still stands next to the chat). `None` when that changes nothing.
pub fn move_tile(
    tree: &TileTree<SectionTile>,
    t: SectionTile,
    onto: Onto,
    side: TileSide,
    flipped: bool,
) -> Option<TileTree<SectionTile>> {
    let (rest, _) = remove(tree.clone(), t, 0.);
    let moved = match (onto, rest) {
        (Onto::Chat, None) => TileTree::Leaf(t),
        (Onto::Chat, Some(rest)) if flipped => split(SplitDir::Row, 0.5, rest, TileTree::Leaf(t)),
        (Onto::Chat, Some(rest)) => split(SplitDir::Row, 0.5, TileTree::Leaf(t), rest),
        (Onto::Tile(k), Some(rest)) => insert_at(rest, k, t, side),
        (Onto::Tile(_), None) => return None,
    };
    (moved != *tree).then_some(moved)
}

/// Tile `t` of section `d` held with the pointer at `at` (canvas px): the layout a drop there
/// gives and the box the tile takes in it (the see-through landing box), or `None` when the
/// drop changes nothing.
pub fn tile_drop(d: &Drawn, t: SectionTile, at: (f32, f32)) -> Option<(SectionLayout, Rect)> {
    let s = &d.layout;
    let tree = s.tree.as_ref().filter(|_| !s.folded)?;
    let now = solve(s, &d.open);
    let own = now.tile(t)?;
    let cands: Vec<(Onto, Rect)> = std::iter::once((Onto::Chat, now.chat))
        .chain(
            (now.tiles.iter())
                .filter(|(k, _)| *k != t)
                .map(|&(k, r)| (Onto::Tile(k), r)),
        )
        .collect();
    let (onto, side) = drop_side(&cands, at, own)?;
    let side = if onto == Onto::Chat {
        TileSide::Right
    } else {
        side
    };
    let moved = move_tile(tree, t, onto, side, s.flipped)?;
    let new = settle(
        &SectionLayout {
            tree: Some(moved),
            ..s.clone()
        },
        &d.home,
        &d.open,
    );
    let mark = solve(&new, &d.open).tile(t)?;
    Some((new, mark))
}

/// The main chat of section `d` held by its tab with the pointer at `at` (canvas px): past the
/// section's middle it goes to that end of the row. The flip a drop there gives and the box the
/// chat takes then, or `None` (it stays: the pointer is on its own half, or off the section).
pub fn chat_drop(d: &Drawn, at: (f32, f32)) -> Option<(bool, Rect)> {
    let s = &d.layout;
    let f = frame(s);
    let inside = f.x <= at.0 && at.0 <= f.x + f.w && f.y <= at.1 && at.1 <= f.y + f.h;
    let want = at.0 > f.x + f.w / 2.;
    if s.tree.is_none() || s.folded || !inside || want == s.flipped {
        return None;
    }
    let head = d.open.head();
    let inner = s.w - 2. * PAD;
    let mark = Area {
        x: s.x + PAD + if want { inner - s.chat_w } else { 0. },
        y: s.y + head,
        w: s.chat_w,
        h: s.h - head - PAD,
    };
    Some((want, mark.into()))
}

/// What a held tile or chat shows while it is dragged (`UiState::section_drop`).
#[derive(Debug, Clone, PartialEq)]
pub struct SectionDrop {
    /// The section's chat.
    pub root: NodeId,
    pub held: Held,
    /// The see-through box where it would land; `None`: a drop here changes nothing.
    pub mark: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Held {
    /// A branch tile, by its window, drawn this far (canvas px) from its place.
    Tile(WinId, (f32, f32)),
    /// The main chat by its tab: it dims where it is.
    Chat,
    /// The Views window by its tab: it dims where it is, and a blob follows the pointer.
    Views,
}

// ---------------------------------------------------------------- the canvas's sections

/// A chat's section as drawn: what gestures start from.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub id: SectionId,
    /// The settled layout (its `root` is the chat; 0: the empty project's "New chat").
    pub layout: SectionLayout,
    pub home: Home,
    pub open: Open,
    /// Windows of all the chat's drawn Views, the ones standing free too.
    pub views: Vec<WinId>,
}

impl Drawn {
    pub fn frame(&self) -> Rect {
        frame(&self.layout)
    }

    /// The tiles open in it, whatever their order.
    pub fn same_tiles(&self, other: &Drawn) -> bool {
        let set = |d: &Drawn| -> std::collections::HashSet<SectionTile> {
            d.open.tiles(&d.layout).into_iter().collect()
        };
        set(self) == set(other)
    }
}

/// The box of section `now` when its tiles are not the ones it had in `was` (a tile came or
/// went: UX page `refit`), so the camera can fit it; `None` when they are the same, or its chat
/// was not drawn before.
pub fn refitted(was: &[Drawn], now: &Drawn) -> Option<Rect> {
    let before = was.iter().find(|w| w.layout.root == now.layout.root)?;
    (!before.same_tiles(now)).then(|| now.frame())
}

/// The box of the selected chat's section `now` when the chats on the canvas changed (one was
/// made, reopened or closed: UX page `fitChat(C, true)`), so the camera can show it at the zoom
/// the user holds. `None` for the same chats, and while no real chat was drawn before (opening a
/// canvas keeps its saved camera).
pub fn chats_changed(was: &[Drawn], all: &[Drawn], now: &Drawn) -> Option<Rect> {
    let roots = |d: &[Drawn]| -> BTreeSet<NodeId> {
        (d.iter().map(|s| s.layout.root))
            .filter(|&r| r != NO_CHAT)
            .collect()
    };
    let (before, after) = (roots(was), roots(all));
    let closed = !before.is_subset(&after);
    let opened = !before.contains(&now.layout.root);
    (!before.is_empty() && (closed || opened)).then(|| now.frame())
}

/// Where a newly made chat's section `new` goes: `GAP_BELOW` under the lowest of `others` (the
/// other chats' sections, closed ones too), at their left edge (UX page `placeBelow`). It is
/// placed once and stored; `None` with no other chat.
pub fn below(new: &SectionLayout, others: &[SectionLayout]) -> Option<SectionLayout> {
    let frames = || others.iter().filter(|s| s.root != new.root).map(frame);
    let x = frames().map(|r| r.x).reduce(f32::min)?;
    let bottom = frames().map(|r| r.y + r.h).reduce(f32::max)?;
    Some(SectionLayout {
        x: f64::from(x),
        y: f64::from(layout::next_top(bottom)),
        ..new.clone()
    })
}

/// A section's box: its tab and a strip while it is folded (`SFOLD_H`; its stored height is the
/// one it unfolds to).
pub fn frame(s: &SectionLayout) -> Rect {
    Rect {
        x: s.x as f32,
        y: s.y as f32,
        w: s.w as f32,
        h: if s.folded { FOLDED_H } else { s.h } as f32,
    }
}

/// The sections of `all` that must move so no two boxes are closer than `relax::GAP`, at their
/// new places, when `changed` is how one of them is now. `mover` never yields.
pub fn pushed(
    all: &[Drawn],
    changed: Option<&SectionLayout>,
    mover: Option<Mover>,
) -> Vec<SectionLayout> {
    let now = |d: &Drawn| match changed {
        Some(c) if c.root == d.layout.root => c.clone(),
        _ => d.layout.clone(),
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

/// `layout` with sections `new` stored, each in the place of the one its chat had.
pub fn store(layout: &CanvasLayout, new: &[SectionLayout]) -> CanvasLayout {
    let mut out = layout.clone();
    for s in new {
        match out.sections.iter_mut().find(|o| o.root == s.root) {
            Some(o) => *o = s.clone(),
            None => out.sections.push(s.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: NodeId = 1;
    const B1: SectionTile = SectionTile::Branch(2);
    const B2: SectionTile = SectionTile::Branch(3);
    const VIEWS: SectionTile = SectionTile::Views;

    fn home() -> Home {
        Home::new((860., 900.), false)
    }
    fn first() -> SectionLayout {
        home().layout(ROOT, (368., 112.))
    }
    fn open(branches: &[i64], views: bool) -> Open {
        Open {
            branches: branches.to_vec(),
            views,
            strip_h: 0.,
        }
    }
    fn settled(o: &Open) -> SectionLayout {
        settle(&first(), &home(), o)
    }
    fn xywh(r: Rect) -> (f32, f32, f32, f32) {
        (r.x, r.y, r.w, r.h)
    }
    /// Each tile and its width, left to right.
    fn widths(s: &SectionLayout, o: &Open) -> Vec<(SectionTile, f32)> {
        (solve(s, o).tiles.iter()).map(|(t, r)| (*t, r.w)).collect()
    }

    /// A chat alone fills its section: 14 at the sides and below, 12 above.
    #[test]
    fn a_chat_alone_fills_its_section() {
        let o = open(&[], false);
        let r = solve(&settled(&o), &o);
        assert_eq!(xywh(r.frame), (368., 112., 888., 926.));
        assert_eq!(xywh(r.chat), (382., 124., 860., 900.));
        assert!(r.tiles.is_empty() && r.gutters.is_empty());
    }

    /// C23: the chat, two branches and the Views window stand in one row, 14 apart.
    #[test]
    fn main_two_branches_and_views_stand_in_a_row() {
        let o = open(&[2, 3], true);
        let s = settled(&o);
        let r = solve(&s, &o);
        assert_eq!(xywh(r.chat), (382., 124., 860., 900.));
        assert_eq!(
            r.tiles
                .iter()
                .map(|(t, r)| (*t, xywh(*r)))
                .collect::<Vec<_>>(),
            [
                (B1, (1256., 124., 860., 900.)),
                (B2, (2130., 124., 860., 900.)),
                (VIEWS, (3004., 124., 620., 900.)),
            ]
        );
        assert_eq!(
            r.frame.w,
            14. + 860. + 14. + 860. + 14. + 860. + 14. + 620. + 14.
        );
        // One gutter per neighbour pair, under the tabs.
        let mut xs: Vec<f32> = r.gutters.iter().map(|g| g.rect.x).collect();
        xs.sort_by(f32::total_cmp);
        assert_eq!(xs, [1242., 2116., 2990.]);
        assert!((r.gutters.iter()).all(|g| (g.rect.y, g.rect.w, g.rect.h) == (150., 14., 874.)));
    }

    /// The Views window stays last when a branch opens after it.
    #[test]
    fn a_branch_opens_before_the_views_window() {
        let with_views = settled(&open(&[], true));
        let o = open(&[2, 3], true);
        let s = settle(&with_views, &home(), &o);
        assert_eq!(widths(&s, &o), [(B1, 860.), (B2, 860.), (VIEWS, 620.)]);
    }

    /// A chat that already has Views when it is first laid out shares its width with them.
    #[test]
    fn a_chat_that_starts_with_views_is_narrower() {
        let home = Home::new((860., 900.), true);
        let o = open(&[], true);
        let s = settle(&home.layout(ROOT, (0., 0.)), &home, &o);
        assert_eq!(solve(&s, &o).chat.w, 777.);
        assert_eq!(widths(&s, &o), [(VIEWS, 703.)]);
        // A small chat with Views still gets 300 px of height.
        assert_eq!(Home::new((390., 250.), true).h, 300. + HEAD + PAD);
    }

    /// C24: a tile that comes or goes changes the section by its own width, no other tile's.
    #[test]
    fn a_tile_that_comes_or_goes_takes_only_its_own_width() {
        let one = settled(&open(&[2], false));
        assert_eq!(one.w, first().w + 14. + 860.);
        let o = open(&[2, 3], false);
        let two = settle(&one, &home(), &o);
        assert_eq!(two.w, one.w + 14. + 860.);
        assert_eq!(two.chat_w, 860.);
        let o = open(&[3], false);
        let back = settle(&two, &home(), &o);
        assert_eq!((back.w, back.chat_w), (one.w, 860.));
        assert_eq!(widths(&back, &o), [(B2, 860.)]);
        assert_eq!(settle(&two, &home(), &open(&[], false)).w, first().w);
    }

    /// C24: a section too small for its tiles' minimums grows to them.
    #[test]
    fn minimums_grow_the_section() {
        let mut s = home().layout(ROOT, (0., 0.));
        (s.w, s.h, s.chat_w) = (500., 300., 472.);
        s.tree = Some(split(
            SplitDir::Column,
            0.5,
            TileTree::Leaf(B1),
            TileTree::Leaf(VIEWS),
        ));
        let o = open(&[2], true);
        let s = settle(&s, &home(), &o);
        assert_eq!(s.w, 390. + 14. + 390. + 28.);
        assert_eq!(s.h, 440. + 14. + 200. + 26.);
        let r = solve(&s, &o);
        assert_eq!(r.chat.w, 390.);
        assert_eq!((r.tiles[0].1.h, r.tiles[1].1.h), (440., 200.));
    }

    /// C25: a tile that left comes back beside the same neighbour, on its side, at its width.
    #[test]
    fn a_tile_comes_back_where_it_was() {
        let o = open(&[2, 3], true);
        let mut s = settled(&o);
        // B1 | B2 to 1000 | 720, then B2 goes and comes back.
        s = drag_gutter(&s, &o, GutterId::Split(0), (140., 0.));
        let before = widths(&s, &o);
        assert_eq!(before, [(B1, 1000.), (B2, 720.), (VIEWS, 620.)]);
        let without = settle(&s, &home(), &open(&[2], true));
        assert_eq!(without.away.len(), 1);
        let again = settle(&without, &home(), &o);
        assert_eq!(widths(&again, &o), before);
        assert_eq!((again.w, again.chat_w), (s.w, s.chat_w));
        assert!(again.away.is_empty());
    }

    /// C25: a stacked tile leaves its room to the other and takes its share back.
    #[test]
    fn a_stacked_tile_gives_and_takes_its_share() {
        let mut s = first();
        (s.w, s.h) = (1762., 1226.);
        s.tree = Some(split(
            SplitDir::Column,
            0.6,
            TileTree::Leaf(B1),
            TileTree::Leaf(VIEWS),
        ));
        let o = open(&[2], true);
        let before = solve(&settle(&s, &home(), &o), &o);
        let folded = settle(&s, &home(), &open(&[2], false));
        assert_eq!((folded.w, folded.h), (s.w, s.h));
        assert_eq!(solve(&folded, &open(&[2], false)).tiles[0].1.h, 1200.);
        assert_eq!(solve(&settle(&folded, &home(), &o), &o), before);
    }

    /// C25: when its neighbours are gone too, a tile joins the row instead.
    #[test]
    fn a_tile_without_its_neighbour_joins_the_row() {
        let s = settle(&settled(&open(&[2, 3], false)), &home(), &open(&[2], false));
        let o = open(&[3, 4], false);
        let s = settle(&s, &home(), &o);
        assert_eq!(s.tree.as_ref().unwrap().leaves().len(), 2);
        assert_eq!(s.w, 3. * 860. + 2. * 14. + 28.);
    }

    /// C27: the chat's gutter moves the border between the chat and the rest, to their minimums.
    #[test]
    fn the_chat_gutter_shares_the_width() {
        let o = open(&[2], false);
        let s = settled(&o);
        let d = drag_gutter(&s, &o, GutterId::Chat, (-100., 30.));
        assert_eq!((d.chat_w, d.w), (760., s.w));
        assert_eq!(widths(&d, &o), [(B1, 960.)]);
        let least = drag_gutter(&s, &o, GutterId::Chat, (-9e3, 0.));
        assert_eq!(least.chat_w, 390.);
        let most = drag_gutter(&s, &o, GutterId::Chat, (9e3, 0.));
        assert_eq!(widths(&most, &o), [(B1, 390.)]);
    }

    /// C27: a split's gutter keeps its children's sum and their minimums, in both directions.
    #[test]
    fn a_split_gutter_shares_two_tiles() {
        let o = open(&[2, 3], false);
        let s = settled(&o);
        let d = drag_gutter(&s, &o, GutterId::Split(0), (9e3, 0.));
        assert_eq!(widths(&d, &o), [(B1, 1330.), (B2, 390.)]);
        let mut s = s;
        s.h = 1226.;
        s.tree = Some(split(
            SplitDir::Column,
            0.5,
            TileTree::Leaf(B1),
            TileTree::Leaf(B2),
        ));
        let d = drag_gutter(&s, &o, GutterId::Split(0), (0., 50.));
        let r = solve(&d, &o);
        assert_eq!((r.tiles[0].1.h, r.tiles[1].1.h), (643., 543.));
        assert_eq!(r.gutters[1].dir, SplitDir::Column);
        assert_eq!(xywh(r.gutters[1].rect), (1256., 767., 1734., 14.));
    }

    /// C28: an edge scales every tile and stops at what they need.
    #[test]
    fn an_edge_scales_the_tiles() {
        let o = open(&[2], false);
        let s = settled(&o);
        let d = drag_edges(&s, &o, (-400., 100.));
        assert_eq!((d.w, d.h), (s.w - 400., s.h + 100.));
        // The chat keeps its part of the inner width, gap included: 860 / 1734 of 1334.
        assert_eq!(solve(&d, &o).chat.w, 662.);
        assert_eq!(widths(&d, &o), [(B1, 658.)]);
        let least = drag_edges(&s, &o, (-9e3, -9e3));
        assert_eq!((least.w, least.h), (390. + 14. + 390. + 28., 440. + 26.));
        let alone = drag_edges(&first(), &open(&[], false), (-9e3, -9e3));
        assert_eq!((alone.w, alone.h, alone.chat_w), (418., 276., 390.));
    }

    /// C29: the default puts every tile back in the row at its first size, the chat first.
    #[test]
    fn the_default_layout_undoes_every_arrangement() {
        let o = open(&[2, 3], true);
        let mut s = settled(&o);
        s = drag_gutter(&s, &o, GutterId::Split(1), (200., 0.));
        s = drag_edges(&s, &o, (300., -200.));
        (s.flipped, s.views_folded) = (true, true);
        (s.x, s.y) = (50., 60.);
        let d = settle(&home().reset(&s), &home(), &o);
        assert_eq!((d.x, d.y, d.w, d.h), (50., 60., settled(&o).w, 926.));
        assert_eq!(widths(&d, &o), [(B1, 860.), (B2, 860.), (VIEWS, 620.)]);
        assert!(!d.flipped && d.views_folded);
    }

    /// Flipped: the chat is the right column, and its gutter follows the pointer.
    #[test]
    fn a_flipped_section_has_the_chat_right() {
        let o = open(&[2], false);
        let mut s = settled(&o);
        s.flipped = true;
        let r = solve(&s, &o);
        assert_eq!((r.tiles[0].1.x, r.chat.x), (382., 1256.));
        assert_eq!(r.gutters[0].rect.x, 1242.);
        let d = drag_gutter(&s, &o, GutterId::Chat, (100., 0.));
        assert_eq!(solve(&d, &o).gutters[0].rect.x, 1342.);
        assert_eq!(d.chat_w, 760.);
    }

    /// The Views window folded is its tab and a strip; unfolded it has its size again.
    #[test]
    fn a_folded_views_window_is_a_strip() {
        let o = open(&[], true);
        let mut s = settled(&o);
        s.views_folded = true;
        assert_eq!(solve(&s, &o).tile(VIEWS).unwrap().h, 48.);
        s.views_folded = false;
        assert_eq!(solve(&s, &o).tile(VIEWS).unwrap().h, 900.);
    }

    /// P4: an open Views window without a View is a tile; its first View takes it over.
    #[test]
    fn an_empty_views_window_stays_until_it_has_a_view() {
        let mut s = first();
        s.views_open = true;
        let empty = settle(&s, &home(), &open(&[], false));
        assert_eq!(empty.tree, Some(TileTree::Leaf(VIEWS)));
        let used = settle(&empty, &home(), &open(&[], true));
        assert!(!used.views_open);
        assert_eq!(settle(&used, &home(), &open(&[], false)).tree, None);
    }

    /// The subagent strip pushes the tiles down inside the same box.
    #[test]
    fn the_subagent_strip_stands_above_the_tiles() {
        let mut o = open(&[2], false);
        o.strip_h = 30.;
        let r = solve(&settled(&o), &o);
        assert_eq!((r.chat.y, r.chat.h), (154., 870.));
        assert_eq!((r.tiles[0].1.y, r.frame.h), (154., 926.));
    }

    fn drawn(s: SectionLayout, o: Open) -> Drawn {
        Drawn {
            id: crate::canvas::layout::MAIN,
            layout: s,
            home: home(),
            open: o,
            views: vec![],
        }
    }

    /// C32: folded, the section is its tab on a 56 px strip with no tiles or gutters; it keeps the
    /// height it unfolds to.
    #[test]
    fn a_folded_section_is_a_56_px_strip() {
        let o = open(&[2], true);
        let mut s = settled(&o);
        s.folded = true;
        let r = solve(&s, &o);
        assert_eq!(xywh(r.frame), (368., 112., s.w as f32, 56.));
        assert!(r.tiles.is_empty() && r.gutters.is_empty());
        assert_eq!(frame(&s).h, 56.);
        assert_eq!(settle(&s, &home(), &o).h, 926., "the stored height stays");
        assert_eq!(drawn(s.clone(), o.clone()).frame().h, 56.);
        s.folded = false;
        assert_eq!(solve(&s, &o).frame.h, 926.);
    }

    /// C34 (`dropSide`): the nearest box, then its nearest edge; nothing on the tile's own place.
    #[test]
    fn the_nearest_edge_of_the_nearest_tile_takes_the_drop() {
        let r = |x: f32| Rect {
            x,
            y: 0.,
            w: 100.,
            h: 200.,
        };
        let cands = [(Onto::Chat, r(0.)), (Onto::Tile(B1), r(200.))];
        let own = r(400.);
        assert_eq!(drop_side(&cands, (450., 50.), own), None);
        assert_eq!(
            drop_side(&cands, (10., 100.), own),
            Some((Onto::Chat, TileSide::Left))
        );
        assert_eq!(
            drop_side(&cands, (290., 100.), own),
            Some((Onto::Tile(B1), TileSide::Right))
        );
        assert_eq!(
            drop_side(&cands, (250., 5.), own),
            Some((Onto::Tile(B1), TileSide::Top))
        );
        assert_eq!(
            drop_side(&cands, (250., 195.), own),
            Some((Onto::Tile(B1), TileSide::Bottom))
        );
        // Off every box: the nearest one, clamped to its edge.
        assert_eq!(
            drop_side(&cands, (330., 100.), own),
            Some((Onto::Tile(B1), TileSide::Right))
        );
    }

    /// C34 (`tMove`): onto a tile it splits that tile on the side; onto the chat it goes first
    /// beside the chat (last when flipped); a move that changes nothing is none.
    #[test]
    fn a_tile_moves_beside_another_or_next_to_the_chat() {
        let row = |a, b| split(SplitDir::Row, 0.5, TileTree::Leaf(a), TileTree::Leaf(b));
        let t = row(B1, B2);
        assert_eq!(
            move_tile(&t, B2, Onto::Chat, TileSide::Right, false),
            Some(row(B2, B1))
        );
        assert_eq!(move_tile(&t, B1, Onto::Chat, TileSide::Left, false), None);
        assert_eq!(
            move_tile(&t, B1, Onto::Chat, TileSide::Right, true),
            Some(row(B2, B1))
        );
        assert_eq!(
            move_tile(&t, B1, Onto::Tile(B2), TileSide::Bottom, false),
            Some(split(
                SplitDir::Column,
                0.5,
                TileTree::Leaf(B2),
                TileTree::Leaf(B1)
            ))
        );
        assert_eq!(
            move_tile(&t, B1, Onto::Tile(B2), TileSide::Left, false),
            None
        );
    }

    /// C34: the landing box is the place and size the tile takes after the drop.
    #[test]
    fn the_landing_box_is_where_the_tile_lands() {
        let o = open(&[2, 3], false);
        let d = drawn(settled(&o), o.clone());
        let r = solve(&d.layout, &o);
        let b1 = r.tile(B1).unwrap();
        // Onto the lower half of B1's bottom edge: B2 stacks under B1.
        let (new, mark) = tile_drop(&d, B2, (b1.x + b1.w / 2., b1.y + b1.h - 5.)).unwrap();
        assert_eq!(solve(&new, &o).tile(B2), Some(mark));
        // B2's room went to B1 when it left, so the pair stacks across the whole row.
        let b2 = r.tile(B2).unwrap();
        assert_eq!((mark.x, mark.w), (b1.x, b1.w + 14. + b2.w));
        assert!(mark.y > b1.y);
        // On its own place: no drop.
        assert_eq!(tile_drop(&d, B2, (b2.x + 5., b2.y + 5.)), None);
    }

    /// C35: the chat held past the section's middle lands at the other end; on its own half, or
    /// off the section, it stays.
    #[test]
    fn the_chat_lands_at_the_end_the_pointer_is_past_the_middle_of() {
        let o = open(&[2], false);
        let d = drawn(settled(&o), o.clone());
        let f = d.frame();
        let mid = f.x + f.w / 2.;
        assert_eq!(chat_drop(&d, (mid - 10., 500.)), None);
        assert_eq!(chat_drop(&d, (mid + 10., -500.)), None, "off the section");
        let (flipped, mark) = chat_drop(&d, (mid + 10., 500.)).unwrap();
        assert!(flipped);
        let s = SectionLayout {
            flipped,
            ..d.layout.clone()
        };
        assert_eq!(solve(&s, &o).chat, mark);
        let alone = drawn(settled(&open(&[], false)), open(&[], false));
        assert_eq!(
            chat_drop(&alone, (f.x + f.w - 5., 500.)),
            None,
            "nothing to swap with"
        );
    }

    /// Whatever opens, closes and is dragged: tiles stand side by side without a hole, never under
    /// their minimums, and settling twice changes nothing. 400 made-up runs of 24 steps.
    #[test]
    fn any_arrangement_stays_a_tiling() {
        let home = home();
        let mut seed = 7u64;
        let mut roll = move |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for run in 0..400 {
            let mut o = open(&[], false);
            let mut s = settle(&first(), &home, &o);
            for step in 0..24 {
                let by = (roll(1800) as f64 - 900., roll(1800) as f64 - 900.);
                match roll(6) {
                    0 | 1 => {
                        let b = 2 + roll(5) as i64;
                        match o.branches.iter().position(|&x| x == b) {
                            Some(at) => {
                                o.branches.remove(at);
                            }
                            None => o.branches.push(b),
                        }
                    }
                    2 => o.views = !o.views,
                    3 => s = drag_gutter(&s, &o, GutterId::Chat, by),
                    4 => s = drag_gutter(&s, &o, GutterId::Split(roll(5) as usize), by),
                    _ => s = drag_edges(&s, &o, by),
                }
                s = settle(&s, &home, &o);
                let at = format!("run {run} step {step}: {s:?}");
                assert_eq!(settle(&s, &home, &o), s, "{at}");
                let r = solve(&s, &o);
                assert_eq!(
                    r.tiles.len(),
                    o.branches.len() + usize::from(o.views),
                    "{at}"
                );
                let mut right = r.chat.x + r.chat.w;
                for (t, q) in &r.tiles {
                    let least = if *t == VIEWS { 340. } else { 390. };
                    assert!(
                        (q.x - right - 14.).abs() < 0.01 && q.w > least - 0.01,
                        "{t:?} {at}"
                    );
                    right = q.x + q.w;
                }
                assert!((right + 14. - r.frame.x - r.frame.w).abs() < 0.01, "{at}");
            }
        }
    }

    #[test]
    fn a_chat_made_or_closed_is_shown_at_the_held_zoom_but_opening_a_canvas_is_not() {
        let drawn = |root: NodeId| Drawn {
            id: 1,
            layout: home().layout(root, (368., 112.)),
            home: home(),
            open: open(&[], false),
            views: vec![],
        };
        let (a, b) = (drawn(ROOT), drawn(10));
        let both = [a.clone(), b.clone()];
        let one = [a.clone()];
        // Made or reopened.
        assert_eq!(chats_changed(&one, &both, &b), Some(b.frame()));
        // Closed: the chat now selected is shown.
        assert_eq!(chats_changed(&both, &one, &a), Some(a.frame()));
        assert_eq!(chats_changed(&both, &both, &a), None);
        // The canvas being opened, or the empty project's first chat.
        assert_eq!(chats_changed(&[], &one, &a), None);
        assert_eq!(chats_changed(&[drawn(NO_CHAT)], &one, &a), None);
    }

    #[test]
    fn a_new_chat_is_placed_120_under_the_lowest_one_at_the_left_edge() {
        let at = |root, x: f64, y: f64| SectionLayout {
            x,
            y,
            h: 400.,
            ..home().layout(root, (0., 0.))
        };
        let new = at(9, 0., 0.);
        let others = [at(1, 900., 500.), at(2, 300., 100.), new.clone()];
        let got = below(&new, &others).unwrap();
        assert_eq!((got.x, got.y), (300., 1020.));
        assert_eq!(below(&new, std::slice::from_ref(&new)), None);
    }
}
