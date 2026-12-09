//! C0: the suggestion list that bulges up out of the composer's top edge (artifact `.cpop.csug`,
//! index.html 1047-1060): on the right, 34 px in from the composer's right edge, the box's own
//! fill, 12 px top corners, concave 14 px joins left and right where it meets the composer; it
//! rises out of the edge on open (`sugUp` .26 s) and sinks back on close (`sugDown` .16 s).
//! Used by the `/` menu (C20b) and `@file` completion (C22u); rows come from the caller.
//!
//! Geometry is pure, in design px. The list scrolls by the caller's `scroll` offset (keyboard
//! driven: [`suggest_scroll`] keeps the cursor row in view), so the element holds no state.

use super::*;
use crate::motion;
use crate::shapes::{self, Outline};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, point, size,
};
use std::ops::Range;
use std::rc::Rc;

/// Called with the index of the row picked with the pointer.
pub type PickHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One suggestion: its text (mono), the byte range of it that matches what was typed (drawn in
/// the accent, the artifact's `<b>`), and an optional note on the right (`<small>`). `dimmed`:
/// a row that can't run here (the `/` menu's terminal-only commands, `.na`).
#[derive(Clone, Debug, PartialEq)]
pub struct SuggestRow {
    pub label: SharedString,
    pub matched: Range<usize>,
    pub note: Option<SharedString>,
    pub dimmed: bool,
}

/// The colour of a row's text outside its match: dimmed (`.na`) wins, then the cursor row's
/// cream (`.on`), else the list's text colour. The match itself is always the accent.
pub fn suggest_text_color(on: bool, dimmed: bool) -> u32 {
    if dimmed {
        TEXT_HINT
    } else if on {
        CREAM
    } else {
        SUGGEST_TEXT
    }
}

/// The match range inside a `len`-byte label: clamped to it, and never reversed (a reversed
/// range would draw text twice).
fn match_in(matched: &Range<usize>, len: usize) -> Range<usize> {
    let start = matched.start.min(len);
    start..matched.end.clamp(start, len)
}

/// Where the list goes for a composer at `composer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SuggestGeom {
    /// The body (without the joins): its bottom on the composer's top edge.
    pub body: Bounds<f32>,
    /// Height of the rows' viewport (the body less its padding).
    pub list_h: f32,
    /// How many rows the viewport shows whole.
    pub visible: usize,
    /// How many rows there are in all (scrolled through when more than `visible`).
    pub rows: usize,
    /// A row's height.
    pub row_h: f32,
}

/// The list's geometry: `content_w` is the width its rows want (the caller measures or
/// estimates it); the list is at least `SUGGEST_MIN_W` (that wins, as CSS `min-width` does),
/// otherwise no wider than the composer less `SUGGEST_KEEP_LEFT`. `rows` rows of `row_h`, at
/// most `max_rows` shown before it scrolls.
pub fn suggest_geom(
    composer: Bounds<f32>,
    content_w: f32,
    rows: usize,
    row_h: f32,
    max_rows: usize,
) -> SuggestGeom {
    let max_w = composer.size.width - SUGGEST_KEEP_LEFT;
    let w = content_w.min(max_w).max(SUGGEST_MIN_W);
    let visible = rows.min(max_rows);
    let list_h = if visible == 0 {
        0.
    } else {
        visible as f32 * row_h + (visible - 1) as f32 * SUGGEST_ROW_GAP
    };
    let (pt, _, pb, _) = SUGGEST_PAD;
    let h = pt + list_h + pb;
    let right = composer.origin.x + composer.size.width - SUGGEST_RIGHT;
    SuggestGeom {
        body: Bounds::new(point(right - w, composer.origin.y - h), size(w, h)),
        list_h,
        visible,
        rows,
        row_h,
    }
}

impl SuggestGeom {
    /// Where the element [`suggest_list`] returns goes: the body's origin less the left join.
    pub fn origin(&self) -> Point<f32> {
        point(self.body.origin.x - SUGGEST_JOIN, self.body.origin.y)
    }

    /// The furthest the rows scroll: all rows' height less the viewport's (0 when they fit).
    pub fn max_scroll(&self) -> f32 {
        let all = self.rows as f32 * (self.row_h + SUGGEST_ROW_GAP) - SUGGEST_ROW_GAP;
        (all - self.list_h).max(0.)
    }
}

/// The list's outline (screen px, `k` px per design px) for a body at `body`.
pub fn suggest_outline(body: Bounds<f32>, k: f32) -> Outline {
    shapes::top_bulge(body, SUGGEST_RADIUS * k, SUGGEST_JOIN * k)
}

