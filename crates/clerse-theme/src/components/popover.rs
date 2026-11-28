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
use gpui::{
    AnyElement, App, Corner, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::rc::Rc;

/// One row: a label, optional right-hand text (a key, a hint), a check mark when `selected`.
/// `disabled` rows are dimmed and never call `on_pick`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopoverRow {
    pub label: SharedString,
    pub right: Option<SharedString>,
    pub selected: bool,
    pub disabled: bool,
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
}

type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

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
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let wrap = div().relative().flex_none().child(self.anchor);
        if !self.open {
            return wrap;
        }
        let cursor = self.cursor;
        let rows = self.rows.into_iter().enumerate().map(|(i, r)| {
            let on_pick = self.on_pick.clone();
            let (fg, right_fg) = if r.disabled {
                (TEXT_FAINT, TEXT_FAINT)
            } else {
                (TEXT, TEXT_HINT)
            };
            let mut row = div()
                .id(i)
                .debug_selector(move || format!("popover-row-{i}"))
                .h(u(30.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(8.))
                .rounded(u(7.))
                .child(
                    div().w(u(12.)).flex_none().children(
                        r.selected
                            .then(|| icon(Icon::Check, u(12.), color(TEXT_SECONDARY))),
                    ),
                )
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
            if i == cursor {
                row = row.bg(color(CONTROL_FILL));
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
        let on_dismiss = self.on_dismiss.clone();
        let panel = div()
            .id(self.id)
            .occlude()
            .w(u(self.width))
            .p(u(5.))
            .flex()
            .flex_col()
            .gap(u(1.))
            .rounded(u(10.))
            .bg(color(RAISED_CARD))
            .border_1()
            .border_color(color(CONTROL_BORDER))
            .shadow(window_shadow())
            .children(rows);
        // Fade in while rising RISE px into place (opening upward: from lower down).
        let below = self.below;
        let panel =
            crate::motion::animate(panel, "popover-in", crate::motion::fast(), move |d, t| {
                let rise = crate::motion::RISE * (1. - t);
                let d = d.opacity(t);
                if below {
                    d.mt(u(6. + rise))
                } else {
                    d.mb(u(6. - rise))
                }
            });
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
        let corner = if self.below {
            Corner::TopLeft
        } else {
            Corner::BottomLeft
        };
        // A zero-size marker at the anchor's top-left (or bottom-left) edge: `anchored` places
        // the panel from its own laid-out origin, and `deferred` paints it above everything.
        let marker = div()
            .absolute()
            .left_0()
            .map(|d| if self.below { d.top_full() } else { d.top_0() });
        wrap.children(backdrop).child(marker.child(
            deferred(anchored().anchor(corner).snap_to_window().child(panel)).with_priority(2),
        ))
    }
}
