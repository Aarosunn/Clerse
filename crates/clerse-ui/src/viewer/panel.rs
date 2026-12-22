//! The cards inside a Views window (UX page `cardRects`, `addCard`): a split
//! tree of the open Views, stored with the window (`ViewsWindow::tree` and `away`), so a reload and
//! a minimise both keep it. Pure: no gpui, no daemon. The
//! tree functions are the section's own (`canvas::split_tree`), with the cards' minimums
//! ([`CARDS`]).
//!
//! A new card splits the largest card along its longer side (side by side when that card is at
//! least 1.15 times wider than tall, else stacked). A card that leaves (minimised, closed,
//! pulled out) notes what it sat beside, on which side and with what share, and takes that place
//! again when it comes back, as long as its neighbours are still together.

use clerse_protocol::{AwayTile, SplitDir, TileSide, TileTree, ViewId, ViewsWindow};

use crate::canvas::scene::Rect;
use crate::canvas::split_tree::{self, Area, Mins};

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
    /// How the cards on either side of it stand.
    pub dir: SplitDir,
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

/// Cards that left a window whose place it remembers; the oldest are forgotten (the daemon
/// refuses a layout with more than 256).
const AWAY_KEPT: usize = 64;

/// One Views window's cards: the tree and what the cards that left remember.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct CardTree {
    pub tree: Option<TileTree<ViewId>>,
    pub away: Vec<AwayTile<ViewId>>,
}

impl CardTree {
    /// The cards stored with window `w`.
    pub fn of(w: &ViewsWindow) -> CardTree {
        CardTree {
            tree: w.tree.clone(),
            away: w.away.clone(),
        }
    }

    /// Put the cards in window `w`.
    pub fn store(self, w: &mut ViewsWindow) {
        w.tree = self.tree;
        w.away = self.away;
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
        let laid = split_tree::lay(t, area(window), &CARDS);
        CardLayout {
            cards: (laid.tiles.into_iter())
                .map(|(id, a)| (id, a.into()))
                .collect(),
            gutters: (laid.splits.iter())
                .map(|s| Gutter {
                    dir: s.dir,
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

    /// [`CardTree::rects`] without the rects.
    pub fn settle(&mut self, open: &[ViewId], window: Rect) {
        for id in self.ids().into_iter().filter(|id| !open.contains(id)) {
            self.forget(id);
        }
        for &id in open {
            if self.ids().contains(&id) {
                continue;
            }
            if !self.recall(id) {
                self.join(id, window);
            }
        }
        let old = self.away.len().saturating_sub(AWAY_KEPT);
        self.away.drain(..old);
    }

    /// Card `id` leaves for a while: its place is noted, its neighbour takes the room.
    fn forget(&mut self, id: ViewId) {
        let Some(t) = self.tree.take() else {
            return;
        };
        let (rest, away) = split_tree::remove(t, id);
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
        self.tree
            .as_mut()
            .is_some_and(|t| split_tree::recall(t, &m))
    }

    /// A new card splits the largest one along its longer side; the first fills the window.
    fn join(&mut self, id: ViewId, window: Rect) {
        let Some(t) = self.tree.take() else {
            self.tree = Some(TileTree::Leaf(id));
            return;
        };
        let laid = split_tree::lay(&t, area(window), &CARDS);
        let mut best: Option<(ViewId, Area)> = None;
        for &(k, a) in &laid.tiles {
            if best.is_none_or(|(_, b)| a.w * a.h > b.w * b.h + 1.) {
                best = Some((k, a));
            }
        }
        self.tree = Some(match best {
            Some((at, a)) => {
                let side = if a.w >= a.h * SIDE_BY_SIDE {
                    TileSide::Right
                } else {
                    TileSide::Bottom
                };
                split_tree::insert_at(t, at, id, side)
            }
            None => t,
        });
    }

    /// The gutter of split `i` ([`CardLayout::gutters`]) moves by `by` px in `window` (the cards'
    /// room), as a section's do.
    pub fn move_gutter(&mut self, i: usize, by: (f64, f64), window: Rect) {
        if let Some(t) = &mut self.tree {
            let (start, r) = (t.clone(), area(window));
            split_tree::move_gutter(t, &start, (r.w, r.h), i, by, &CARDS, &mut |_, _| 0.);
        }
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

#[cfg(test)]
mod tests;
