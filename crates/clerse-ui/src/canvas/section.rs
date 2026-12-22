//! A chat's section: one box that tiles the chat, its open branches, its agents and shells
//! windows and its Views windows (UX page `C.sect`, `tileNow`). Pure geometry over the stored
//! [`SectionLayout`]; no gpui, no model.
//!
//! Two split trees (`canvas::split_tree`) stand side by side. The left column holds the chat as
//! its top tile, full width, with what is stacked below it: nothing goes above the chat or left
//! of it. The other tree holds every tile right of that column. The cards inside a Views window
//! are a third kind of tree (`viewer::panel`).
//!
//! **Widths.** Every tile has its own width (the one it opened with, or was given by hand) and so
//! has the section. What is drawn follows from those only (`fit`): spare room is shared out; when
//! the tiles need more than there is, the ones right of the chat give first, down to their
//! minimums, then the chat; the section grows only by what the minimums lack. So opening something
//! never widens a section that has room, and a tile that goes and comes back finds every width as
//! it was. A chat with nothing beside it has its normal width: the first tile beside it widens it.
//!
//! Two steps, both pure:
//! - [`settle`] fits a layout to what is open now: a tile that is gone leaves (its place is
//!   remembered in `away`), one that is back takes that place, a new one joins the row.
//! - [`solve`] turns the settled layout into rects and gutters.
//!
//! Gestures: [`drag_edges`] and [`drag_gutter`] here, everything that is picked up and put down in
//! `canvas::landing`. They all start from the layout as pressed.

use std::collections::{BTreeSet, HashSet};

use clerse_protocol::{
    AwayTile, CanvasLayout, NodeId, SectionLayout, SectionTile, SectionWas, SplitDir, TileSide,
    TileTree, TileWidth, ViewId, ViewsWindowId,
};

use crate::canvas::layout;
use crate::canvas::relax::{self, ChatSection, Mover};
use crate::canvas::scene::{Rect, SectionId, WinId};
use crate::canvas::split_tree::{
    self, Area, Edge, Giving, Mins, beside, cut, lay, min_h, min_w, move_gutter, own_w, push,
    recall, remove, share_widths, split,
};
use crate::canvas::views_window;
use crate::derive::NO_CHAT;
use crate::viewer::panel::{self, CardLayout, CardTree};

/// Between tiles (`TG`), and between the tiles and the section's edges (`TPAD`).
pub const GAP: f64 = 14.;
pub const PAD: f64 = 14.;
/// Above the tiles, under the section's top edge (`THEAD`).
pub const HEAD: f64 = 12.;
/// The same round a chat [`alone`] (UX page `fitSection`: `m = 28`, and 22 more above).
const ALONE_PAD: f64 = 28.;
const ALONE_HEAD: f64 = 50.;
/// The folder tab every tile starts with (`T_CTAB`).
pub const TAB: f64 = clerse_theme::tokens::TILE_TAB as f64;
/// A chat, a branch and an agents window are at least this wide (`T_CHAT_MIN`) and tall
/// (`minOf`: the chat less than a branch, so the gutter under it moves without growing the
/// section first).
pub const CHAT_MIN_W: f64 = 390.;
pub const CHAT_MIN_H: f64 = 300.;
pub const BRANCH_MIN_H: f64 = 440.;
/// A Views window's least size (`T_COL_MIN`, `T_TILE_MIN`).
pub const VIEWS_MIN_W: f64 = 340.;
pub const VIEWS_MIN_H: f64 = 200.;
/// A section alone with its chat is at least this tall inside (`tMin`).
const INNER_MIN_H: f64 = 250.;
/// Default width for a Views window beside a chat, and the chat's part when the section is first
/// laid out with Views already open (`cw0`).
const VIEWS_W: f64 = 620.;
const CHAT_PART: f64 = 0.52;
/// With Views, the default section is at least this tall inside.
const VIEWS_HOME_H: f64 = 300.;
/// Places of tiles that left which a section remembers; the oldest are forgotten.
const AWAY_KEPT: usize = 64;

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

    /// `s` back at its first layout where it stands (`layoutDefault`): every tile in the row and
    /// every card at its first size. The Views windows, their names and stacks stay.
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

/// What is open in a section now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Open {
    /// Its open branches, in the order they join the row: oldest first.
    pub branches: Vec<NodeId>,
    /// Its open agents and shells windows, in the order they opened. One whose branch is not
    /// open is left out ([`Open::tiles`]).
    pub agents: Vec<SectionTile>,
    /// Its open Views that are cards (not loose), oldest first.
    pub views: Vec<ViewId>,
    /// Its cards that are minimised or hidden: their window lives on with them.
    pub resting: Vec<ViewId>,
}

