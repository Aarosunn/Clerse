//! Split trees (`TileTree`): laying one out with minimum sizes, sharing a width between tiles that
//! have their own, moving an edge or a gutter, and taking a tile out, putting it back and putting
//! it beside another. A section's tiles (`canvas::section`) and the cards inside a Views window
//! (`viewer::panel`) are such trees. Pure geometry (UX page "Split tree", `tLay` .. `gutMove`).

use std::collections::HashSet;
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
}

/// A laid-out tree: each tile's box, and each split's room in the order [`move_gutter`] counts
/// (a split after the ones inside it).
#[derive(Debug, Clone, PartialEq)]
pub struct Laid<T> {
    pub tiles: Vec<(T, Area)>,
    pub splits: Vec<SplitRoom>,
}

/// The least size of tree `n` along `dir`.
pub fn least<T>(n: &TileTree<T>, dir: SplitDir, m: &Mins<T>) -> f64 {
    match n {
        TileTree::Leaf(t) => match dir {
            SplitDir::Row => (m.w)(t),
            SplitDir::Column => (m.h)(t),
        },
        TileTree::Split(s) => {
            let (a, b) = (least(&s.a, dir, m), least(&s.b, dir, m));
            if s.dir == dir {
                a + m.gap + b
            } else {
                a.max(b)
            }
        }
    }
}

pub fn min_w<T>(n: &TileTree<T>, m: &Mins<T>) -> f64 {
    least(n, SplitDir::Row, m)
}

pub fn min_h<T>(n: &TileTree<T>, m: &Mins<T>) -> f64 {
    least(n, SplitDir::Column, m)
}

/// The first child's size when split `s` has `free` px for both along its direction: its share,
/// but no child under its minimum.
fn first_size<T>(s: &TileSplit<T>, free: f64, m: &Mins<T>) -> f64 {
    let (a, b) = (least(&s.a, s.dir, m), least(&s.b, s.dir, m));
    (free * s.share).clamp(a, a.max(free - b)).round()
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
    let free = match s.dir {
        SplitDir::Row => r.w - m.gap,
        SplitDir::Column => r.h - m.gap,
    };
    let a = first_size(s, free, m);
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
    });
}

// ---------------------------------------------------------------- own widths

/// The width tree `n` has when every tile has its own (`tOwn`), none under its minimum.
pub fn own_w<T>(n: &TileTree<T>, own: &impl Fn(&T) -> f64, m: &Mins<T>) -> f64 {
    match n {
        TileTree::Leaf(t) => own(t).max((m.w)(t)),
        TileTree::Split(s) => {
            let (a, b) = (own_w(&s.a, own, m), own_w(&s.b, own, m));
            match s.dir {
                SplitDir::Row => a + m.gap + b,
                SplitDir::Column => a.max(b),
            }
        }
    }
}

/// Who gives when two neighbours need more than there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Giving {
    /// Both, each by what it has above its minimum.
    Both,
    /// The second; the first only what the second cannot.
    SecondFirst,
}

/// The first one's width when two neighbours with own widths and minimums `a` and `b` (own,
/// least) share `free` (`tCut`). Spare room goes to both by their widths.
pub fn cut(a: (f64, f64), b: (f64, f64), free: f64, giving: Giving) -> f64 {
    let ((ma, mb), (a, b)) = ((a.1, b.1), (a.0.max(a.1), b.0.max(b.1)));
    let lack = a + b - free;
    let (spare_a, spare_b) = (a - ma, b - mb);
    let w = if lack <= 0. {
        free * a / (a + b)
    } else if giving == Giving::SecondFirst {
        ma.max(a - (lack - spare_b).max(0.))
    } else if spare_a + spare_b > 0. {
        ma.max(a - lack * spare_a / (spare_a + spare_b))
    } else {
        a
    };
    w.round()
}

/// Set the shares of the side-by-side splits of `n`, `w` wide, from the tiles' own widths
/// (`tShare`). Heights keep their shares.
pub fn share_widths<T>(n: &mut TileTree<T>, w: f64, own: &impl Fn(&T) -> f64, m: &Mins<T>) {
    let TileTree::Split(s) = n else {
        return;
    };
    let (wa, wb) = match s.dir {
        SplitDir::Column => (w, w),
        SplitDir::Row => {
            let free = w - m.gap;
            let a = (own_w(&s.a, own, m), min_w(&s.a, m));
            let b = (own_w(&s.b, own, m), min_w(&s.b, m));
            let wa = cut(a, b, free, Giving::Both);
            s.share = wa / free;
            (wa, free - wa)
        }
    };
    share_widths(&mut s.a, wa, own, m);
    share_widths(&mut s.b, wb, own, m);
}

