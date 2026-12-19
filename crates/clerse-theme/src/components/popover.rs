//! The one popover / dropdown list (model picker, attach menu, menu filter dropdowns).
//!
//! API (shared with the menu agent; keep it this small):
//!
//! ```ignore
//! pub struct PopoverRow { pub label: SharedString, pub right: Option<SharedString>,
//!                         pub selected: bool, pub disabled: bool }
//! pub fn popover_row(label: impl Into<SharedString>) -> PopoverRow;   // + .right(s) .selected(b) .disabled(b)
//! pub fn popover(id: impl Into<ElementId>, anchor: impl IntoElement,
//!                rows: Vec<PopoverRow>, cursor: usize) -> Popover;
//! impl Popover {
//!     pub fn open(self, open: bool) -> Self;      // closed: renders only the anchor (default open)
//!     pub fn below(self) -> Self;                 // default opens upward, left edges aligned
//!     pub fn width(self, design_px: f32) -> Self; // default 200
//!     pub fn columns(self, left: usize) -> Self;  // two columns, side by side (the model picker)
//!     pub fn on_pick(self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self;
//!     pub fn on_dismiss(self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self; // click outside
//!     // (outside clicks land on a transparent backdrop: they close it and reach nothing else)
//! }
//! ```
//!
//! `columns(n)`: the first `n` rows are the left column (a divider above its last row, the one that
//! leads into the right column), the rest the right one. The right column is dim until the cursor
//! is on that last left row or in it. `width` is then the left column's; the right one has its own.
//!
//! The popover only draws: which row is the cursor, which is selected and whether it is open all
//! come in as arguments, and clicks are reported through the callbacks. Keyboard handling (arrows,
//! j / k, Enter, Esc) belongs to the caller's state, so the keys and the mouse share one reducer.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, Corner, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::{rc::Rc, time::Instant};

/// A row's height (design px); the panel's height follows from it.
const ROW_H: f32 = 30.;

/// The full height of a panel with `n` rows: rows, 1 px gaps, 5 px padding and 1 px border
/// either side.
fn panel_h(n: usize) -> f32 {
    n as f32 * ROW_H + n.saturating_sub(1) as f32 + 12.
}

/// The width of the right column of a two-column popover (design px).
const RIGHT_W: f32 = 150.;
/// A divider row of the left column: 1 px line, 4 px air above and below, in design px.
const DIVIDER_H: f32 = 9.;

/// How far into its fade-out a just-closed popover is (0..1), or `None` when it is open, was
/// never open, or has finished fading (or motion is off). Remembers the close time per `id`;
/// asks for a frame while it runs, since nothing else would redraw a fade.
fn close_fade(id: &ElementId, open: bool, window: &mut Window, cx: &mut App) -> Option<f32> {
    if crate::motion::disabled() {
        return None;
    }
    let state = window.use_keyed_state(ElementId::from((id.clone(), "closing")), cx, |_, _| {
        Closing::default()
    });
    let now = Instant::now();
    let t = state.update(cx, |s, _| {
        if open {
            s.was_open = true;
            s.closed_at = None;
        } else if std::mem::take(&mut s.was_open) {
            s.closed_at = Some(now);
        }
        s.closed_at
            .map(|at| now.duration_since(at).as_secs_f32() / crate::motion::fast().as_secs_f32())
    });
    match t {
        Some(t) if t < 1. => {
            window.request_animation_frame();
            Some(t)
        }
        _ => None,
    }
}

#[derive(Default)]
struct Closing {
    was_open: bool,
    closed_at: Option<Instant>,
}

/// One row: a label, optional right-hand text (a key, a hint), a check mark when `selected`.
/// `disabled` rows are dimmed and never call `on_pick`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopoverRow {
    pub label: SharedString,
    pub right: Option<SharedString>,
    pub selected: bool,
    pub disabled: bool,
    /// A status dot before the label (the crumb's chat switcher).
    pub dot: Option<DotState>,
}

pub fn popover_row(label: impl Into<SharedString>) -> PopoverRow {
    PopoverRow {
        label: label.into(),
        ..Default::default()
    }
}

impl PopoverRow {
    pub fn right(mut self, s: impl Into<SharedString>) -> Self {
        self.right = Some(s.into());
        self
    }
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }
    pub fn disabled(mut self, on: bool) -> Self {
        self.disabled = on;
        self
    }
    pub fn dot(mut self, d: DotState) -> Self {
        self.dot = Some(d);
        self
    }
}

type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// One proportional bar segment in a context popover, linked to row `row` on hover (M61).
#[derive(Clone, Debug, PartialEq)]
pub struct PopoverSegment {
    pub row: usize,
    pub fraction: f32,
    pub color: u32,
}

/// An anchor element with a row list attached to it. See the module doc for the API.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    anchor: AnyElement,
    rows: Vec<PopoverRow>,
    cursor: usize,
    open: bool,
    below: bool,
    width: f32,
    columns: Option<usize>,
    segments: Vec<PopoverSegment>,
    on_pick: Option<PickFn>,
    on_dismiss: Option<DismissFn>,
}