impl Open {
    /// The tiles `s` has besides the chat, in the order new ones join.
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

/// The chat or branch an agents or shells window belongs to.
fn owner(t: SectionTile) -> Option<NodeId> {
    match t {
        SectionTile::Agents(n) | SectionTile::Shells(n) => Some(n),
        _ => None,
    }
}

fn is_views(t: &SectionTile) -> bool {
    matches!(t, SectionTile::Views(_))
}

/// The least sizes of a section's tiles (`TM`).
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

// ---------------------------------------------------------------- own widths

/// Tile `t`'s own width.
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

/// Every tile of `s`, the left column's first (the chat is the very first).
fn leaves(s: &SectionLayout) -> Vec<SectionTile> {
    (s.col.leaves().into_iter())
        .chain(s.tree.iter().flat_map(|t| t.leaves()))
        .copied()
        .collect()
}

pub(super) fn has(s: &SectionLayout, t: SectionTile) -> bool {
    s.col.leaves().contains(&&t) || s.tree.as_ref().is_some_and(|n| n.leaves().contains(&&t))
}

/// The left column's box and the other tiles', starting [`HEAD`] under the section's top.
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

/// Each tile's box.
fn boxes(s: &SectionLayout) -> Vec<(SectionTile, Area)> {
    let (col, right) = areas(s);
    let mut out = lay(&s.col, col, &TILES).tiles;
    if let Some(t) = &s.tree {
        out.extend(lay(t, right, &TILES).tiles);
    }
    out
}

/// The one rule for widths (`tFit`; the module doc has it in words). `had`: a tile stood right of
/// the chat before the change.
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

/// Never lower than what its tiles need: the section grows instead.
fn fit_height(s: &mut SectionLayout) {
    s.h = s.h.max(least_h(s, 0.) + HEAD + PAD);
}

/// The least height inside: the tiles' minimums, a chat alone in its column at least `alone`.
fn least_h(s: &SectionLayout, alone: f64) -> f64 {
    let col = match &s.col {
        TileTree::Leaf(_) => alone,
        n => min_h(n, &TILES).max(alone),
    };
    (s.tree.as_ref()).map_or(col, |t| col.max(min_h(t, &TILES)))
}

// ---------------------------------------------------------------- coming and going

/// Tile `t` leaves; its place is noted (`tLeave`).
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

/// Tile `t` takes the place it left, if what it stood beside still stands together; the last tile
/// that left the chat alone gives the section the width it had, unless the chat's own changed
/// since (`tJoin`, `tRecall`, `tFirst`). True: it is back.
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
        // It stood alone beside the chat's column.
        s.tree = Some(TileTree::Leaf(t));
        return true;
    }
    let in_col = (m.beside.first()).is_some_and(|k| s.col.leaves().contains(&k));
    // A Views window that stood there may be away, or on the other side.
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

/// The place tile `t` left is not kept: it comes back as a new one does.
pub fn forget(s: &mut SectionLayout, t: SectionTile) {
    s.away.retain(|a| a.tile != t);
    forget_old(s);
}

/// Tile `t` joins the row (`tAddTop`): Views windows last, any other tile before them.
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

/// A layout whose trees cannot be drawn (the chat not on top of its column, a tile twice) starts
/// from the chat alone.
fn sound(s: &mut SectionLayout) {
    fn chat_on_top(n: &TileTree<SectionTile>) -> bool {
        match n {
            TileTree::Leaf(t) => *t == SectionTile::Chat,
            TileTree::Split(s) => s.dir == SplitDir::Column && chat_on_top(&s.a),
        }
    }
    let all = leaves(s);
    if !chat_on_top(&s.col) || all.iter().collect::<HashSet<_>>().len() != all.len() {
        s.col = TileTree::Leaf(SectionTile::Chat);
        s.tree = None;
    }
    // What shows has no place to come back to.
    let here = leaves(s);
    s.away.retain(|a| !here.contains(&a.tile));
}

/// Fit layout `s` to what is open now.
pub fn settle(s: &SectionLayout, home: &Home, open: &Open) -> SectionLayout {
    settle_from(s.clone(), s.tree.is_some(), home, open)
}

