//! The cards inside a chat's Views window (UX page `cardRects`, `dropSide`, `tMove`): a split
//! tree of the open Views, stored with the chat's section (`SectionLayout::views_tree` and
//! `views_away`), so a reload, a fold and a minimise all keep it. Pure: no gpui, no daemon. The
//! tree functions are the section's own (`canvas::section`), with the cards' minimums
//! ([`CARDS`]).
//!
//! A new card splits the largest card along its longer side (side by side when that card is at
//! least 1.15 times wider than tall, else stacked). A card that leaves (minimised, closed,
//! pulled out) notes what it sat beside, on which side and with what share, and takes that place
//! again when it comes back, as long as its neighbours are still together.

use clerse_protocol::{AwayTile, SectionLayout, SplitDir, TileSide, TileSplit, TileTree, ViewId};

use crate::canvas::scene::Rect;
use crate::canvas::section::{self, Area, Mins};

/// Narrowest and shortest a card may be (artifact `VM`).
pub const MIN_W: f32 = 170.;
pub const MIN_H: f32 = 120.;
/// Space between two cards.
pub const GAP: f32 = 8.;
/// The cards as the split tree sizes them.
const CARDS: Mins<ViewId> = Mins {
    w: |_| MIN_W as f64,
    h: |_| MIN_H as f64,
    gap: GAP as f64,
};
/// Between the Views window's border and its cards.
pub const INSET: f32 = 8.;
/// A card at least this many times wider than tall takes its new neighbour beside it.
const SIDE_BY_SIDE: f64 = 1.15;

/// The gap between two cards, where a drag changes the split.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gutter {
    /// The cards on either side are side by side (a vertical gutter), not stacked.
    pub across: bool,
    pub rect: Rect,
}

/// Where the open cards sit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardLayout {
    /// Each open card's rect, in tree order (left to right, top to bottom).
    pub cards: Vec<(ViewId, Rect)>,
    pub gutters: Vec<Gutter>,
}

impl CardLayout {
    pub fn rect(&self, id: ViewId) -> Option<Rect> {
        self.cards.iter().find(|(c, _)| *c == id).map(|(_, r)| *r)
    }
}

/// One Views window's cards: the tree and what the cards that left remember.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct CardTree {
    pub tree: Option<TileTree<ViewId>>,
    pub away: Vec<AwayTile<ViewId>>,
}

impl CardTree {
    /// The cards stored with section `s`.
    pub fn of(s: &SectionLayout) -> CardTree {
        CardTree {
            tree: s.views_tree.clone(),
            away: s.views_away.clone(),
        }
    }

    /// Put the cards in section `s`.
    pub fn store(self, s: &mut SectionLayout) {
        s.views_tree = self.tree;
        s.views_away = self.away;
    }

    /// Fit the tree to the `open` cards (oldest first) and lay it out in `window` (the cards'
    /// room): cards no longer open leave (and remember their place), new ones join, the rest
    /// keep their shares.
    pub fn rects(&mut self, open: &[ViewId], window: Rect) -> CardLayout {
        self.settle(open, window);
        self.lay(window)
    }

    /// The cards' rects in `window`, as the tree stands.
    pub fn lay(&self, window: Rect) -> CardLayout {
        let Some(t) = &self.tree else {
            return CardLayout {
                cards: vec![],
                gutters: vec![],
            };
        };
        let laid = section::lay(t, area(window), &CARDS);
        CardLayout {
            cards: (laid.tiles.into_iter())
                .map(|(id, a)| (id, a.into()))
                .collect(),
            gutters: (laid.splits.iter())
                .map(|s| Gutter {
                    across: s.dir == SplitDir::Row,
                    rect: s.area.into(),
                })
                .collect(),
        }
    }

    fn ids(&self) -> Vec<ViewId> {
        (self.tree.iter())
            .flat_map(|t| t.leaves())
            .copied()
            .collect()
    }

    fn settle(&mut self, open: &[ViewId], window: Rect) {
        let sizes = self.lay(window);
        for id in self.ids().into_iter().filter(|id| !open.contains(id)) {
            let w = sizes.rect(id).map_or(0., |r| f64::from(r.w));
            self.forget(id, w);
        }
        for &id in open {
            if self.ids().contains(&id) {
                continue;
            }
            if !self.recall(id) {
                self.join(id, window);
            }
        }
    }

    /// Card `id` leaves for a while: its place is noted, its neighbour takes the room.
    fn forget(&mut self, id: ViewId, w: f64) {
        let Some(t) = self.tree.take() else {
            return;
        };
        let (rest, away) = section::remove(t, id, w);
        self.tree = rest;
        self.away.retain(|a| a.tile != id);
        self.away.extend(away);
    }

