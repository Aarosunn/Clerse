//! The one popover / dropdown list (attach menu, menu filter dropdowns). The model picker is its own
//! part (`model_picker`) and opens, closes and is dismissed with what is here.
//!
//! API (shared with the menu agent; keep it this small):
//!
//! ```ignore
//! pub struct PopoverRow { pub label: SharedString, pub right: Option<SharedString>,
//!                         pub selected: bool, pub disabled: bool }
//! pub fn popover_row(label: impl Into<SharedString>) -> PopoverRow;   // + .right(s) .selected(b) .disabled(b)
//! pub fn popover(id: impl Into<ElementId>, anchor: impl IntoElement,
//!                rows: Vec<PopoverRow>, cursor: impl Into<Option<usize>>) -> Popover;
//! impl Popover {
//!     pub fn open(self, open: bool) -> Self;      // closed: renders only the anchor (default open)
//!     pub fn below(self) -> Self;                 // default opens upward, left edges aligned
//!     pub fn width(self, design_px: f32) -> Self; // default 200
//!     pub fn on_pick(self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self;
//!     pub fn on_dismiss(self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self; // click outside
//!     // (outside clicks land on a transparent backdrop: they close it and reach nothing else)
//! }
//! ```
//!
//! The popover only draws: which row is the cursor, which is selected and whether it is open all
//! come in as arguments, and clicks are reported through the callbacks. Keyboard handling (arrows,
//! j / k, Enter, Esc) belongs to the caller's state, so the keys and the mouse share one reducer.

