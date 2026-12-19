//! The cards inside a chat's Views window (V010 §4, artifact `cardRects`): a binary tree of
//! splits laid out in the window's rect. Pure: no gpui, no daemon.
//!
//! A new card splits the largest card along its longer side (side by side when that card is at
//! least 1.15 times wider than tall, else stacked). A card that leaves (minimised, closed)
//! notes what it sat beside, on which side and with what share, and takes that place again when
//! it comes back, as long as its neighbours are still together.

use std::collections::HashMap;

use clerse_protocol::ViewId;

use crate::canvas::scene::Rect;

/// Narrowest and shortest a card may be (artifact `VM`).
pub const MIN_W: f32 = 170.;
pub const MIN_H: f32 = 120.;
/// Space between two cards.
pub const GAP: f32 = 8.;
/// A card at least this many times wider than tall takes its new neighbour beside it.
const SIDE_BY_SIDE: f32 = 1.15;

/// Where a card sits against the neighbour it was split from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    /// Beside (true) or above / below (false) its neighbour.
    fn across(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }

    /// Whether the card comes first (left or top).
    fn first(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tree {
    /// A card, with the size it was last laid out at.
    Leaf { id: ViewId, w: f32, h: f32 },
    /// Two parts, side by side (`across`) or stacked; `share` is the first part's share.
    Split {
        across: bool,
        share: f32,
        a: Box<Tree>,
        b: Box<Tree>,
    },
}

impl Tree {
    fn leaf(id: ViewId) -> Tree {
        Tree::Leaf { id, w: 0., h: 0. }
    }

    /// A split of `first` and `second` at `side` of the new card.
    fn split(side: Side, share: f32, new: Tree, old: Tree) -> Tree {
        let (a, b) = if side.first() { (new, old) } else { (old, new) };
        Tree::Split {
            across: side.across(),
            share: if side.first() { share } else { 1. - share },
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    fn leaves<'a>(&'a self, out: &mut Vec<&'a Tree>) {
        match self {
            Tree::Leaf { .. } => out.push(self),
            Tree::Split { a, b, .. } => {
                a.leaves(out);
                b.leaves(out);
            }
        }
    }

    fn ids(&self) -> Vec<ViewId> {
        let mut ls = vec![];
        self.leaves(&mut ls);
        ls.iter()
            .filter_map(|l| match l {
                Tree::Leaf { id, .. } => Some(*id),
                Tree::Split { .. } => None,
            })
            .collect()
    }

    fn min_w(&self) -> f32 {
        match self {
            Tree::Leaf { .. } => MIN_W,
            Tree::Split { across, a, b, .. } if *across => a.min_w() + GAP + b.min_w(),
            Tree::Split { a, b, .. } => a.min_w().max(b.min_w()),
        }
    }

    fn min_h(&self) -> f32 {
        match self {
            Tree::Leaf { .. } => MIN_H,
            Tree::Split { across, a, b, .. } if !*across => a.min_h() + GAP + b.min_h(),
            Tree::Split { a, b, .. } => a.min_h().max(b.min_h()),
        }
    }

    /// Lay the tree out in (`x`, `y`, `w`, `h`): a share never takes a part under its minimum.
    fn lay(&mut self, r: Rect, out: &mut Vec<(ViewId, Rect)>, gutters: &mut Vec<Gutter>) {
        match self {
            Tree::Leaf { id, w, h } => {
                (*w, *h) = (r.w, r.h);
                out.push((*id, r));
            }
            Tree::Split {
                across,
                share,
                a,
                b,
            } => {
                if *across {
                    let free = r.w - GAP;
                    let (ma, mb) = (a.min_w(), b.min_w());
                    let aw = (free * *share).clamp(ma, ma.max(free - mb)).round();
                    a.lay(Rect { w: aw, ..r }, out, gutters);
                    let at = Rect {
                        x: r.x + aw + GAP,
                        w: free - aw,
                        ..r
                    };
                    b.lay(at, out, gutters);
                    gutters.push(Gutter {
                        across: true,
                        rect: Rect {
                            x: r.x + aw,
                            w: GAP,
                            ..r
                        },
                    });
                } else {
                    let free = r.h - GAP;
                    let (ma, mb) = (a.min_h(), b.min_h());
                    let ah = (free * *share).clamp(ma, ma.max(free - mb)).round();
                    a.lay(Rect { h: ah, ..r }, out, gutters);
                    let at = Rect {
                        y: r.y + ah + GAP,
                        h: free - ah,
                        ..r
                    };
                    b.lay(at, out, gutters);
                    gutters.push(Gutter {
                        across: false,
                        rect: Rect {
                            y: r.y + ah,
                            h: GAP,
                            ..r
                        },
                    });
                }
            }
        }
    }

    /// The card `id` split so that `new` sits at `side` of it, sharing half.
    fn insert(&mut self, id: ViewId, new: Tree, side: Side) -> bool {
        match self {
            Tree::Leaf { id: at, .. } if *at == id => {
                let old = std::mem::replace(self, Tree::leaf(0));
                *self = Tree::split(side, 0.5, new, old);
                true
            }
            Tree::Leaf { .. } => false,
            Tree::Split { a, b, .. } => a.insert(id, new.clone(), side) || b.insert(id, new, side),
        }
    }

    /// The tree without card `id`: its neighbour takes its place. `None` when it was the only
    /// card.
    fn without(self, id: ViewId) -> Option<Tree> {
        match self {
            Tree::Leaf { id: at, .. } if at == id => None,
            Tree::Leaf { .. } => Some(self),
            Tree::Split {
                across,
                share,
                a,
                b,
            } => match (a.without(id), b.without(id)) {
                (Some(a), Some(b)) => Some(Tree::Split {
                    across,
                    share,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (a, b) => a.or(b),
            },
        }
    }

    /// What card `id` sat beside, if it was split from a neighbour.
    fn memory(&self, id: ViewId) -> Option<Memory> {
        let Tree::Split {
            across,
            share,
            a,
            b,
        } = self
        else {
            return None;
        };
        let leaf_w = |t: &Tree| match t {
            Tree::Leaf { id: at, w, .. } if *at == id => Some(*w),
            _ => None,
        };
        let (first, w) = match (leaf_w(a), leaf_w(b)) {
            (Some(w), _) => (true, w),
            (_, Some(w)) => (false, w),
            _ => return a.memory(id).or_else(|| b.memory(id)),
        };
        let side = match (*across, first) {
            (true, true) => Side::Left,
            (true, false) => Side::Right,
            (false, true) => Side::Top,
            (false, false) => Side::Bottom,
        };
        let beside = if first { b.ids() } else { a.ids() };
        Some(Memory {
            beside,
            side,
            share: if first { *share } else { 1. - *share },
            w,
        })
    }

    /// Put `id` back as `m` says, if some part of the tree is exactly the cards it sat beside.
    fn recall(&mut self, id: ViewId, m: &Memory) -> bool {
        let mut mine = self.ids();
        mine.sort_unstable();
        let mut want = m.beside.clone();
        want.sort_unstable();
        if mine == want {
            let old = std::mem::replace(self, Tree::leaf(0));
            let new = Tree::Leaf { id, w: m.w, h: 0. };
            *self = Tree::split(m.side, m.share, new, old);
            return true;
        }
        match self {
            Tree::Leaf { .. } => false,
            Tree::Split { a, b, .. } => a.recall(id, m) || b.recall(id, m),
        }
    }
}

/// What a card that left remembers of its place.
#[derive(Debug, Clone, PartialEq)]
struct Memory {
    /// The cards it sat beside (the neighbouring part's leaves).
    beside: Vec<ViewId>,
    side: Side,
    /// Its own share of the split.
    share: f32,
    /// Its width when it left.
    w: f32,
}

/// The gap between two cards, where a drag changes the split.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gutter {
    /// The cards on either side are side by side (a vertical gutter), not stacked.
    pub across: bool,
    pub rect: Rect,
}

/// Where the open cards sit.
#[derive(Debug, Clone, PartialEq)]
pub struct CardLayout {
    /// Each open card's rect, in tree order (the first card, then what was split from it).
    pub cards: Vec<(ViewId, Rect)>,
    pub gutters: Vec<Gutter>,
}

/// One Views window's cards: the tree and what the cards that left remember.
#[derive(Debug, Default, Clone)]
pub struct CardTree {
    root: Option<Tree>,
    mem: HashMap<ViewId, Memory>,
}

impl CardTree {
    /// Lay out the `open` cards (oldest first) in `window`: cards no longer open leave (and
    /// remember their place), new ones join, and the rest keep their shares.
    pub fn rects(&mut self, open: &[ViewId], window: Rect) -> CardLayout {
        let here = self.root.as_ref().map(Tree::ids).unwrap_or_default();
        for id in here.into_iter().filter(|id| !open.contains(id)) {
            self.forget(id);
        }
        for &id in open {
            if self.root.as_ref().is_some_and(|t| t.ids().contains(&id)) {
                continue;
            }
            if self.root.is_none() {
                self.root = Some(Tree::leaf(id));
            } else if !self.recall(id) {
                self.join(id, window);
            }
        }
        let mut layout = CardLayout {
            cards: vec![],
            gutters: vec![],
        };
        if let Some(t) = &mut self.root {
            t.lay(window, &mut layout.cards, &mut layout.gutters);
        }
        layout
    }

    /// A card that leaves for a while: its place is noted, its neighbour takes the room.
    fn forget(&mut self, id: ViewId) {
        let Some(t) = self.root.take() else {
            return;
        };
        if let Some(m) = t.memory(id) {
            self.mem.insert(id, m);
        }
        self.root = t.without(id);
    }

    /// Take `id`'s old place again; false when it has none or its neighbours moved apart.
    fn recall(&mut self, id: ViewId) -> bool {
        let Some(m) = self.mem.remove(&id) else {
            return false;
        };
        self.root.as_mut().is_some_and(|t| t.recall(id, &m))
    }

    /// A new card splits the largest one along its longer side.
    fn join(&mut self, id: ViewId, window: Rect) {
        let Some(t) = &mut self.root else {
            return;
        };
        t.lay(window, &mut vec![], &mut vec![]);
        let mut leaves = vec![];
        t.leaves(&mut leaves);
        let (mut at, mut size) = (0, (0., 0.));
        for (i, l) in leaves.iter().enumerate() {
            let Tree::Leaf { id, w, h } = l else {
                continue;
            };
            if i == 0 || w * h > size.0 * size.1 + 1. {
                (at, size) = (*id, (*w, *h));
            }
        }
        let side = if size.0 >= size.1 * SIDE_BY_SIDE {
            Side::Right
        } else {
            Side::Bottom
        };
        t.insert(at, Tree::leaf(id), side);
    }
}

#[cfg(test)]
mod tests;