/// The scroll offset that shows row `cursor` whole, moving as little as possible from `scroll`
/// (like `scrollIntoView({ block: "nearest" })`). A `scroll` left over from a longer list (the
/// filter dropped rows) is first clamped to this list's range, so no blank space shows below
/// its last row.
pub fn suggest_scroll(cursor: usize, scroll: f32, g: &SuggestGeom) -> f32 {
    let scroll = scroll.clamp(0., g.max_scroll());
    let top = cursor as f32 * (g.row_h + SUGGEST_ROW_GAP);
    let bottom = top + g.row_h;
    if top < scroll {
        top
    } else if bottom > scroll + g.list_h {
        bottom - g.list_h
    } else {
        scroll
    }
}

/// The suggestion list for `g`: `rows`, the `cursor` row lit, scrolled by `scroll` design px.
/// `key` keys the rise (or, with `closing`, the sink); a closing list stays drawn until the
/// caller drops it after `SUGGEST_CLOSE_MS`. Place it at [`SuggestGeom::origin`].
pub fn suggest_list(
    g: SuggestGeom,
    rows: Vec<SuggestRow>,
    cursor: usize,
    scroll: f32,
    closing: bool,
    key: impl Into<ElementId>,
    on_pick: PickHandler,
) -> AnyElement {
    let (w, h) = (g.body.size.width, g.body.size.height);
    let shape = canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window, _| {
            let k = f32::from(window.rem_size()) / 16.;
            let j = SUGGEST_JOIN * k;
            let body = Bounds::new(
                point(f32::from(b.origin.x) + j, f32::from(b.origin.y)),
                size(f32::from(b.size.width) - 2. * j, f32::from(b.size.height)),
            );
            if let Some(path) = suggest_outline(body, k).to_path(None) {
                window.paint_path(path, color(SUGGEST_BG));
            }
        },
    )
    .absolute()
    .size_full();
    let (pt, pr, _, pl) = SUGGEST_PAD;
    let list = div()
        .absolute()
        .left_0()
        .top(u(-scroll))
        .w_full()
        .flex()
        .flex_col()
        .gap(u(SUGGEST_ROW_GAP))
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(i, r)| suggest_row(i, r, i == cursor, g.row_h, on_pick.clone())),
        );
    let body = div()
        .absolute()
        .left(u(SUGGEST_JOIN + pl))
        .top(u(pt))
        .w(u(w - pl - pr))
        .h(u(g.list_h))
        .overflow_hidden()
        .child(list);
    let content = div()
        .absolute()
        .left_0()
        .bottom_0()
        .w(u(w + 2. * SUGGEST_JOIN))
        .h(u(h))
        // A press on the list keeps the composer's focus (the artifact's `mousedown`
        // preventDefault) and never reaches the chat or canvas behind it; the row's click picks.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(shape)
        .child(body);
    // The clip rises from the composer's edge: anchored at the bottom, its height grows.
    let clip = div()
        .absolute()
        .left_0()
        .bottom_0()
        .w_full()
        .overflow_hidden()
        .child(content);
    let clip = if closing {
        motion::animate_eased(
            clip,
            key,
            motion::dur(SUGGEST_CLOSE_MS),
            |t| t * t * t,
            move |d, t| d.h(u(h * (1. - t))),
        )
    } else {
        motion::animate(clip, key, motion::dur(SUGGEST_OPEN_MS), move |d, t| {
            d.h(u(h * t))
        })
    };
    div()
        .relative()
        .w(u(w + 2. * SUGGEST_JOIN))
        .h(u(h))
        .child(clip)
        .into_any_element()
}