    /// Card `id` takes its old place again; false when it has none or its neighbours moved
    /// apart.
    fn recall(&mut self, id: ViewId) -> bool {
        let Some(i) = self.away.iter().position(|a| a.tile == id) else {
            return false;
        };
        let m = self.away.remove(i);
        self.tree.as_mut().is_some_and(|t| section::recall(t, &m))
    }

    /// A new card splits the largest one along its longer side; the first fills the window.
    fn join(&mut self, id: ViewId, window: Rect) {
        let Some(t) = &mut self.tree else {
            self.tree = Some(TileTree::Leaf(id));
            return;
        };
        let laid = section::lay(t, area(window), &CARDS);
        let mut best: Option<(ViewId, Area)> = None;
        for &(k, a) in &laid.tiles {
            if best.is_none_or(|(_, b)| a.w * a.h > b.w * b.h + 1.) {
                best = Some((k, a));
            }
        }
        let Some((at, a)) = best else {
            return;
        };
        let side = if a.w >= a.h * SIDE_BY_SIDE {
            TileSide::Right
        } else {
            TileSide::Bottom
        };
        insert(t, at, id, side);
    }

    /// The tree after card `id` is dropped at `side` of card `on` (`tMove`); `None` when that
    /// changes nothing.
    pub fn moved(&self, id: ViewId, on: ViewId, side: TileSide) -> Option<CardTree> {
        let t = self.tree.clone()?;
        if id == on || !t.leaves().contains(&&on) {
            return None;
        }
        let (rest, _) = section::remove(t, id, 0.);
        let mut rest = rest?;
        insert(&mut rest, on, id, side);
        let out = CardTree {
            tree: Some(rest),
            away: self.away.clone(),
        };
        (out.tree != self.tree).then_some(out)
    }
}

/// Leaf `at` of `t` split so `new` stands at `side` of it, half each (`tInsert`).
fn insert(t: &mut TileTree<ViewId>, at: ViewId, new: ViewId, side: TileSide) -> bool {
    match t {
        TileTree::Leaf(k) if *k == at => {
            let (old, new) = (TileTree::Leaf(at), TileTree::Leaf(new));
            let (dir, first) = match side {
                TileSide::Left => (SplitDir::Row, true),
                TileSide::Right => (SplitDir::Row, false),
                TileSide::Top => (SplitDir::Column, true),
                TileSide::Bottom => (SplitDir::Column, false),
            };
            let (a, b) = if first { (new, old) } else { (old, new) };
            *t = TileTree::Split(Box::new(TileSplit {
                dir,
                share: 0.5,
                a,
                b,
            }));
            true
        }
        TileTree::Leaf(_) => false,
        TileTree::Split(s) => insert(&mut s.a, at, new, side) || insert(&mut s.b, at, new, side),
    }
}

fn area(r: Rect) -> Area {
    Area {
        x: f64::from(r.x),
        y: f64::from(r.y),
        w: f64::from(r.w),
        h: f64::from(r.h),
    }
}

/// The cards' room in a Views window whose frame (under its tab) is `frame`.
pub fn room(frame: Rect) -> Rect {
    Rect {
        x: frame.x + INSET,
        y: frame.y + INSET,
        w: (frame.w - 2. * INSET).max(0.),
        h: (frame.h - 2. * INSET).max(0.),
    }
}

/// Where a card dragged to point (`x`, `y`) would land (`dropSide`): the side of the nearest
/// other card that the point is closest to. `None` over the card's own rect `own`, or with no
/// other card.
pub fn drop_side(
    others: &[(ViewId, Rect)],
    own: Option<Rect>,
    (x, y): (f32, f32),
) -> Option<(ViewId, TileSide)> {
    let inside = |r: Rect| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h;
    if own.is_some_and(inside) {
        return None;
    }
    let mut best: Option<(f32, ViewId, TileSide)> = None;
    for &(k, r) in others {
        if r.w <= 0. || r.h <= 0. {
            continue;
        }
        let dx = (r.x - x).max(0.).max(x - (r.x + r.w));
        let dy = (r.y - y).max(0.).max(y - (r.y + r.h));
        let d = dx * dx + dy * dy;
        if best.is_some_and(|(bd, ..)| d >= bd) {
            continue;
        }
        let nx = ((x - r.x) / r.w).clamp(0., 1.);
        let ny = ((y - r.y) / r.h).clamp(0., 1.);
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
        best = Some((d, k, side));
    }
    best.map(|(_, k, s)| (k, s))
}

#[cfg(test)]
mod tests;
