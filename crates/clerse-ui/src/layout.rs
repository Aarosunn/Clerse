//! The workbench arrangement (canvas-1): Parked column on the left, the main thread tall in the
//! centre, branches stacked down the right column, open attachments ("Changes") below them or in
//! a further column. Pure: no gpui. Metrics are canvas-1's fixture rects.
//!
//! Router precondition (route.rs: lines in one gutter keep their top-to-bottom order at both
//! ends): the caller passes branches in tree order and changes in source order, so lines from the
//! main thread to the branch column keep their order. Where the tree does not allow it: a change
//! opened from a message above a later fork sits below that fork's branch window (Changes is its
//! own section under Branches), and a nested fork's line starts in the branch column itself, so
//! both can swap with a main-thread line in the same gutter.

use crate::route::{LANE_OFFSET, lane_gap};
use crate::scene::{Dot, Rect, Section, SectionId};
use clerse_theme::tokens::{DIFF_WIN_W, FOLD_BASE, FOLD_TAB};

pub const PARKED: SectionId = 1;
pub const MAIN: SectionId = 2;
pub const BRANCHES: SectionId = 3;
pub const CHANGES: SectionId = 4;

/// Top of every column's fill (the 26 px section head sits above it).
const TOP: f32 = 104.;
/// Fill bottom to the next fill top in one column (head included).
const SECTION_GAP: f32 = 52.;
/// Between columns' fills.
const COLUMN_GAP: f32 = 34.;

/// One column's metrics: fill x and width, window inset, window size and spacing.
struct Col {
    x: f32,
    w: f32,
    inset: f32,
    win_w: f32,
    win_h: f32,
    gap: f32,
    pad_top: f32,
    pad_bottom: f32,
}

const PARKED_COL: Col = Col {
    x: 96.,
    w: 249.,
    inset: 14.,
    win_w: 221.,
    win_h: FOLD_TAB + FOLD_BASE,
    gap: 11.,
    pad_top: 13.,
    pad_bottom: 40.,
};
const MAIN_COL: Col = Col {
    x: 364.,
    w: 547.,
    inset: 18.,
    win_w: 511.,
    win_h: 773.,
    gap: 0.,
    pad_top: 20.,
    pad_bottom: 35.,
};
const SIDE_COL: Col = Col {
    x: 945.,
    w: 613.,
    inset: 15.,
    win_w: 588.,
    win_h: 220.,
    gap: 31.,
    pad_top: 17.,
    pad_bottom: 23.,
};

/// Free strip between the main window's right edge and the side column's windows (893..960).
const GUTTER: f32 = SIDE_COL.x + SIDE_COL.inset - (MAIN_COL.x + MAIN_COL.inset + MAIN_COL.win_w);

/// How far the side columns move right so `lanes` lines fit the gutter left of them without
/// squeezing (route.rs: [`LANE_OFFSET`] each side plus the lane span). 0 up to 5 lanes (5 apart
/// from 4 lanes on: 23 + 20 + 23 = 66 fits canvas-1's 67).
fn gutter_shift(lanes: usize) -> f32 {
    let span = lanes.saturating_sub(1) as f32 * lane_gap(lanes);
    (2. * LANE_OFFSET + span - GUTTER).max(0.)
}

/// Window counts per section; the main thread is one window or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub parked: usize,
    pub main: bool,
    pub branches: usize,
    pub changes: usize,
}

/// Rects per section, in the order the counts were given. Sections only exist when they have
/// windows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub sections: Vec<Section>,
    pub parked: Vec<Rect>,
    pub main: Option<Rect>,
    pub branches: Vec<Rect>,
    pub changes: Vec<Rect>,
}

/// Stack `n` windows down `col` from `top`: (section fill, window rects). Window `i` is
/// `heights[i]` tall when given, else the column's `win_h`.
fn stack(col: &Col, x: f32, top: f32, n: usize, heights: &[f32]) -> (Rect, Vec<Rect>) {
    let mut y = top + col.pad_top;
    let rects: Vec<Rect> = (0..n)
        .map(|i| {
            let h = heights.get(i).copied().unwrap_or(col.win_h);
            let r = Rect {
                x: x + col.inset,
                y,
                w: col.win_w,
                h,
            };
            y += h + col.gap;
            r
        })
        .collect();
    let inner = rects.last().map_or(0., |r| r.y + r.h - (top + col.pad_top));
    let fill = Rect {
        x,
        y: top,
        w: col.w,
        h: col.pad_top + inner + col.pad_bottom,
    };
    (fill, rects)
}

