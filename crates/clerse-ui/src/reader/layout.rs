//! Reader layout: side-column entries, placement, geometry, fit and the scroll thumb.

use super::*;

/// Height of a group label row; the label's centre is 7 below its top (reading-2).
pub const LABEL_H: f32 = 14.0;
/// Where the first entry starts below a column's top edge (both mockups: 132 → 148).
pub const COLUMN_PAD: f32 = 16.0;
/// Height of a folded side item (tab plus base).
pub const FOLDED_H: f32 = clerse_theme::tokens::FOLD_TAB + clerse_theme::tokens::FOLD_BASE;

/// One thing a side column lays out top to bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Entry<'a> {
    Label(&'a GroupLabel),
    Item(&'a SideItem),
    /// Members of one stack in column order; the front one carries the body.
    Stack(&'a [SideItem]),
}

impl Entry<'_> {
    /// Message index it sits level with. Labels and stacks flow (a stack has several anchors;
    /// reading-2's stacks sit right under their labels, not level with any one message).
    pub fn anchor(&self) -> Option<usize> {
        match self {
            Entry::Item(i) => i.anchor,
            _ => None,
        }
    }
    /// Height as measured in the scene (labels: [`LABEL_H`]).
    pub fn height(&self) -> f32 {
        match self {
            Entry::Label(_) => LABEL_H,
            Entry::Item(i) => i.rect.h,
            Entry::Stack(s) => s.first().map_or(0.0, |i| i.rect.h),
        }
    }
}

/// A column's entries in order: each group's label, then its items, with the consecutive
/// members of one stack folded into a single entry.
pub fn entries(col: &SideColumn) -> Vec<Entry<'_>> {
    let mut v = vec![];
    for g in &col.groups {
        if let Some(l) = &g.label {
            v.push(Entry::Label(l));
        }
        let mut i = 0;
        while i < g.items.len() {
            match g.items[i].stack {
                Some(k) => {
                    let n = g.items[i..]
                        .iter()
                        .take_while(|it| it.stack == Some(k))
                        .count();
                    v.push(Entry::Stack(&g.items[i..i + n]));
                    i += n;
                }
                None => {
                    v.push(Entry::Item(&g.items[i]));
                    i += 1;
                }
            }
        }
    }
    v
}

/// What one side entry asks of its column (content px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Want {
    /// Level with its reply, or where the user dragged it; None: right after the entry placed
    /// before it.
    pub at: Option<f32>,
    pub h: f32,
    /// Dragged there by the user: placed before the others, which make way.
    pub manual: bool,
}

/// Tops of a column's entries (V010 §8): each sits where it wants when that is free; a taken
/// spot sends it to the next free space at most `room` further down, else it takes the spot and
/// pushes the entries in the way down. Dragged entries go first, then the rest in column order,
/// then `last` (the one just dropped: a taken spot moves it, not the others). Nothing starts
/// above `start`; entries stay `gap` apart.
pub fn place(items: &[Want], start: f32, gap: f32, room: f32, last: Option<usize>) -> Vec<f32> {
    let n = items.len();
    let last = last.filter(|&i| i < n);
    let mut order: Vec<usize> = (0..n)
        .filter(|&i| items[i].manual && Some(i) != last)
        .collect();
    order.sort_by(|&a, &b| {
        let at = |i: usize| items[i].at.unwrap_or(start);
        at(a).total_cmp(&at(b))
    });
    order.extend((0..n).filter(|&i| !items[i].manual && Some(i) != last));
    order.extend(last);
    let bottom = |ys: &[f32], j: usize| ys[j] + items[j].h + gap;
    let mut ys = vec![0.0; n];
    let mut done: Vec<usize> = Vec::with_capacity(n);
    let mut flow = start;
    for i in order {
        let h = items[i].h;
        let want = items[i].at.unwrap_or(flow).max(start);
        let free = |y: f32, ys: &[f32]| {
            done.iter()
                .all(|&j| y + h + gap <= ys[j] || y >= bottom(ys, j))
        };
        // Candidates: the wanted spot, then just below each placed entry.
        let spot = std::iter::once(want)
            .chain(done.iter().map(|&j| bottom(&ys, j)))
            .filter(|&y| y >= want && y <= want + room && free(y, &ys))
            .min_by(f32::total_cmp);
        ys[i] = spot.unwrap_or(want);
        if spot.is_none() {
            // No room nearby: take the spot and push everything in the way down, in order.
            let mut floor = ys[i] + h + gap;
            let mut hit: Vec<usize> = done
                .iter()
                .copied()
                .filter(|&j| bottom(&ys, j) > ys[i])
                .collect();
            hit.sort_by(|&a, &b| ys[a].total_cmp(&ys[b]));
            for j in hit {
                ys[j] = ys[j].max(floor);
                floor = floor.max(bottom(&ys, j));
            }
        }
        done.push(i);
        flow = ys[i] + h + gap;
    }
    ys
}

/// Screen layout of the Reader: the two column widths the mockups show. `e` switches them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub left: Rect,
    pub right: Rect,
    /// Thread pane left edge and width.
    pub thread_x: f32,
    pub thread_w: f32,
}

/// Narrow right column (reading-1) or wide (reading-2), measured.
pub fn geometry(wide: bool) -> Geometry {
    let r = |x, w| Rect {
        x,
        y: 132.0,
        w,
        h: 826.0,
    };
    if wide {
        Geometry {
            left: r(96.0, 260.0),
            right: r(996.0, 564.0),
            thread_x: 386.0,
            thread_w: 580.0,
        }
    } else {
        Geometry {
            left: r(96.0, 320.0),
            right: r(1096.0, 464.0),
            thread_x: 446.0,
            thread_w: 620.0,
        }
    }
}

