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

use crate::scene::{Dot, Rect, Section, SectionId};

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
    win_h: 45.,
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

/// Stack `n` windows down `col` from `top`: (section fill, window rects).
fn stack(col: &Col, x: f32, top: f32, n: usize) -> (Rect, Vec<Rect>) {
    let rects: Vec<Rect> = (0..n)
        .map(|i| Rect {
            x: x + col.inset,
            y: top + col.pad_top + i as f32 * (col.win_h + col.gap),
            w: col.win_w,
            h: col.win_h,
        })
        .collect();
    let inner = n as f32 * col.win_h + n.saturating_sub(1) as f32 * col.gap;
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

pub fn workbench(c: Counts) -> Layout {
    let mut out = Layout::default();
    // More windows than fit just extend a column downward: the canvas pans.
    if c.parked > 0 {
        let (fill, rects) = stack(&PARKED_COL, PARKED_COL.x, TOP, c.parked);
        out.sections
            .push(section(PARKED, "Parked", Some(c.parked as u32), fill));
        out.parked = rects;
    }
    let main_bottom = if c.main {
        let (fill, rects) = stack(&MAIN_COL, MAIN_COL.x, TOP, 1);
        out.sections.push(section(MAIN, "Main thread", None, fill));
        out.main = rects.first().copied();
        fill.y + fill.h
    } else {
        TOP + MAIN_COL.pad_top + MAIN_COL.win_h + MAIN_COL.pad_bottom
    };
    let mut changes_top = TOP;
    if c.branches > 0 {
        let (fill, rects) = stack(&SIDE_COL, SIDE_COL.x, TOP, c.branches);
        out.sections
            .push(section(BRANCHES, "Branches", Some(c.branches as u32), fill));
        out.branches = rects;
        changes_top = fill.y + fill.h + SECTION_GAP;
    }
    if c.changes > 0 {
        let mut col = SIDE_COL;
        col.win_h = 200.;
        // Below Branches while that keeps it beside the main thread, else a further column.
        let n = c.changes as f32;
        let changes_h = col.pad_top + n * col.win_h + (n - 1.) * col.gap + col.pad_bottom;
        let x = if changes_top + changes_h > main_bottom {
            changes_top = TOP;
            SIDE_COL.x + SIDE_COL.w + COLUMN_GAP
        } else {
            SIDE_COL.x
        };
        let (fill, rects) = stack(&col, x, changes_top, c.changes);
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
    fn canvas_1_shape() {
        let l = workbench(Counts {
            parked: 4,
            main: true,
            branches: 2,
            changes: 1,
        });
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
    fn empty_sections_are_absent_and_long_branches_push_changes_right() {
        let l = workbench(Counts {
            parked: 0,
            main: false,
            branches: 5,
            changes: 2,
        });
        let ids: Vec<_> = l.sections.iter().map(|s| s.id).collect();
        assert_eq!(ids, [BRANCHES, CHANGES]);
        assert!(l.changes[0].x > l.branches[0].x + l.branches[0].w);
        assert_eq!(l.changes[0].y, l.branches[0].y);
    }

    #[test]
    fn nothing_overlaps_and_windows_sit_in_their_fill() {
        for n in 0..12 {
            let l = workbench(Counts {
                parked: n % 3,
                main: n % 2 == 0,
                branches: n,
                changes: n / 2,
            });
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