fn suggest_row(i: usize, r: SuggestRow, on: bool, row_h: f32, on_pick: PickHandler) -> AnyElement {
    let label = r.label.to_string();
    let m = match_in(&r.matched, label.len());
    let part = |range: Range<usize>, c: u32| {
        label
            .get(range)
            .filter(|t| !t.is_empty())
            .map(|t| mono(12.5, c).child(SharedString::from(t.to_string())))
    };
    let rest = suggest_text_color(on, r.dimmed);
    let text_run = div()
        .flex()
        .min_w_0()
        .overflow_hidden()
        .children(part(0..m.start, rest))
        .children(part(m.clone(), ACCENT_TEXT).map(|d| d.font_weight(WEIGHT_MEDIUM)))
        .children(part(m.end..label.len(), rest));
    let (py, px_) = SUGGEST_ROW_PAD;
    div()
        .id(ElementId::NamedInteger("suggest-row".into(), i as u64))
        .h(u(row_h))
        .flex_none()
        .flex()
        .items_center()
        .gap(u(14.))
        .py(u(py))
        .px(u(px_))
        .rounded(u(SUGGEST_ROW_RADIUS))
        .cursor_pointer()
        .when(on, |d| d.bg(color(SUGGEST_ROW_ON)))
        .hover(|st| st.bg(color(SUGGEST_ROW_ON)))
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_pick(i, w, cx)
        })
        .child(text_run)
        .child(div().flex_1())
        .children(r.note.map(|n| mono(11., TEXT_HINT).flex_none().child(n)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 760 x 120 composer at (100, 600): right edge 860.
    fn composer() -> Bounds<f32> {
        Bounds::new(point(100., 600.), size(760., 120.))
    }

    fn g(rows: usize) -> SuggestGeom {
        suggest_geom(composer(), 420., rows, 27., 6)
    }

    #[test]
    fn the_list_sits_on_the_composer_edge_34_in_from_its_right() {
        let b = g(3).body;
        assert_eq!(b.origin.x + b.size.width, 826.);
        assert_eq!(b.origin.y + b.size.height, 600.);
        assert_eq!(b.size.width, 420.);
        // 6 + 3 rows of 27 with 1 px gaps + 4.
        assert_eq!(b.size.height, 6. + 83. + 4.);
    }

    #[test]
    fn its_width_stays_between_300_and_the_composer_less_110() {
        let w = |content: f32, composer_w: f32| {
            let c = Bounds::new(point(0., 0.), size(composer_w, 100.));
            suggest_geom(c, content, 1, 27., 6).body.size.width
        };
        assert_eq!(w(120., 760.), 300.);
        assert_eq!(w(900., 760.), 650.);
        // min-width wins over max-width on a narrow composer.
        assert_eq!(w(900., 380.), 300.);
    }

    #[test]
    fn at_most_six_rows_show_then_it_scrolls() {
        let six = g(6);
        assert_eq!((six.visible, six.list_h), (6, 167.));
        let many = g(40);
        assert_eq!((many.visible, many.list_h), (6, 167.));
        assert_eq!(g(0).list_h, 0.);
    }

    #[test]
    fn the_element_starts_one_join_left_of_the_body() {
        let geom = g(2);
        assert_eq!(geom.origin().x, geom.body.origin.x - 14.);
        assert_eq!(geom.origin().y, geom.body.origin.y);
    }

    #[test]
    fn the_outline_joins_out_14_px_each_side_along_the_edge() {
        let b = g(2).body;
        let (lo, hi) = suggest_outline(b, 1.).extent();
        assert!((lo.x - (b.origin.x - 14.)).abs() < 0.01);
        assert!((hi.x - (b.origin.x + b.size.width + 14.)).abs() < 0.01);
        assert!((hi.y - 600.).abs() < 0.01);
    }

    #[test]
    fn scrolling_keeps_the_cursor_row_whole_moving_the_least() {
        let geom = g(40);
        // Row pitch 28; the viewport is 167 tall.
        assert_eq!(suggest_scroll(0, 0., &geom), 0.);
        assert_eq!(
            suggest_scroll(5, 0., &geom),
            0.,
            "row 5 ends at 167: still whole"
        );
        assert_eq!(
            suggest_scroll(6, 0., &geom),
            28.,
            "row 6 pulls the list up one row"
        );
        assert_eq!(suggest_scroll(20, 0., &geom), 20. * 28. + 27. - 167.);
        assert_eq!(
            suggest_scroll(3, 200., &geom),
            84.,
            "a row above the view comes to the top"
        );
        assert_eq!(
            suggest_scroll(8, 100., &geom),
            100.,
            "a row in view leaves it alone"
        );
    }

    #[test]
    fn the_cursor_row_is_cream_a_terminal_only_row_dim_whatever_the_cursor() {
        assert_eq!(suggest_text_color(false, false), SUGGEST_TEXT);
        assert_eq!(suggest_text_color(true, false), CREAM);
        assert_eq!(suggest_text_color(false, true), TEXT_HINT);
        assert_eq!(suggest_text_color(true, true), TEXT_HINT);
    }

    #[test]
    fn the_match_range_is_clamped_to_the_label_and_never_reversed() {
        assert_eq!(match_in(&(1..3), 6), 1..3);
        assert_eq!(match_in(&(4..9), 6), 4..6);
        assert_eq!(match_in(&(8..9), 6), 6..6);
        // Reversed: empty at its start, so the label is drawn once.
        let reversed = Range { start: 4, end: 2 };
        assert_eq!(match_in(&reversed, 6), 4..4);
    }

    #[test]
    fn a_scroll_left_from_a_longer_list_clamps_to_the_shorter_one() {
        // Scrolled one row down in a long list, then the filter leaves 3 rows: they all fit.
        assert_eq!(suggest_scroll(2, 28., &g(3)), 0.);
        // 8 rows: 8 * 28 - 1 = 223 tall in a 167 viewport, so at most 56 down.
        assert_eq!(g(8).max_scroll(), 56.);
        assert_eq!(suggest_scroll(7, 300., &g(8)), 56.);
        assert_eq!(suggest_scroll(0, -5., &g(8)), 0.);
        assert_eq!(g(0).max_scroll(), 0.);
    }
}