/// [`settle`] in the middle of a change. `had`: a tile stood right of the chat before it.
pub(super) fn settle_from(
    mut s: SectionLayout,
    mut had: bool,
    home: &Home,
    open: &Open,
) -> SectionLayout {
    sound(&mut s);
    // A tile without a width of its own has the one it is drawn with.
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
    // The last to leave is the first back, so several that return at once find their neighbours.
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
            // An agents window stands right of the branch that started its agents, else first
            // beside the chat's column.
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

/// Fit each shown Views window's cards to its open Views.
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

/// The cards' room in a Views window whose tile (tab included) is `tile`.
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

/// Drop the oldest places left, and the widths of tiles that are neither here nor remembered.
fn forget_old(s: &mut SectionLayout) {
    let old = s.away.len().saturating_sub(AWAY_KEPT);
    s.away.drain(..old);
    let here = leaves(s);
    let away = &s.away;
    (s.widths).retain(|w| here.contains(&w.tile) || away.iter().any(|a| a.tile == w.tile));
}

// ---------------------------------------------------------------- as drawn

/// A gutter the pointer can drag: the room between two neighbours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gutter {
    pub which: GutterId,
    pub dir: SplitDir,
    pub rect: Rect,
}

/// A split by its place in [`split_tree::Laid::splits`] of its tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GutterId {
    /// Between the left column and the rest.
    Chat,
    /// In the left column.
    Col(usize),
    /// Right of it.
    Tree(usize),
    /// Between the cards of a Views window.
    Card(ViewsWindowId, usize),
}

/// A settled section as it is drawn (canvas px).
#[derive(Debug, Clone, PartialEq)]
pub struct Solved {
    /// The section's box; its folder tab stands above it.
    pub frame: Rect,
    /// The chat's tile. A tile's box starts with its folder tab.
    pub chat: Rect,
    /// The other tiles, the left column's first.
    pub tiles: Vec<(SectionTile, Rect)>,
    /// The cards of each Views window that shows.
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

    /// Every tile, the chat first.
    pub fn all(&self) -> impl Iterator<Item = (SectionTile, Rect)> + '_ {
        std::iter::once((SectionTile::Chat, self.chat)).chain(self.tiles.iter().copied())
    }

    pub fn card(&self, v: ViewId) -> Option<Rect> {
        self.cards.iter().find_map(|(_, c)| c.rect(v))
    }
}

/// The rects of settled layout `s`.
pub fn solve(s: &SectionLayout) -> Solved {
    let (col, right) = areas(s);
    let left = lay(&s.col, col, &TILES);
    let rest = s.tree.as_ref().map(|t| lay(t, right, &TILES));
    // Between two columns the gutter starts under their tabs.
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

// ---------------------------------------------------------------- moving edges and gutters

/// The left column of `s` gets `cw` px of what it was at `start`, the rest gets the other room
/// (`setCol`). `edge`: which side of the tiles right of the chat moved: their first (the gutter
/// beside the chat) or their last (the section's edge).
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

/// How wide the left column may be: its minimum, and what leaves the other tiles theirs.
fn col_range(s: &SectionLayout) -> (f64, f64) {
    let least = min_w(&s.col, &TILES);
    let rest = (s.tree.as_ref()).map_or(0., |t| GAP + min_w(t, &TILES));
    (least, least.max(s.w - 2. * PAD - rest))
}

/// A drag that changed a width sets every tile's own to what is drawn; one that changed only
/// heights leaves them alone.
fn by_hand(s: &mut SectionLayout, start: &SectionLayout) {
    let (was, now) = (boxes(start), boxes(s));
    if was.iter().zip(&now).any(|(a, b)| a.1.w != b.1.w) {
        for (t, r) in now {
            set_own(s, t, r.w);
        }
        fit(s, s.tree.is_some());
    }
}

/// `start` (as pressed) with gutter `g` moved by `(dx, dy)` canvas px: the tiles on its two sides
/// change, the next ones only when those are at their minimum.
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
        // Past the last tile of a side, the gutter beside the chat's column gives.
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

/// `start` (as pressed) with its right edge moved by `dx` and its bottom edge by `dy`, not under
/// what its tiles need (`tMin`). The tiles at that edge change, the next ones only when those are
/// at their minimum; for the right edge the chat is the last to give.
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

    pub fn footprint(&self) -> Rect {
        footprint(&self.layout)
    }

    pub fn fitted(&self) -> Rect {
        fitted(&self.layout)
    }

    /// It has the tiles `other` has, whatever their order. A stack of Views windows is one tile,
    /// whichever of its tabs shows.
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

/// The box of section `now` when a tile came or went in it and that changed its width (UX page
/// `refit`, `camSoon`), so the camera can fit it; `None` when it is as wide as it was in `was`, or
/// its chat was not drawn before.
pub fn refitted(was: &[Drawn], now: &Drawn) -> Option<Rect> {
    let before = was.iter().find(|w| w.layout.root == now.layout.root)?;
    let wider = before.layout.w != now.layout.w;
    (wider && !before.same_tiles(now)).then(|| now.fitted())
}

/// The box of the selected chat's section `now` when the chats on the canvas changed (one was
/// made, reopened, or closed while it was the selected one, `left`: UX page `fitChat(C, true)`), so
/// the camera can show it at the zoom the user holds. `None` for the same chats, when a chat closed
/// that was not selected, and while no real chat was drawn before (opening a
/// canvas keeps its saved camera; an empty project's first chat takes the "New chat" window's
/// place), unless `now` is a chat that was closed at the last derive (`was_closed`) coming back:
/// it is shown even when only the "New chat" window was drawn before it.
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
    ((!before.is_empty() && (closed || opened)) || reopened).then(|| now.fitted())
}