use super::*;
use crate::icons::{Icon, icon};
use crate::motion::{MENU_IN, MENU_OUT};
use gpui::{
    AnyElement, App, Corner, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::{rc::Rc, time::Instant};

/// A row's height (design px); the panel's height follows from it. Page `.cpop button`: 13 px
/// text with 7 px above and below, rows touching.
const ROW_H: f32 = 33.7;

/// How far above its place a panel starts, and ends (page `dropIn` -4 px, `dropOut` -3 px).
const DROP_FROM: f32 = 4.;
const DROP_TO: f32 = 3.;

/// A panel `ms` into its opening (page `dropIn`): (part of its height showing from the top,
/// opacity, px above its place). The page is opaque at 40 %, and runs the curve on each part.
fn drop_in(ms: f32) -> (f32, f32, f32) {
    let shown = MENU_IN.at(ms);
    let opacity = (MENU_IN.ease)((ms / (0.4 * MENU_IN.ms as f32)).min(1.));
    (shown, opacity, DROP_FROM * (1. - shown))
}

/// The full height of a panel with `n` rows: rows, then 5 px padding and 1 px border either
/// side.
fn panel_h(n: usize) -> f32 {
    n as f32 * ROW_H + 12.
}

/// How far into its closing (`MENU_OUT`, eased) a just-closed popover is (0..1), or `None` when it is open, was
/// never open, or has finished closing (or motion is off). Remembers the close time per `id`;
/// asks for a frame while it runs, since nothing else would redraw it.
pub(super) fn close_fade(
    id: &ElementId,
    open: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<f32> {
    if crate::motion::disabled() {
        return None;
    }
    let state = window.use_keyed_state(ElementId::from((id.clone(), "closing")), cx, |_, _| {
        Closing::default()
    });
    let now = crate::motion::now();
    let ms = state.update(cx, |s, _| {
        if open {
            s.was_open = true;
            s.closed_at = None;
        } else if std::mem::take(&mut s.was_open) {
            s.closed_at = Some(now);
        }
        s.closed_at
            .map(|at| now.duration_since(at).as_secs_f32() * 1000.)
    });
    match ms {
        Some(ms) if ms < MENU_OUT.ms as f32 => {
            window.request_animation_frame();
            Some(MENU_OUT.at(ms))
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

/// An anchor element with a row list attached to it. See the module doc for the API.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    anchor: AnyElement,
    rows: Vec<PopoverRow>,
    cursor: Option<usize>,
    open: bool,
    below: bool,
    width: f32,
    nudge: (f32, f32),
    on_pick: Option<PickFn>,
    on_dismiss: Option<DismissFn>,
}

pub fn popover(
    id: impl Into<ElementId>,
    anchor: impl IntoElement,
    rows: Vec<PopoverRow>,
    cursor: impl Into<Option<usize>>,
) -> Popover {
    Popover {
        id: id.into(),
        anchor: anchor.into_any_element(),
        rows,
        cursor: cursor.into(),
        open: true,
        below: false,
        width: 200.,
        nudge: (0., 0.),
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
    /// Moves a panel that opens upward off its anchor's top-left corner: `dx` to the right,
    /// `dy` up (design px).
    pub fn nudge(mut self, dx: f32, dy: f32) -> Self {
        self.nudge = (dx, dy);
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

impl Popover {
    /// One row of a plain list (page `.cpop button`: 7 / 10 px padding, radius 6): the check slot
    /// when `gutter` (some row of the list can be the chosen one), the label, the right-hand text
    /// in mono.
    fn list_row(i: usize, r: PopoverRow, gutter: bool) -> gpui::Stateful<gpui::Div> {
        let (fg, right_fg) = if r.disabled {
            (TEXT_FAINT, TEXT_FAINT)
        } else {
            (TEXT, TEXT_HINT)
        };
        div()
            .id(i)
            .debug_selector(move || format!("popover-row-{i}"))
            .h(u(ROW_H))
            .flex_none()
            .px(u(10.))
            .flex()
            .items_center()
            .gap(u(if gutter { 8. } else { 18. }))
            .rounded(u(6.))
            .children(gutter.then(|| {
                div().w(u(12.)).flex_none().children(
                    r.selected.then(|| {
                        icon(Icon::Check, u(12.), color(TEXT_SECONDARY)).into_any_element()
                    }),
                )
            }))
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
                    .map(|s| mono(TYPE_SMALL_WINDOW, right_fg).flex_none().child(s)),
            )
    }
}

/// A panel `full` px high that unrolls downward from its top edge, wherever it hangs, and rolls back
/// up to close (page `dropIn`, `dropOut`; `fade`: [`close_fade`]). The box keeps the full height
/// meanwhile, so the top edge stays put; the rows are a fixed height, so it is known without
/// measuring.
pub(super) fn unroll(panel: impl IntoElement, full: f32, fade: Option<f32>) -> gpui::Div {
    let roll = move |d: gpui::Div, (shown, opacity, rise): (f32, f32, f32)| {
        if shown == 1. {
            return d;
        }
        (d.relative().top(u(-rise)).h(u(full * shown)))
            .overflow_hidden()
            .opacity(opacity)
    };
    let clip = div().child(panel);
    div().h(u(full)).child(match fade {
        Some(t) => roll(clip, (1. - t, 1. - t, DROP_TO * t)).into_any_element(),
        None => crate::motion::timeline(clip, "popover-in", MENU_IN.total_ms(), move |d, ms| {
            roll(d, drop_in(ms))
        }),
    })
}

/// What an open panel hangs over: a click outside it lands here, closes it (`f`) and goes no further
/// (a click on the anchor closes it too, instead of reopening it).
pub(super) fn backdrop(f: impl Fn(&mut Window, &mut App) + 'static, window: &Window) -> AnyElement {
    let vp = window.viewport_size();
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
    .into_any_element()
}

/// The box of a panel, before its rows.
pub(super) fn panel_box(id: ElementId, open: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .when(open, |d| d.occlude())
        .flex()
        .rounded(u(10.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .shadow(window_shadow())
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let wrap = div().relative().flex_none().child(self.anchor);
        // A popover that just closed stays drawn, rolling up and inert, for a moment.
        let fade = close_fade(&self.id, self.open, window, cx);
        if !self.open && fade.is_none() {
            return wrap;
        }
        let cursor = self.cursor;
        let gutter = self.rows.iter().any(|r| r.selected);
        let full = panel_h(self.rows.len());
        let on_pick = self.on_pick.filter(|_| self.open);
        let rows = self.rows.into_iter().enumerate().map(|(i, r)| {
            let disabled = r.disabled;
            let mut row = Self::list_row(i, r, gutter);
            // The cursor row is a grey step, not the accent: the selected window's tab already
            // holds the screen's one solid orange.
            if Some(i) == cursor {
                row = row.bg(color(CONTROL_FILL));
            }
            if !disabled {
                row = row
                    .cursor_pointer()
                    .hover(|s| s.bg(color(hover_fill(RAISED_CARD))));
                if let Some(f) = on_pick.clone() {
                    row = row.on_click(move |_, w, cx| f(i, w, cx));
                }
            }
            row
        });
        let column = (div().w(u(self.width)).p(u(5.)).flex().flex_col()).children(rows);
        let panel = unroll(panel_box(self.id, self.open).child(column), full, fade);
        let below = self.below;
        let on_dismiss = self.on_dismiss.filter(|_| self.open);
        let backdrop = on_dismiss.map(|f| backdrop(move |w, cx| f(w, cx), window));
        let corner = if below {
            Corner::TopLeft
        } else {
            Corner::BottomLeft
        };
        // A zero-size marker at the anchor's top-left (or bottom-left) edge: `anchored` places
        // the panel from its own laid-out origin, and `deferred` paints it above everything.
        let marker = div().absolute().left_0().map(|d| {
            if below {
                d.top_full()
            } else {
                d.left(u(self.nudge.0)).top(u(-self.nudge.1))
            }
        });
        wrap.children(backdrop).child(marker.child(
            deferred(anchored().anchor(corner).snap_to_window().child(panel)).with_priority(2),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_is_as_tall_as_its_rows_padding_and_border() {
        assert_eq!(panel_h(1), ROW_H + 12.);
        assert_eq!(panel_h(3), 3. * ROW_H + 12.);
        assert_eq!(panel_h(0), 12.);
    }

    #[test]
    fn a_panel_drops_open_from_4_px_above_and_is_opaque_at_40_percent() {
        assert_eq!(drop_in(0.), (0., 0., 4.));
        let (shown, opacity, rise) = drop_in(120.);
        assert!(shown > 0.9 && shown < 1. && rise < 0.4, "{shown} {rise}");
        assert_eq!(opacity, 1.);
        assert_eq!(drop_in(300.), (1., 1., 0.));
    }
}
