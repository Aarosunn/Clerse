use clerse_protocol::{AwayTile, SplitDir, TileSide, TileTree, ViewId, ViewsWindow};

use crate::canvas::scene::Rect;
use crate::canvas::split_tree::{self, Area, Mins};

pub const MIN_W: f32 = 170.;
pub const MIN_H: f32 = 120.;
pub const GAP: f32 = 8.;
const CARDS: Mins<ViewId> = Mins {
    w: |_| MIN_W as f64,
    h: |_| MIN_H as f64,
    gap: GAP as f64,
};
pub const INSET: f32 = 8.;
const SIDE_BY_SIDE: f64 = 1.15;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gutter {
    pub dir: SplitDir,
    pub rect: Rect,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardLayout {
    pub cards: Vec<(ViewId, Rect)>,
    pub gutters: Vec<Gutter>,
}

impl CardLayout {
    pub fn rect(&self, id: ViewId) -> Option<Rect> {
        self.cards.iter().find(|(c, _)| *c == id).map(|(_, r)| *r)
    }
}

/// The daemon refuses a section with more than 256 (`check_tiles` in its `socket.rs`).
const AWAY_KEPT: usize = 64;

/// The cards of one Views window. A card that left takes its old place again while its neighbours
/// are still together.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct CardTree {
    pub tree: Option<TileTree<ViewId>>,
    pub away: Vec<AwayTile<ViewId>>,
}

impl CardTree {
    pub fn of(w: &ViewsWindow) -> CardTree {
        CardTree {
            tree: w.tree.clone(),
            away: w.away.clone(),
        }
    }

    pub fn store(self, w: &mut ViewsWindow) {
        w.tree = self.tree;
        w.away = self.away;
    }

    pub fn rects(&mut self, open: &[ViewId], window: Rect) -> CardLayout {
        self.settle(open, window);
        self.lay(window)
    }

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

    fn forget(&mut self, id: ViewId) {
        let Some(t) = self.tree.take() else {
            return;
        };
        let (rest, away) = split_tree::remove(t, id);
        self.tree = rest;
        self.away.retain(|a| a.tile != id);
        self.away.extend(away);
    }

    fn recall(&mut self, id: ViewId) -> bool {
        let Some(i) = self.away.iter().position(|a| a.tile == id) else {
            return false;
        };
        let m = self.away.remove(i);
        self.tree
            .as_mut()
            .is_some_and(|t| split_tree::recall(t, &m))
    }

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