// ---------------------------------------------------------------- moving an edge or a gutter

/// Which edge of a tree moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Its left or top one.
    First,
    /// Its right or bottom one.
    Last,
}

/// Tree `n`, `was` px along `dir` when it was `start`, is `size` px now because its `edge` moved
/// (`tPush`): only the tiles at that edge change, the next ones behind them once those are at
/// their minimum. Counted from `start`, so dragging back brings every size back.
pub fn push<T>(
    n: &mut TileTree<T>,
    start: &TileTree<T>,
    (was, size): (f64, f64),
    edge: Edge,
    dir: SplitDir,
    m: &Mins<T>,
) {
    let (TileTree::Split(n), TileTree::Split(s)) = (n, start) else {
        return;
    };
    if s.dir != dir {
        push(&mut n.a, &s.a, (was, size), edge, dir, m);
        push(&mut n.b, &s.b, (was, size), edge, dir, m);
        return;
    }
    let (free0, free) = (was - m.gap, size - m.gap);
    let a0 = first_size(s, free0, m);
    let b0 = free0 - a0;
    let a = match edge {
        Edge::First => (a0 + size - was).max(least(&s.a, dir, m)),
        Edge::Last => free - (b0 + size - was).max(least(&s.b, dir, m)),
    };
    n.share = if size == was && a == a0 {
        s.share
    } else {
        a / free
    };
    push(&mut n.a, &s.a, (a0, a), edge, dir, m);
    push(&mut n.b, &s.b, (b0, free - a), edge, dir, m);
}

/// A split on the way down to the one whose gutter moves.
struct Step {
    /// Which child of its parent it is (the root: false).
    second: bool,
    dir: SplitDir,
    /// The split's size along its own direction, its first child's part, and the least both take.
    size: f64,
    a: f64,
    least: (f64, f64),
}

/// The way from the root of `n`, `size` px, to split `i` ([`Laid::splits`] order).
fn way<T>(n: &TileTree<T>, i: usize, size: (f64, f64), m: &Mins<T>) -> Option<Vec<Step>> {
    fn count<T>(n: &TileTree<T>) -> usize {
        match n {
            TileTree::Leaf(_) => 0,
            TileTree::Split(s) => count(&s.a) + count(&s.b) + 1,
        }
    }
    fn walk<T>(
        n: &TileTree<T>,
        i: usize,
        (w, h): (f64, f64),
        second: bool,
        m: &Mins<T>,
        out: &mut Vec<Step>,
    ) -> bool {
        let TileTree::Split(s) = n else {
            return false;
        };
        let size = match s.dir {
            SplitDir::Row => w,
            SplitDir::Column => h,
        };
        let a = first_size(s, size - m.gap, m);
        out.push(Step {
            second,
            dir: s.dir,
            size,
            a,
            least: (least(&s.a, s.dir, m), least(&s.b, s.dir, m)),
        });
        let (first, next) = (count(&s.a), count(&s.b));
        if i == first + next {
            return true;
        }
        let sized = |along: f64| match s.dir {
            SplitDir::Row => (along, h),
            SplitDir::Column => (w, along),
        };
        if i < first {
            walk(&s.a, i, sized(a), false, m, out)
        } else {
            walk(&s.b, i - first, sized(size - m.gap - a), true, m, out)
        }
    }
    let mut out = vec![];
    walk(n, i, size, false, m, &mut out).then_some(out)
}

/// The gutter of split `i` of tree `n` (`start` and `size` px at the press) moves by `by` px
/// (`gutMove`): the tiles on its two sides give and take; what they cannot give, the next gutter
/// on that side gives, and past the last one `beyond`: it moves what stands beside the whole tree
/// by so many px, sideways only, sets this tree's shares for it, and says how far it went.
pub fn move_gutter<T>(
    n: &mut TileTree<T>,
    start: &TileTree<T>,
    size: (f64, f64),
    i: usize,
    by: (f64, f64),
    m: &Mins<T>,
    beyond: &mut dyn FnMut(&mut TileTree<T>, f64) -> f64,
) {
    let way = way(start, i, size, m).unwrap_or_default();
    let d = match way.last().map(|s| s.dir) {
        Some(SplitDir::Row) => by.0,
        Some(SplitDir::Column) => by.1,
        None => return,
    };
    gutter(n, start, &way, d.round(), m, beyond);
}

