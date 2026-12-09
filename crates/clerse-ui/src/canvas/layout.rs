//! The workbench arrangement (V010-SPEC 2, 6): one row per chat, oldest at the top. A row is the
//! chat window, its branches (each at its parent's bottom-right corner, siblings stacked under
//! each other, then nudged clear: `canvas::branches`, artifact `posBranches`) and its open Views
//! in a column right of that tree. A row's height is its whole tree, so a growing tree pushes the
//! later chats down. The Parked column stays on the left. Pure: no gpui.
//!
//! Lines: a branch's line is an elbow from its parent's side into its near side
//! (`branches::elbow`); Viewer lines cross the gutter left of the Viewer column (route.rs). Rows never share a
//! y-range, so route.rs routes each row on its own.

use crate::app::route::{LANE_OFFSET, lane_gap};
use crate::canvas::branches::{self, Nudged, Spawn};
use crate::canvas::scene::{Dot, Rect, Section, SectionId};
use clerse_theme::tokens::{DIFF_WIN_W, FOLD_BASE, FOLD_TAB};

pub const PARKED: SectionId = 1;
pub const PINNED: SectionId = 2;
/// The first chat's row; chat `i` is `chat_section(i)`.
pub const MAIN: SectionId = 10;

pub fn chat_section(i: usize) -> SectionId {
    MAIN + i as SectionId
}

/// Top of the first fill (the 26 px section head sits above it).
const TOP: f32 = 104.;
/// Fill bottom to the next fill top (head included).
const SECTION_GAP: f32 = 52.;
/// Between columns' fills.
const COLUMN_GAP: f32 = 34.;

/// Parked column: fill x and width, window inset, window size and spacing.
const PARKED_X: f32 = 96.;
const PARKED_W: f32 = 249.;
const PARKED_INSET: f32 = 14.;
const PARKED_WIN_W: f32 = 221.;
const PARKED_GAP: f32 = 11.;
const PARKED_PAD_TOP: f32 = 13.;
const PARKED_PAD_BOTTOM: f32 = 40.;

/// A chat row's fill x and its padding round the windows (canvas-1's main column). `ROW_W`,
/// canvas-1's main column width, only keeps the Pinned column at least that far right; a row's
/// own fill is just its windows' union ([`row_fill`]).
const ROW_X: f32 = 364.;
const ROW_W: f32 = 547.;
const ROW_INSET: f32 = 18.;
const ROW_PAD_TOP: f32 = 20.;
const ROW_PAD_BOTTOM: f32 = 35.;

/// A new chat's size caps (preview `homeSize`): a chat is never created wider or taller.
pub const CHAT_MAX_W: f32 = 860.;
pub const CHAT_MAX_H: f32 = 900.;
/// The smallest chat (preview `place`): below about 390 px the composer's tool row cannot fit.
pub const CHAT_MIN_W: f32 = 390.;
pub const CHAT_MIN_H: f32 = 250.;
/// Canvas kept round a new chat (world px at the home zoom): beside it, and above plus below it.
const CHAT_MARGIN_W: f32 = 140.;
const CHAT_MARGIN_H: f32 = 200.;

/// A new chat's size (preview `homeSize`): the canvas viewport `view_w` x `view_h` (screen px)
/// seen at the home zoom, less a margin, capped at 860 x 900 and at least the smallest chat.
/// Measured at the home zoom so a chat made while zoomed out is not bigger. Also the size a
/// double-click on a resize handle puts back.
pub fn default_chat_size(view_w: f32, view_h: f32, zoom_home: f32) -> (f32, f32) {
    let (w, h) = (view_w / zoom_home, view_h / zoom_home);
    (
        (w - CHAT_MARGIN_W).clamp(CHAT_MIN_W, CHAT_MAX_W),
        (h - CHAT_MARGIN_H).clamp(CHAT_MIN_H, CHAT_MAX_H),
    )
}

