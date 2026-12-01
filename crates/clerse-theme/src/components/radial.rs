//! run7 G3: side popouts (V010-SPEC 5, 7). The hover half-ring that grows out of a chat's or a
//! branch's left / right edge, and the clay of a panel growing out of a window edge (the btw
//! panel). Caelestia popout look: `POPOUT_BG`, the light grey hairline, grey icons, raised hover,
//! small labels as tips, muted badges (brick only when something needs you), clip-reveal open.

use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes::{self, Side};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, point, px, size,
};
use std::rc::Rc;

pub type RingHandler = Rc<dyn Fn(&mut Window, &mut App)>;
/// Hears the pointer enter (`true`) and leave a ring.
pub type HoverHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// One button on a ring.
pub struct RingButton {
    /// Element id and hover group (unique on screen).
    pub id: SharedString,
    pub icon: Icon,
    /// The tip shown beside the ring while the button is hovered.
    pub label: SharedString,
    /// What it toggles is open (lit).
    pub lit: bool,
    /// Count badge; `true` = brick (something needs you).
    pub badge: Option<(usize, bool)>,
    pub on_click: RingHandler,
}

/// Ring width (join + disc) and height, design px.
pub fn ring_size() -> (f32, f32) {
    let w = RADIAL_JOIN + RADIAL_DISC;
    (w, 2. * w)
}

/// Width of what [`half_ring`] returns: the ring plus the room for its tips.
pub fn ring_box_w() -> f32 {
    ring_size().0 + RADIAL_TIP_ROOM
}

/// The half-ring with its two buttons. The box is [`ring_box_w`] x ring height; the caller puts
/// its window-side edge on the window edge (Right: its left edge; Left: its right edge). Opens
/// with a clip-reveal from that edge (keyed by `reveal`). `on_hover` hears the pointer enter and
/// leave the ring itself (not its tips).
pub fn half_ring(
    side: Side,
    buttons: Vec<RingButton>,
    reveal: impl Into<ElementId>,
    on_hover: HoverHandler,
) -> AnyElement {
    let (rw, rh) = ring_size();
    let total = ring_box_w();
    let n = buttons.len();
    let buttons = buttons.into_iter().enumerate().map(|(i, b)| {
        // Two buttons 27 px above and below the middle, 24 px in from the join (the preview).
        let cy = rh / 2.
            + if n < 2 {
                0.
            } else if i == 0 {
                -27.
            } else {
                27.
            };
        let cx = RADIAL_JOIN + 24.;
        ring_button(b, side, cx, cy, rw)
    });
    let ring = div()
        .id("radial-ring")
        .debug_selector(move || format!("radial-{side:?}"))
        .occlude()
        .on_hover(move |h, w, cx| on_hover(*h, w, cx))
        .absolute()
        .top_0()
        .w(u(rw))
        .h(u(rh))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let k = f32::from(window.rem_size()) / 16.;
                    let o = shapes::half_ring(bounds, px(RADIAL_JOIN * k), side);
                    shapes::paint_popout(
                        window,
                        o,
                        color(POPOUT_BG),
                        color(POPOUT_LINE),
                        px(POPOUT_LINE_W * k),
                    );
                },
            )
            .absolute()
            .size_full(),
        )
        .children(buttons);
    let ring = match side {
        Side::Right => ring.left_0(),
        Side::Left => ring.right_0(),
    };
    let content = div().absolute().top_0().w(u(total)).h(u(rh)).child(ring);
    let content = match side {
        Side::Right => content.left_0(),
        Side::Left => content.right_0(),
    };
    // The clip grows from the window edge; the content stays put inside it.
    let clip = div()
        .absolute()
        .top_0()
        .h(u(rh))
        .overflow_hidden()
        .child(content);
    let clip = match side {
        Side::Right => clip.left_0(),
        Side::Left => clip.right_0(),
    };
    let clip = motion::animate(clip, reveal, motion::dur(RADIAL_REVEAL_MS), move |d, t| {
        d.w(u(total * t))
    });
    div()
        .relative()
        .w(u(total))
        .h(u(rh))
        .child(clip)
        .into_any_element()
}