/// The Reader in a real window: which columns show and where. [`geometry`] is its value at
/// 1600 x 1000 (the scene's coordinates); this is what the view draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReaderFit {
    /// None: hidden (too narrow); the thread's meta row names it with its count.
    pub left: Option<Rect>,
    pub right: Option<Rect>,
    pub thread_x: f32,
    pub thread_w: f32,
    /// Thread body height (from [`THREAD_TOP`] to 18 above the canvas bottom).
    pub thread_h: f32,
}

/// Top of the thread body and of the side columns; the columns stop 24 above the canvas bottom.
pub const THREAD_TOP: f32 = 132.0;
const COLUMN_BOTTOM: f32 = 24.0;
/// The thread body stops 18 above the canvas bottom (reading-1: 964 of 982).
const THREAD_BOTTOM: f32 = 18.0;
/// Between the columns, and the canvas margins left and right of them (reading-1: 446 − 416,
/// 96 − 72, 1582 − 1560).
const COLUMN_GAP: f32 = 30.0;
const MARGIN_L: f32 = 24.0;
const MARGIN_R: f32 = 22.0;
/// Narrowest left column, thread and right column; side columns grow to 1.4x their width.
const LEFT_MIN: f32 = 220.0;
const THREAD_MIN: f32 = 440.0;
const RIGHT_MIN: f32 = 300.0;
const SIDE_GROWTH: f32 = 1.4;

/// The Reader in canvas `c` (window px, `views::fit::canvas_rect`). The thread keeps its mockup width as its maximum reading
/// width. Wider windows: the side columns grow (to 1.4x), then the margins take the rest, so
/// the three stay centred together. Narrower: the side columns shrink to their minimums first,
/// then the thread to its minimum; then the left column hides (below ~1156 px), then the right
/// one (below ~906 px) and the thread stands alone, centred, at most its reading width.
pub fn fit(wide: bool, c: Rect) -> ReaderFit {
    let d = geometry(wide);
    let room = c.w - MARGIN_L - MARGIN_R;
    let all = LEFT_MIN + THREAD_MIN + RIGHT_MIN + 2.0 * COLUMN_GAP;
    let (show_l, show_r) = if room >= all {
        (true, true)
    } else {
        (false, room >= THREAD_MIN + RIGHT_MIN + COLUMN_GAP)
    };
    let (mut l, mut t, mut r) = (d.left.w, d.thread_w, d.right.w);
    if !show_l {
        l = 0.0;
    }
    if !show_r {
        r = 0.0;
    }
    let gaps = COLUMN_GAP * (usize::from(show_l) + usize::from(show_r)) as f32;
    let mut extra = room - (l + t + r + gaps);
    if extra >= 0.0 {
        // Grow the side columns in proportion to their widths, up to 1.4x.
        let grow = (l + r) * (SIDE_GROWTH - 1.0);
        let k = if grow > 0.0 {
            (extra / grow).min(1.0)
        } else {
            0.0
        };
        let (dl, dr) = (l * (SIDE_GROWTH - 1.0) * k, r * (SIDE_GROWTH - 1.0) * k);
        l += dl;
        r += dr;
        extra -= dl + dr;
    } else {
        // Shrink the side columns in proportion to their slack, then the thread.
        let short = -extra;
        let (sl, sr) = (
            if show_l { l - LEFT_MIN } else { 0.0 },
            if show_r { r - RIGHT_MIN } else { 0.0 },
        );
        let k = if sl + sr > 0.0 {
            (short / (sl + sr)).min(1.0)
        } else {
            0.0
        };
        l -= sl * k;
        r -= sr * k;
        let rest = short - (sl + sr) * k;
        t = (t - rest).max(THREAD_MIN.min(room));
        extra = (room - (l + t + r + gaps)).max(0.0);
    }
    let x0 = c.x + MARGIN_L + extra / 2.0;
    let col = |x, w| Rect {
        x,
        y: THREAD_TOP,
        w,
        h: c.y + c.h - COLUMN_BOTTOM - THREAD_TOP,
    };
    let thread_x = if show_l { x0 + l + COLUMN_GAP } else { x0 };
    ReaderFit {
        left: show_l.then(|| col(x0, l)),
        right: show_r.then(|| col(thread_x + t + COLUMN_GAP, r)),
        thread_x,
        thread_w: t,
        thread_h: c.y + c.h - THREAD_BOTTOM - THREAD_TOP,
    }
}

/// Side items are inset 14 px on the left and 24 on the right (room for the thumb) of the column.
pub fn item_x_w(col: Rect) -> (f32, f32) {
    (col.x + 14.0, col.w - 38.0)
}

/// Scrollbar thumb for a column scrolled `scroll` px into `content_h` px of content, in screen px:
/// the track runs 16.5 below the column top to 7.5 above its bottom, 12 px in from its right edge.
/// None when everything fits.
pub fn thumb(col: Rect, content_h: f32, scroll: f32) -> Option<Thumb> {
    if content_h <= col.h + 0.5 {
        return None;
    }
    let track = col.h - 24.0;
    Some(Thumb {
        x: col.x + col.w - 12.0,
        y: col.y + 16.5 + track * (scroll / content_h),
        h: track * col.h / content_h,
    })
}