fn gutter<T>(
    root: &mut TileTree<T>,
    start: &TileTree<T>,
    way: &[Step],
    d: f64,
    m: &Mins<T>,
    beyond: &mut dyn FnMut(&mut TileTree<T>, f64) -> f64,
) -> f64 {
    let Some(at) = way.last() else {
        return 0.;
    };
    let all = at.size - m.gap;
    let lo = at.least.0;
    let hi = lo.max(all - at.least.1);
    let a1 = at.a + d;
    let over = if a1 > hi {
        a1 - hi
    } else if a1 < lo {
        a1 - lo
    } else {
        0.
    };
    let mut got = 0.;
    if over != 0. {
        // The nearest split outside this one, the same way round, whose gutter is on that side.
        let outer = (0..way.len() - 1)
            .rev()
            .find(|&k| way[k].dir == at.dir && way[k + 1].second == (over < 0.));
        got = match outer {
            Some(k) => gutter(root, start, &way[..=k], over, m, beyond),
            None if at.dir == SplitDir::Row => beyond(root, over),
            None => 0.,
        };
    }
    let free = all + got.abs();
    let a = if over > 0. {
        hi + got
    } else if over < 0. {
        lo
    } else {
        a1
    };
    let (mut n, mut s) = (root, start);
    for step in &way[1..] {
        let (TileTree::Split(n2), TileTree::Split(s2)) = (n, s) else {
            return 0.;
        };
        (n, s) = if step.second {
            (&mut n2.b, &s2.b)
        } else {
            (&mut n2.a, &s2.a)
        };
    }
    if let (TileTree::Split(n), TileTree::Split(s)) = (n, s) {
        n.share = if a == at.a && got == 0. {
            s.share
        } else {
            a / free
        };
        push(&mut n.a, &s.a, (at.a, a), Edge::Last, at.dir, m);
        push(
            &mut n.b,
            &s.b,
            (all - at.a, free - a),
            Edge::First,
            at.dir,
            m,
        );
    }
    d - over + got
}

// ---------------------------------------------------------------- taking out and putting in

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
/// only tile). Its neighbour takes its room.
pub fn remove<T: Copy + PartialEq>(
    n: TileTree<T>,
    t: T,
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
        section: None,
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
    let (a, left_a) = remove(s.a, t);
    let (b, left_b) = remove(s.b, t);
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

/// Tree `n` with leaf `at` split to hold `new` on `side` of it, half each (`tInsert`).
pub fn insert_at<T: Copy + PartialEq>(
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

/// Every tile `from` of `n` becomes `to`.
pub fn rename<T: PartialEq + Copy>(n: &mut TileTree<T>, from: T, to: T) {
    match n {
        TileTree::Leaf(t) if *t == from => *t = to,
        TileTree::Leaf(_) => {}
        TileTree::Split(s) => {
            rename(&mut s.a, from, to);
            rename(&mut s.b, from, to);
        }
    }
}

/// The two trees hold the same tiles in the same splits, the shares equal to 4 digits (`tSigOf`).
pub fn same<T: PartialEq>(a: &TileTree<T>, b: &TileTree<T>) -> bool {
    match (a, b) {
        (TileTree::Leaf(a), TileTree::Leaf(b)) => a == b,
        (TileTree::Split(a), TileTree::Split(b)) => {
            a.dir == b.dir
                && (a.share - b.share).abs() < 5e-5
                && same(&a.a, &b.a)
                && same(&a.b, &b.b)
        }
        _ => false,
    }
}

/// Which of `cands` the pointer at `at` is on and which of its edges is nearest (`dropSide`), in
/// the order left, right, top, bottom on a tie. `near`: a point on none counts for the nearest.
pub fn drop_side<T: Copy>(
    cands: impl IntoIterator<Item = (T, Rect)>,
    at: (f32, f32),
    near: bool,
) -> Option<(T, TileSide)> {
    let mut best = None;
    let mut best_d = f32::INFINITY;
    for (k, r) in cands.into_iter().filter(|(_, r)| r.w > 0. && r.h > 0.) {
        let dx = (r.x - at.0).max(0.).max(at.0 - r.x - r.w);
        let dy = (r.y - at.1).max(0.).max(at.1 - r.y - r.h);
        let d = dx * dx + dy * dy;
        if d >= best_d || (d > 0. && !near) {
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