fn section(id: SectionId, label: &str, count: Option<u32>, rect: Rect) -> Section {
    Section {
        id,
        label: label.into(),
        count,
        detail: None,
        dot: Dot::None,
        label_inset: 0.,
        rect,
    }
}

/// Dwindle tiling of `area` into `n` rects, `gap` apart: the first takes the left half, the rest
/// split the right half top/bottom, then that remainder left/right, and so on; the last takes
/// whatever remains.
pub fn dwindle(area: Rect, n: usize, gap: f32) -> Vec<Rect> {
    let mut rest = area;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i + 1 == n {
            out.push(rest);
        } else if i % 2 == 0 {
            let w = (rest.w - gap) / 2.;
            out.push(Rect { w, ..rest });
            rest = Rect {
                x: rest.x + w + gap,
                w,
                ..rest
            };
        } else {
            let h = (rest.h - gap) / 2.;
            out.push(Rect { h, ..rest });
            rest = Rect {
                y: rest.y + h + gap,
                h,
                ..rest
            };
        }
    }
    out
}

/// `branch_heights[i]`: height of branch window `i` (missing ones get the default 220).
pub fn workbench(c: Counts, branch_heights: &[f32]) -> Layout {
    let mut out = Layout::default();
    // Every branch and change window has one incoming line, and they all cross the gutter left
    // of the side column (main-thread lines, and nested forks leaving the branch column).
    // ponytail: an upper bound. route.rs counts the lines actually sharing that gutter (a
    // change opened from the branch column, or lines entering a further Changes column through
    // a gap, may not), so the gutter can come out a few lanes wider than needed.
    let side_x = SIDE_COL.x + gutter_shift(c.branches + c.changes);
    // More windows than fit just extend a column downward: the canvas pans.
    if c.parked > 0 {
        let (fill, rects) = stack(&PARKED_COL, PARKED_COL.x, TOP, c.parked, &[]);
        out.sections
            .push(section(PARKED, "Parked", Some(c.parked as u32), fill));
        out.parked = rects;
    }
    let main_bottom = if c.main {
        let (fill, rects) = stack(&MAIN_COL, MAIN_COL.x, TOP, 1, &[]);
        out.sections.push(section(MAIN, "Main thread", None, fill));
        out.main = rects.first().copied();
        fill.y + fill.h
    } else {
        TOP + MAIN_COL.pad_top + MAIN_COL.win_h + MAIN_COL.pad_bottom
    };
    let mut changes_top = TOP;
    if c.branches > 0 {
        let (fill, rects) = stack(&SIDE_COL, side_x, TOP, c.branches, branch_heights);
        out.sections
            .push(section(BRANCHES, "Branches", Some(c.branches as u32), fill));
        out.branches = rects;
        changes_top = fill.y + fill.h + SECTION_GAP;
    }
    if c.changes > 0 {
        let mut col = SIDE_COL;
        col.win_h = 200.;
        // Wide enough for a side-by-side diff.
        col.win_w = DIFF_WIN_W;
        col.w = DIFF_WIN_W + SIDE_COL.w - SIDE_COL.win_w;
        // Below Branches while that keeps it beside the main thread, else a further column.
        let n = c.changes as f32;
        let changes_h = col.pad_top + n * col.win_h + (n - 1.) * col.gap + col.pad_bottom;
        let x = if changes_top + changes_h > main_bottom {
            changes_top = TOP;
            side_x + SIDE_COL.w + COLUMN_GAP
        } else {
            side_x
        };
        let (fill, rects) = stack(&col, x, changes_top, c.changes, &[]);
        out.sections
            .push(section(CHANGES, "Changes", Some(c.changes as u32), fill));
        out.changes = rects;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlaps(a: &Rect, b: &Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    #[test]
    fn dwindle_splits_right_then_down_then_right() {
        let a = Rect {
            x: 0.,
            y: 0.,
            w: 100.,
            h: 80.,
        };
        let r = |x, y, w, h| Rect { x, y, w, h };
        assert_eq!(dwindle(a, 1, 10.), vec![a]);
        assert_eq!(
            dwindle(a, 2, 10.),
            vec![r(0., 0., 45., 80.), r(55., 0., 45., 80.)]
        );
        assert_eq!(
            dwindle(a, 4, 10.),
            vec![
                r(0., 0., 45., 80.),
                r(55., 0., 45., 35.),
                r(55., 45., 17.5, 35.),
                r(72.5 + 10., 45., 17.5, 35.),
            ]
        );
        // Three or more: no two overlap, all stay inside the area.
        for n in 1..8 {
            let t = dwindle(a, n, 4.);
            assert_eq!(t.len(), n);
            for (i, x) in t.iter().enumerate() {
                assert!(x.x >= 0. && x.y >= 0. && x.x + x.w <= 100.01 && x.y + x.h <= 80.01);
                for y in &t[i + 1..] {
                    assert!(!overlaps(x, y), "{x:?} {y:?}");
                }
            }
        }
    }

    #[test]
    fn canvas_1_shape() {
        let l = workbench(
            Counts {
                parked: 4,
                main: true,
                branches: 2,
                changes: 1,
            },
            &[],
        );
        let ids: Vec<_> = l.sections.iter().map(|s| s.id).collect();
        assert_eq!(ids, [PARKED, MAIN, BRANCHES, CHANGES]);
        let main = l.main.unwrap();
        assert_eq!((main.x, main.y, main.w, main.h), (382., 124., 511., 773.));
        assert_eq!(l.branches[0].x, 960.);
        // Two branches leave room for Changes in the same column.
        assert_eq!(l.changes[0].x, 960.);
        assert!(l.changes[0].y > l.branches[1].y + l.branches[1].h);
    }

    #[test]
    fn many_lanes_widen_the_gutter_and_heights_stack() {
        let base = |branches| {
            workbench(
                Counts {
                    parked: 0,
                    main: true,
                    branches,
                    changes: 0,
                },
                &[300., 250.],
            )
        };
        // Up to 5 lanes fit canvas-1's gutter; the 6th moves the column.
        assert_eq!(base(3).branches[0].x, 960.);
        assert_eq!(base(5).branches[0].x, 960.);
        assert!(base(6).branches[0].x > 960.);
        // 9 lanes, 5 apart: 23 + 40 + 23 between the windows.
        let l = base(9);
        let main = l.main.unwrap();
        assert_eq!(l.branches[0].x - (main.x + main.w), 86.);
        // Given heights, then the default; one gap between each.
        assert_eq!(l.branches[0].h, 300.);
        assert_eq!(l.branches[1].y, l.branches[0].y + 300. + 31.);
        assert_eq!(l.branches[2].h, 220.);
    }

    #[test]
    fn empty_sections_are_absent_and_long_branches_push_changes_right() {
        let l = workbench(
            Counts {
                parked: 0,
                main: false,
                branches: 5,
                changes: 2,
            },
            &[],
        );
        let ids: Vec<_> = l.sections.iter().map(|s| s.id).collect();
        assert_eq!(ids, [BRANCHES, CHANGES]);
        assert!(l.changes[0].x > l.branches[0].x + l.branches[0].w);
        assert_eq!(l.changes[0].y, l.branches[0].y);
    }

    #[test]
    fn nothing_overlaps_and_windows_sit_in_their_fill() {
        for n in 0..12 {
            let l = workbench(
                Counts {
                    parked: n % 3,
                    main: n % 2 == 0,
                    branches: n,
                    changes: n / 2,
                },
                &[],
            );
            let wins: Vec<Rect> = l
                .parked
                .iter()
                .chain(&l.main)
                .chain(&l.branches)
                .chain(&l.changes)
                .copied()
                .collect();
            for (i, a) in wins.iter().enumerate() {
                for b in &wins[i + 1..] {
                    assert!(!overlaps(a, b), "{a:?} {b:?}");
                }
            }
            for (i, a) in l.sections.iter().enumerate() {
                for b in &l.sections[i + 1..] {
                    assert!(!overlaps(&a.rect, &b.rect));
                }
            }
        }
    }
}