/// A round button centred at (`cx` from the window edge, `cy`) in a ring `rw` wide, with its tip
/// on the far side of the ring.
fn ring_button(b: RingButton, side: Side, cx: f32, cy: f32, rw: f32) -> AnyElement {
    let s = RADIAL_BUTTON;
    let group = b.id.clone();
    let glyph = icon(
        b.icon,
        u(RADIAL_GLYPH),
        color(if b.lit { TEXT } else { RADIAL_ICON }),
    )
    .group_hover(group.clone(), |st| st.text_color(color(TEXT)));
    let badge = b.badge.map(|(count, hot)| {
        mono(9.5, if hot { BTW_PIN_TEXT } else { RADIAL_BADGE_TEXT })
            .font_weight(WEIGHT_SEMIBOLD)
            .absolute()
            .top(u(-2.))
            .right(u(-2.))
            .min_w(u(16.))
            .h(u(16.))
            .px(u(3.))
            .rounded(u(8.))
            .border(u(2.))
            .border_color(color(POPOUT_BG))
            .bg(color(if hot { BTW_PIN } else { RADIAL_BADGE }))
            .flex()
            .items_center()
            .justify_center()
            .child(count.to_string())
    });
    // The tip: beside the ring, outside it, shown while this button is hovered.
    let off = rw - (cx - s / 2.) + 8.;
    let tip = div()
        .absolute()
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .opacity(0.)
        .group_hover(group.clone(), |st| st.opacity(1.))
        .child(
            text(12., TEXT)
                .font_weight(WEIGHT_SEMIBOLD)
                .px(u(9.))
                .py(u(4.))
                .rounded(u(10.))
                .border(u(POPOUT_LINE_W))
                .border_color(color(POPOUT_LINE))
                .bg(color(POPOUT_BG))
                .child(b.label.clone()),
        );
    let tip = match side {
        Side::Right => tip.left(u(off)),
        Side::Left => tip.right(u(off)),
    };
    let on_click = b.on_click.clone();
    let button = div()
        .id(ElementId::Name(b.id.clone()))
        .debug_selector({
            let id = b.id.clone();
            move || id.to_string()
        })
        .group(group)
        .absolute()
        .top(u(cy - s / 2.))
        .size(u(s))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(b.lit, |d| d.bg(color(RADIAL_ON)))
        .hover(|st| st.bg(color(RADIAL_HOVER)))
        .on_click(move |_: &ClickEvent, w, cx| {
            cx.stop_propagation();
            on_click(w, cx)
        })
        .child(glyph)
        .children(badge)
        .child(tip);
    match side {
        Side::Right => button.left(u(cx - s / 2.)),
        Side::Left => button.right(u(cx - s / 2.)),
    }
    .into_any_element()
}

/// The clay of a panel growing out of a window edge on `side` (the btw panel grows Left out of
/// the chat's left edge): fill plus hairline, with concave joins `BTW_FILLET` above and below
/// along the edge. A child of the panel; it fills it and reaches the joins' height past it.
pub fn popout_clay(side: Side, focused: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let k = f32::from(window.rem_size()) / 16.;
            let fl = px(BTW_FILLET * k);
            let panel = Bounds::new(
                bounds.origin + point(px(0.), fl),
                size(bounds.size.width, bounds.size.height - fl * 2.),
            );
            let o = shapes::side_popout(panel, px(BTW_RADIUS * k), fl, side);
            let line = if focused {
                POPOUT_LINE_FOCUS
            } else {
                POPOUT_LINE
            };
            shapes::paint_popout(
                window,
                o,
                color(POPOUT_BG),
                color(line),
                px(POPOUT_LINE_W * k),
            );
        },
    )
    .absolute()
    .top(u(-BTW_FILLET))
    .bottom(u(-BTW_FILLET))
    .left_0()
    .right_0()
}

/// A small square glyph button (the btw panel's clock and x): grey, raised on hover.
pub fn popout_glyph(
    id: impl Into<SharedString>,
    i: Icon,
    lit: bool,
    on_click: RingHandler,
) -> impl IntoElement {
    let id: SharedString = id.into();
    let sel = id.clone();
    div()
        .id(ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .size(u(22.))
        .rounded(u(5.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(lit, |d| d.bg(color(RADIAL_ON)))
        .hover(|st| st.bg(color(RADIAL_ON)))
        .on_click(move |_: &ClickEvent, w, cx| {
            cx.stop_propagation();
            on_click(w, cx)
        })
        .child(icon(i, u(14.), color(if lit { TEXT } else { BTW_NOTE })))
}

/// A text button in a popout: `primary` = brick ("Pin to viewer"), else the plain grey one;
/// `danger` text for Delete.
pub fn popout_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    danger: bool,
    on_click: RingHandler,
) -> impl IntoElement {
    let id: SharedString = id.into();
    let sel = id.clone();
    let (bg, fg) = match (primary, danger) {
        (true, _) => (BTW_PIN, BTW_PIN_TEXT),
        (false, true) => (BTW_BUTTON, HISTORY_DELETE),
        _ => (BTW_BUTTON, TEXT),
    };
    text(12.5, fg)
        .id(ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .font_weight(WEIGHT_SEMIBOLD)
        .px(u(10.))
        .py(u(4.))
        .rounded(u(7.))
        .bg(color(bg))
        .cursor_pointer()
        .hover(|st| st.opacity(0.9))
        .on_click(move |_: &ClickEvent, w, cx| {
            cx.stop_propagation();
            on_click(w, cx)
        })
        .child(label.into())
}