/// Where a newly made chat's section `new` goes: its chat stands [`layout::next_top`] under the
/// lowest of `others` (the other chats' sections, closed ones too), at their chats' left edge (UX
/// page `placeBelow`). It is placed once and stored; `None` with no other chat.
pub fn below(new: &SectionLayout, others: &[SectionLayout]) -> Option<SectionLayout> {
    let others = || others.iter().filter(|s| s.root != new.root);
    let bottom = (others().map(footprint).map(|r| r.y + r.h)).reduce(f32::max)?;
    Some(SectionLayout {
        x: others().map(|s| s.x).reduce(f64::min)?,
        y: top_under(bottom),
        ..new.clone()
    })
}

/// The `y` of a section whose chat stands under one that ends at `bottom`.
pub fn top_under(bottom: f32) -> f64 {
    f64::from(layout::next_top(bottom)) - HEAD
}

/// No tile ever stood beside the chat: its section is a plain box round it, and the chat keeps its
/// high tab (UX page, until `C.sect` is made). Once tiled it stays so, alone again or not.
pub fn alone(s: &SectionLayout) -> bool {
    s.tree.is_none() && s.col.leaves().len() == 1 && s.away.is_empty() && s.windows.is_empty()
}

/// What a section takes on the canvas: its box, or the window of a chat [`alone`]. Pushes keep
/// their distance from it (UX page `C.rects`).
pub fn footprint(s: &SectionLayout) -> Rect {
    match alone(s) {
        true => areas(s).0.into(),
        false => boxed(s),
    }
}

/// What the camera fits: a section's box, for a chat [`alone`] the one it has once tiled.
pub fn fitted(s: &SectionLayout) -> Rect {
    boxed(s)
}

/// [`fitted`] of a chat [`alone`] whose window is `chat`.
pub fn fitted_alone(chat: Rect) -> Rect {
    let (m, top) = (PAD as f32, HEAD as f32);
    Rect {
        x: chat.x - m,
        y: chat.y - top,
        w: chat.w + 2. * m,
        h: chat.h + top + m,
    }
}

/// A section's box as it is drawn. A layout is stored with the margins of a tiled one, so the
/// chat stays where it is when its first tile comes.
pub fn frame(s: &SectionLayout) -> Rect {
    match alone(s) {
        true => around(footprint(s)),
        false => boxed(s),
    }
}

/// The box round a chat [`alone`] whose window is `chat` (`fitSection`).
pub fn around(chat: Rect) -> Rect {
    let (m, top) = (ALONE_PAD as f32, ALONE_HEAD as f32);
    Rect {
        x: chat.x - m,
        y: chat.y - top,
        w: chat.w + 2. * m,
        h: chat.h + top + m,
    }
}

fn boxed(s: &SectionLayout) -> Rect {
    Rect {
        x: s.x as f32,
        y: s.y as f32,
        w: s.w as f32,
        h: s.h as f32,
    }
}

/// The sections of `all` that must move so no two [`footprint`]s are closer than `relax::GAP`, at their
/// new places, when `changed` is how some of them are now. `mover` never yields.
pub fn pushed(
    all: &[Drawn],
    changed: &[SectionLayout],
    mover: Option<Mover>,
) -> Vec<SectionLayout> {
    let now = |d: &Drawn| {
        let c = changed.iter().find(|c| c.root == d.layout.root);
        c.unwrap_or(&d.layout).clone()
    };
    let boxes: Vec<ChatSection> = (all.iter())
        .map(|d| ChatSection {
            id: d.id,
            rects: vec![footprint(&now(d))],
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

/// `layout` with sections `new` stored, each in the place of the one its chat had. Their cards are
/// in no other section from then on.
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