/// Pinned files (wide enough for a side-by-side diff).
const VIEWER_H: f32 = 200.;
/// A new View (preview `C.openView`): 460 wide, 720 when it shows a diff (two code columns),
/// as tall as fits a chat (320..460 of the chat's 773). Root of run 7's clipped progress list
/// (200 tall) and of the View running off the screen's right edge (720 wide for every tab).
pub const VIEW_W: f32 = 460.;
pub const VIEW_H: f32 = 460.;
const VIEWER_GAP: f32 = 31.;
/// Free strip between a tree's right edge and its Viewer column (canvas-1: 893..960).
const GUTTER: f32 = 67.;

/// How far a Viewer column moves right so `lanes` lines fit the gutter left of it without
/// squeezing (route.rs: [`LANE_OFFSET`] each side plus the lane span). 0 up to 5 lanes.
fn gutter_shift(lanes: usize) -> f32 {
    let span = lanes.saturating_sub(1) as f32 * lane_gap(lanes);
    (2. * LANE_OFFSET + span - GUTTER).max(0.)
}

/// One chat row to lay out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatIn {
    /// Section label (the chat's title).
    pub label: String,
    /// Its branch windows in tree order (a parent before its children).
    pub branches: Vec<BranchIn>,
    /// Its open Views' widths ([`VIEW_W`], or `DIFF_WIN_W` for one showing a diff).
    pub viewers: Vec<f32>,
    /// The chat window's size (w, h): [`default_chat_size`] as measured when it was made.
    pub size: (f32, f32),
}

/// A branch window: its parent window (`None` = the chat window, `Some(i)` = branch `i` of the
/// same chat, which comes earlier) and its size (w, h), like a chat's ([`ChatIn::size`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BranchIn {
    pub parent: Option<usize>,
    pub size: (f32, f32),
}

/// One chat row's rects, in the order given.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatOut {
    pub main: Rect,
    pub branches: Vec<Rect>,
    pub viewers: Vec<Rect>,
}

/// Rects per section. Sections only exist when they have windows (every chat has one).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub sections: Vec<Section>,
    pub parked: Vec<Rect>,
    pub chats: Vec<ChatOut>,
    pub pinned: Vec<Rect>,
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

/// `n` windows `w` x `h` down from (x, y), `gap` apart.
fn column(x: f32, y: f32, w: f32, h: f32, gap: f32, n: usize) -> Vec<Rect> {
    (0..n)
        .map(|i| Rect {
            x,
            y: y + i as f32 * (h + gap),
            w,
            h,
        })
        .collect()
}

fn right(r: &Rect) -> f32 {
    r.x + r.w
}

fn bottom(r: &Rect) -> f32 {
    r.y + r.h
}