pub fn popover(
    id: impl Into<ElementId>,
    anchor: impl IntoElement,
    rows: Vec<PopoverRow>,
    cursor: usize,
) -> Popover {
    Popover {
        id: id.into(),
        anchor: anchor.into_any_element(),
        rows,
        cursor,
        open: true,
        below: false,
        width: 200.,
        columns: None,
        segments: vec![],
        on_pick: None,
        on_dismiss: None,
    }
}

impl Popover {
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    pub fn below(mut self) -> Self {
        self.below = true;
        self
    }
    pub fn width(mut self, design_px: f32) -> Self {
        self.width = design_px;
        self
    }
    pub fn columns(mut self, left: usize) -> Self {
        self.columns = Some(left);
        self
    }
    /// Proportional bar segments shown above the rows; hovering a segment lights its row and vice versa.
    pub fn segments(mut self, segments: Vec<PopoverSegment>) -> Self {
        self.segments = segments;
        self
    }
    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

/// Hover fill for a control that sits on `base`: one step lighter, from existing tokens. Quiet by
/// design (no glows, never the accent).
pub fn hover_fill(base: u32) -> u32 {
    match base {
        WINDOW | SEGMENT_TRACK => WINDOW_RAISED,
        WINDOW_RAISED | RAISED_CARD | PILL => CONTROL_FILL,
        CONTROL_FILL | SEGMENT_SELECTED => TAG_FILL,
        FRAME | RAIL_GROUP | RAIL_BUTTON => FRAME_DIVIDER,
        FOCUS_PILL => RAIL_SELECTED,
        _ => SEGMENT_SELECTED,
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let wrap = div().relative().flex_none().child(self.anchor);
        // A popover that just closed stays drawn, fading out and inert, for a moment.
        let fade = close_fade(&self.id, self.open, window, cx);
        if !self.open && fade.is_none() {
            return wrap;
        }
        let rows_n = self.columns.unwrap_or(self.rows.len());
        let cursor = self.cursor;
        let cols = self.columns;
        let has_segments = !self.segments.is_empty();
        let hovered_row = has_segments.then(|| {
            window.use_keyed_state(
                ElementId::from((self.id.clone(), "ctx-hover")),
                cx,
                |_, _| Option::<usize>::None,
            )
        });
        let active_seg: Option<usize> = hovered_row.as_ref().and_then(|s| *s.read(cx));
        // The last left row leads into the right column: lit while the cursor is in there.
        let leads = |i: usize| cols == Some(i + 1) && cursor > i;
        let seg_bar = has_segments.then(|| {
            div()
                .h(u(8.))
                .mx(u(6.))
                .my(u(4.))
                .rounded(u(4.))
                .overflow_hidden()
                .flex()
                .gap(gpui::px(1.))
                .bg(color(WINDOW))
                .children(self.segments.iter().enumerate().map(|(si, seg)| {
                    let row_idx = seg.row;
                    let lit = active_seg == Some(row_idx);
                    let dim = active_seg.is_some() && !lit;
                    let state = hovered_row.clone();
                    div()
                        .id(("ctx-seg", si))
                        .debug_selector(move || format!("ctx-seg-{row_idx}"))
                        .h_full()
                        .flex_basis(relative(seg.fraction.max(0.01)))
                        .bg(color(seg.color))
                        .when(dim, |d| d.opacity(0.35))
                        .when(lit, |d| d.border_b_2().border_color(color(TEXT)))
                        .on_hover(move |&on, _, cx| {
                            if let Some(st) = &state {
                                st.update(cx, |h, cx| {
                                    if on {
                                        *h = Some(row_idx);
                                    } else if *h == Some(row_idx) {
                                        *h = None;
                                    }
                                    cx.notify();
                                });
                            }
                        })
                }))
        });
        let seg_for_row = |i: usize| self.segments.iter().find(|s| s.row == i).map(|s| s.color);
        let rows = self.rows.into_iter().enumerate().map(|(i, r)| {
            let on_pick = self.on_pick.clone().filter(|_| self.open);
            let seg_color = seg_for_row(i);
            let lit = seg_color.is_some() && active_seg == Some(i);
            let (fg, right_fg) = if lit {
                (TEXT, TEXT)
            } else if r.disabled {
                (TEXT_FAINT, TEXT_FAINT)
            } else {
                (TEXT, TEXT_HINT)
            };
            let mut row = div()
                .id(i)
                .debug_selector(move || format!("popover-row-{i}"))
                .h(u(ROW_H))
                .flex_none()
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(8.))
                .rounded(u(7.))
                .child(
                    div().w(u(12.)).flex_none().children(
                        seg_color
                            .map(|c| {
                                div()
                                    .size(u(8.))
                                    .rounded(u(2.))
                                    .bg(color(c))
                                    .into_any_element()
                            })
                            .or_else(|| {
                                r.selected.then(|| {
                                    icon(Icon::Check, u(12.), color(TEXT_SECONDARY))
                                        .into_any_element()
                                })
                            }),
                    ),
                )
                .children(r.dot.map(dot))
                .child(
                    text(TYPE_LABEL, fg)
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(r.label),
                )
                .children(
                    r.right
                        .map(|s| text(TYPE_META, right_fg).flex_none().child(s)),
                );
            // The cursor row is a grey step, not the accent: the selected window's tab already
            // holds the screen's one solid orange.
            if lit {
                row = row.bg(color(hover_fill(RAISED_CARD)));
            } else if i == cursor {
                row = row.bg(color(CONTROL_FILL));
            } else if leads(i) {
                row = row.bg(color(hover_fill(RAISED_CARD)));
            }
            if seg_color.is_some() {
                let state = hovered_row.clone();
                row = row.on_hover(move |&on, _, cx| {
                    if let Some(st) = &state {
                        st.update(cx, |h, cx| {
                            if on {
                                *h = Some(i);
                            } else if *h == Some(i) {
                                *h = None;
                            }
                            cx.notify();
                        });
                    }
                });
            }
            if !r.disabled {
                row = row
                    .cursor_pointer()
                    .hover(|s| s.bg(color(hover_fill(RAISED_CARD))));
                if let Some(f) = on_pick {
                    row = row.on_click(move |_, w, cx| f(i, w, cx));
                }
            }
            row
        });
        let on_dismiss = self.on_dismiss.clone().filter(|_| self.open);
        let panel = div()
            .id(self.id)
            .when(self.open, |d| d.occlude())
            .flex()
            .rounded(u(10.))
            .bg(color(RAISED_CARD))
            .border_1()
            .border_color(color(CONTROL_BORDER))
            .shadow(window_shadow());
        let column = |w: f32| div().w(u(w)).p(u(5.)).flex().flex_col().gap(u(1.));
        let panel = match cols {
            None => panel.child(column(self.width).children(seg_bar).children(rows)),
            Some(n) => {
                let mut rows: Vec<_> = rows.collect();
                let right = rows.split_off(n);
                let last = rows.pop();
                panel
                    .child(
                        column(self.width)
                            .children(rows)
                            .child(divider())
                            .children(last),
                    )
                    .child(
                        column(RIGHT_W)
                            .border_l_1()
                            .border_color(color(CONTROL_BORDER))
                            // Dim until the cursor is on Effort or in the levels.
                            .when(cursor + 1 < n, |d| d.opacity(0.4))
                            .children(right),
                    )
            }
        };
        // Opening: the panel unrolls from its top edge (clip height from 0) while fading in.
        // Closing: it fades out where it is. The rows are a fixed height, so the full height is
        // known without measuring.
        let full = panel_h(rows_n) + if cols.is_some() { DIVIDER_H + 1. } else { 0. };
        let panel = match fade {
            Some(t) => panel.opacity(1. - t).into_any_element(),
            None => {
                crate::motion::animate(panel, "popover-in", crate::motion::base(), move |d, t| {
                    let d = d.opacity(t);
                    if t < 1. {
                        d.h(u(full * t)).overflow_hidden()
                    } else {
                        d
                    }
                })
            }
        };
        let below = self.below;
        // A click outside lands on a transparent backdrop under the panel: it closes the popover
        // and goes no further (a click on the anchor closes it too, instead of reopening it).
        let vp = window.viewport_size();
        let backdrop = on_dismiss.map(|f| {
            deferred(
                anchored()
                    .position(gpui::point(gpui::px(0.), gpui::px(0.)))
                    .child(
                        div()
                            .id("popover-backdrop")
                            .occlude()
                            .w(vp.width)
                            .h(vp.height)
                            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                f(w, cx)
                            }),
                    ),
            )
            .with_priority(1)
        });
        let corner = if below {
            Corner::TopLeft
        } else {
            Corner::BottomLeft
        };
        // A zero-size marker at the anchor's top-left (or bottom-left) edge: `anchored` places
        // the panel from its own laid-out origin, and `deferred` paints it above everything.
        let marker = div()
            .absolute()
            .left_0()
            .map(|d| if below { d.top_full() } else { d.top_0() });
        wrap.children(backdrop).child(marker.child(
            deferred(anchored().anchor(corner).snap_to_window().child(panel)).with_priority(2),
        ))
    }
}

fn divider() -> gpui::Div {
    div()
        .h(u(DIVIDER_H))
        .flex_none()
        .py(u(4.))
        .child(div().h(gpui::px(1.)).w_full().bg(color(CONTROL_BORDER)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_is_as_tall_as_its_rows_gaps_padding_and_border() {
        assert_eq!(panel_h(1), 42.);
        assert_eq!(panel_h(3), 3. * 30. + 2. + 12.);
        assert_eq!(panel_h(0), 12.);
    }
}
