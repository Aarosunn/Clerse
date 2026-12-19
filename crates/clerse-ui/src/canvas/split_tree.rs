//! Split trees (`TileTree`): laying one out with minimum sizes, moving a gutter, and taking a
//! tile out, putting it back and putting it beside another. A section's tiles (`canvas::section`)
//! and the cards inside its Views window (`viewer::panel`) are both such trees. Pure geometry.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use clerse_protocol::{AwayTile, SplitDir, TileSide, TileSplit, TileTree};

use crate::canvas::scene::Rect;

/// The least sizes of a tree's tiles and the gap between them.
pub struct Mins<T> {
    pub w: fn(&T) -> f64,
    pub h: fn(&T) -> f64,
    pub gap: f64,
}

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

pub(super) fn split<T>(dir: SplitDir, share: f64, a: TileTree<T>, b: TileTree<T>) -> TileTree<T> {
    TileTree::Split(Box::new(TileSplit { dir, share, a, b }))
}

/// `new` beside `old` on `side`, with `share` of the room (`tInsert`).
pub(super) fn beside<T>(old: TileTree<T>, new: T, side: TileSide, share: f64) -> TileTree<T> {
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
    let want: HashSet<T> = m.beside.iter().copied().collect();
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
pub(super) fn fix_widths<T: Copy + Eq + Hash>(
    n: &mut TileTree<T>,
    width: &HashMap<T, f64>,
    gap: f64,
) -> f64 {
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

/// Tree `n` with leaf `at` split to hold `new` on `side` of it, half each (`tInsert`).
pub(super) fn insert_at<T: Copy + PartialEq>(
    n: TileTree<T>,
    at: T,
    new: T,
    side: TileSide,
) -> TileTree<T> {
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