/// One row with its fill top at `top`.
fn row(c: &ChatIn, top: f32) -> ChatOut {
    let main = Rect {
        x: ROW_X + ROW_INSET,
        y: top + ROW_PAD_TOP,
        w: c.size.0,
        h: c.size.1,
    };
    let spawns: Vec<Spawn> = c
        .branches
        .iter()
        .map(|b| Spawn {
            parent: b.parent,
            size: b.size,
        })
        .collect();
    let mut nudged: Vec<Nudged> = branches::place(main, &spawns)
        .into_iter()
        .map(|rect| Nudged {
            rect,
            pinned: false,
        })
        .collect();
    branches::nudge(main, &[], &mut nudged, None);
    let branches: Vec<Rect> = nudged.into_iter().map(|b| b.rect).collect();
    let tree_right = branches.iter().map(right).fold(right(&main), f32::max);
    let x = tree_right + GUTTER + gutter_shift(c.viewers.len());
    let viewers = c
        .viewers
        .iter()
        .enumerate()
        .map(|(i, &w)| Rect {
            x,
            y: main.y + i as f32 * (VIEW_H + VIEWER_GAP),
            w,
            h: VIEW_H,
        })
        .collect();
    ChatOut {
        main,
        branches,
        viewers,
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

/// A chat row's fill round its windows `rects` (canvas px): their union padded by the row's
/// insets, no least width; `None` without a window. [`workbench`] gives each row this fill, and
/// derive fits it again round where the windows are drawn (a drag, a resize, a fold), so the
/// frame follows its section (artifact `C.fitSection`, index.html 4553).
pub fn row_fill(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    let mut rects = rects.into_iter();
    let first = rects.next()?;
    let (l, t, r, b) = rects.fold(
        (first.x, first.y, right(&first), bottom(&first)),
        |(l, t, r, b), w| (l.min(w.x), t.min(w.y), r.max(right(&w)), b.max(bottom(&w))),
    );
    let (x, y) = (l - ROW_INSET, t - ROW_PAD_TOP);
    Some(Rect {
        x,
        y,
        w: r + ROW_INSET - x,
        h: b + ROW_PAD_BOTTOM - y,
    })
}

/// `parked` folded windows in the Parked column, one row per chat (oldest first), and `pinned`
/// pinned files in a column right of the widest row.
pub fn workbench(parked: usize, chats: &[ChatIn], pinned: usize) -> Layout {
    let mut out = Layout::default();
    if parked > 0 {
        let h = FOLD_TAB + FOLD_BASE;
        let rects = column(
            PARKED_X + PARKED_INSET,
            TOP + PARKED_PAD_TOP,
            PARKED_WIN_W,
            h,
            PARKED_GAP,
            parked,
        );
        let inner = parked as f32 * (h + PARKED_GAP) - PARKED_GAP;
        let fill = Rect {
            x: PARKED_X,
            y: TOP,
            w: PARKED_W,
            h: PARKED_PAD_TOP + inner + PARKED_PAD_BOTTOM,
        };
        out.sections
            .push(section(PARKED, "Parked", Some(parked as u32), fill));
        out.parked = rects;
    }
    let mut top = TOP;
    let mut widest = ROW_X + ROW_W;
    for (i, c) in chats.iter().enumerate() {
        let r = row(c, top);
        let wins = std::iter::once(r.main)
            .chain(r.branches.iter().copied())
            .chain(r.viewers.iter().copied());
        // The chat window is the row's top-left one (branches sit under it, Views right of the
        // tree), so the fill starts at ROW_X, `top`.
        let fill = row_fill(wins).expect("a row has its chat window");
        widest = widest.max(right(&fill));
        out.sections
            .push(section(chat_section(i), &c.label, None, fill));
        out.chats.push(r);
        top = bottom(&fill) + SECTION_GAP;
    }
    if pinned > 0 {
        let x = widest + COLUMN_GAP;
        let rects = column(
            x + ROW_INSET,
            TOP + ROW_PAD_TOP,
            DIFF_WIN_W,
            VIEWER_H,
            VIEWER_GAP,
            pinned,
        );
        let fill = Rect {
            x,
            y: TOP,
            w: DIFF_WIN_W + 2. * ROW_INSET,
            h: rects.last().map_or(0., bottom) + ROW_PAD_BOTTOM - TOP,
        };
        out.sections
            .push(section(PINNED, "Pinned", Some(pinned as u32), fill));
        out.pinned = rects;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::branches::BCORNER;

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

    fn chat(branches: &[(Option<usize>, f32)], viewers: usize) -> ChatIn {
        ChatIn {
            label: "c".into(),
            branches: branches
                .iter()
                .map(|&(parent, h)| BranchIn {
                    parent,
                    size: (CHAT_MAX_W, h),
                })
                .collect(),
            viewers: vec![VIEW_W; viewers],
            size: (CHAT_MAX_W, CHAT_MAX_H),
        }
    }

    #[test]
    fn a_new_chat_is_the_canvas_at_home_zoom_less_a_margin() {
        // 720 x 540 screen px at 90% = 800 x 600 world px: 140 off the width, 200 off the height.
        let (w, h) = default_chat_size(720., 540., 0.9);
        assert!(
            (w - 660.).abs() < 1e-3 && (h - 400.).abs() < 1e-3,
            "{w} x {h}"
        );
    }

    #[test]
    fn a_new_chat_is_at_most_860_by_900() {
        assert_eq!(default_chat_size(2000., 1200., 0.9), (860., 900.));
        // Each cap on its own: a wide short canvas, a narrow tall one.
        assert_eq!(default_chat_size(2000., 540., 0.9).0, 860.);
        assert_eq!(default_chat_size(720., 1200., 0.9).1, 900.);
    }

    #[test]
    fn a_new_chat_on_a_tiny_canvas_is_the_smallest_chat() {
        assert_eq!(default_chat_size(300., 200., 0.9), (CHAT_MIN_W, CHAT_MIN_H));
    }

    #[test]
    fn a_chat_window_has_the_size_its_row_was_given() {
        let mut small = chat(&[], 0);
        small.size = (500., 420.);
        let l = workbench(0, &[small, chat(&[], 0)], 0);
        let (a, b) = (l.chats[0].main, l.chats[1].main);
        assert_eq!((a.w, a.h), (500., 420.));
        assert_eq!((b.w, b.h), (CHAT_MAX_W, CHAT_MAX_H));
    }

    #[test]
    fn first_chat_keeps_canvas_1s_place_and_rows_stack_down() {
        let l = workbench(0, &[chat(&[], 0), chat(&[], 1)], 0);
        let a = l.chats[0].main;
        assert_eq!((a.x, a.y, a.w, a.h), (382., 124., 860., 900.));
        let b = l.chats[1].main;
        // Rows = chats: the second sits below the first's whole section, same x.
        assert_eq!(b.x, a.x);
        assert!(b.y > bottom(&l.sections[0].rect));
        assert_eq!(
            l.sections.iter().map(|s| s.id).collect::<Vec<_>>(),
            [MAIN, MAIN + 1]
        );
    }

    #[test]
    fn branches_sit_clear_of_their_parent_and_never_overlap() {
        // 0 and 1 off the chat, 2 off 0, 3 off the chat again, 4 off 2, 5 off 1.
        let l = workbench(
            0,
            &[chat(
                &[
                    (None, 220.),
                    (None, 300.),
                    (Some(0), 220.),
                    (None, 220.),
                    (Some(2), 400.),
                    (Some(1), 220.),
                ],
                0,
            )],
            0,
        );
        let (m, b) = (l.chats[0].main, &l.chats[0].branches);
        // A branch of the chat: its top-left at the chat's bottom-right corner, 24 clear.
        let corner = |p: &Rect| (right(p) + BCORNER, bottom(p) + BCORNER);
        assert_eq!((b[0].x, b[0].y), corner(&m));
        // Siblings stack straight under each other, 24 apart, same x.
        assert_eq!((b[1].x, b[1].y), (b[0].x, bottom(&b[0]) + BCORNER));
        assert_eq!((b[3].x, b[3].y), (b[0].x, bottom(&b[1]) + BCORNER));
        // A branch of a branch: the same rule off its parent branch.
        assert_eq!((b[2].x, b[2].y), corner(&b[0]));
        assert_eq!((b[4].x, b[4].y), corner(&b[2]));
        assert_eq!((b[5].x, b[5].y), corner(&b[1]));
        // No window overlaps another (the chat included).
        let all: Vec<&Rect> = std::iter::once(&m).chain(b).collect();
        for (i, x) in all.iter().enumerate() {
            for y in &all[i + 1..] {
                assert!(!overlaps(x, y), "{x:?} {y:?}");
            }
        }
    }

    #[test]
    fn a_growing_tree_pushes_the_next_chat_down() {
        let small = workbench(0, &[chat(&[], 0), chat(&[], 0)], 0);
        let big = workbench(
            0,
            &[chat(&[(None, 400.), (None, 400.)], 0), chat(&[], 0)],
            0,
        );
        let below = |l: &Layout| l.chats[1].main.y;
        assert!(below(&big) > below(&small));
        // Below the first row's lowest branch.
        let last = big.chats[0].branches[1];
        assert!(below(&big) > bottom(&last));
    }

    #[test]
    fn viewers_sit_right_of_the_tree_and_lanes_widen_their_gutter() {
        let l = workbench(0, &[chat(&[(None, 220.)], 2)], 0);
        let c = &l.chats[0];
        let tree_right = right(&c.branches[0]);
        assert_eq!(c.viewers[0].x, tree_right + GUTTER);
        assert_eq!(c.viewers[0].y, c.main.y);
        assert_eq!(c.viewers[1].y, bottom(&c.viewers[0]) + VIEWER_GAP);
        // A View is the preview's size: room for a progress list, inside the start camera.
        assert_eq!((c.viewers[0].w, c.viewers[0].h), (VIEW_W, VIEW_H));
        let mut wide = chat(&[], 1);
        wide.viewers = vec![DIFF_WIN_W];
        assert_eq!(workbench(0, &[wide], 0).chats[0].viewers[0].w, DIFF_WIN_W);
        // Up to 5 lanes fit; the 6th moves the column.
        let x = |n| workbench(0, &[chat(&[], n)], 0).chats[0].viewers[0].x;
        assert_eq!(x(5), right(&c.main) + GUTTER);
        assert!(x(6) > x(5));
    }

    #[test]
    fn sections_never_overlap_and_hold_their_windows() {
        for n in 0..8 {
            let chats: Vec<ChatIn> = (0..n % 4 + 1)
                .map(|k| {
                    let br: Vec<_> = (0..(n + k) % 4)
                        .map(|i| (if i > 1 { Some(i - 1) } else { None }, 220.))
                        .collect();
                    chat(&br, k % 3)
                })
                .collect();
            let l = workbench(n % 3, &chats, n % 2);
            for (i, a) in l.sections.iter().enumerate() {
                for b in &l.sections[i + 1..] {
                    assert!(!overlaps(&a.rect, &b.rect), "{a:?} {b:?}");
                }
            }
            let rows: Vec<&Section> = l.sections.iter().filter(|s| s.id >= MAIN).collect();
            for (s, c) in rows.iter().zip(&l.chats) {
                for w in std::iter::once(&c.main)
                    .chain(&c.branches)
                    .chain(&c.viewers)
                {
                    assert!(
                        w.x >= s.rect.x
                            && w.y >= s.rect.y
                            && right(w) <= right(&s.rect)
                            && bottom(w) <= bottom(&s.rect),
                        "{w:?} outside {:?}",
                        s.rect
                    );
                }
            }
        }
    }

    #[test]
    fn a_rows_fill_is_its_windows_union_padded_and_follows_them() {
        let l = workbench(0, &[chat(&[(None, 300.)], 1)], 0);
        let c = &l.chats[0];
        let wins = || {
            std::iter::once(c.main)
                .chain(c.branches.iter().copied())
                .chain(c.viewers.iter().copied())
        };
        let fill = l.sections[0].rect;
        assert_eq!(
            row_fill(wins()),
            Some(fill),
            "an untouched row keeps its fill"
        );
        // Every window moved by one delta (a section drag): the fill moves by it.
        let moved = wins().map(|r| Rect {
            x: r.x - 120.,
            y: r.y + 75.,
            ..r
        });
        assert_eq!(
            row_fill(moved),
            Some(Rect {
                x: fill.x - 120.,
                y: fill.y + 75.,
                ..fill
            })
        );
        // A lone narrow window (a chat resized to its least width) gets a fill just round it,
        // no wider (artifact `C.fitSection` has no least width); no window, no fill.
        let one = Rect {
            x: 0.,
            y: 0.,
            w: CHAT_MIN_W,
            h: 50.,
        };
        assert_eq!(
            row_fill([one]),
            Some(Rect {
                x: -ROW_INSET,
                y: -ROW_PAD_TOP,
                w: CHAT_MIN_W + 2. * ROW_INSET,
                h: ROW_PAD_TOP + 50. + ROW_PAD_BOTTOM,
            })
        );
        assert_eq!(row_fill([]), None);
    }
}
