//! The popup that grows out of a chat's left edge. It only draws: which one is open is app state.
//! Geometry is in design px, scaled by `k` (canvas zoom) where it is painted.

use super::*;
use crate::motion;
use crate::shapes::{self, Outline};
use gpui::{
    AnyElement, Bounds, BoxShadow, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, Styled, canvas, div, fill, point, px, size,
};

/// Room the element keeps around the popup for its joins and shadow, design px: left, top, bottom.
pub const LEFT_POPUP_ROOM: (f32, f32, f32) = (60., 22., 60.);

pub fn left_popup_rect(chat: Bounds<f32>, top: f32, height: f32) -> Bounds<f32> {
    Bounds::new(
        point(chat.origin.x - LEFT_POPUP_W + LEFT_POPUP_OVERLAP, top),
        size(LEFT_POPUP_W, height),
    )
}

pub fn left_popup_place(chat: Bounds<f32>) -> (f32, f32) {
    let h = chat.size.height;
    (chat.origin.y + (h * 0.1).round(), (h * 0.8).round())
}

/// `(top, bottom, max_h)` in the chat's units. Its bottom edge sits `lift` above the chat's and it
/// grows upward until its top reaches `top`; past `max_h` it scrolls.
pub fn left_popup_bottom_place(chat: Bounds<f32>, lift: f32) -> (f32, f32, f32) {
    let h = chat.size.height;
    (
        chat.origin.y + h * 0.1,
        chat.origin.y + h - lift,
        (h * 0.8).min(h - 150.).round(),
    )
}

/// The popup's origin less [`LEFT_POPUP_ROOM`].
pub fn left_popup_origin(rect: Bounds<f32>) -> Point<f32> {
    point(
        rect.origin.x - LEFT_POPUP_ROOM.0,
        rect.origin.y - LEFT_POPUP_ROOM.1,
    )
}

/// The outline for a popup at `popup` (screen px, `k` px per design px), along the hairline's
/// centre. The last segment runs along the chat's border, so [`shapes::rim`] leaves it out.
pub fn left_popup_outline(popup: Bounds<f32>, k: f32) -> Outline {
    let half = POPOUT_LINE_W * k / 2.;
    let right = popup.origin.x + popup.size.width;
    let edge = right - LEFT_POPUP_OVERLAP * k + half;
    let left = popup.origin.x + half;
    let panel = Bounds::new(
        point(px(left), px(popup.origin.y + half)),
        size(px(edge - left), px(popup.size.height - 2. * half)),
    );
    shapes::side_popout(
        panel,
        px(LEFT_POPUP_RADIUS * k - half),
        px(LEFT_POPUP_JOIN * k - half),
    )
}

/// The strip of the popup's fill over the chat's border, joins included, so that the seam has no
/// hairline.
pub fn left_popup_seam(popup: Bounds<f32>, k: f32) -> Bounds<f32> {
    let (lo, hi) = left_popup_outline(popup, k).extent();
    let right = popup.origin.x + popup.size.width;
    let x = right - LEFT_POPUP_OVERLAP * k;
    Bounds::new(point(x, lo.y), size(right - x, hi.y - lo.y))
}

/// Top, right, bottom, left (design px).
pub type Pad = (f32, f32, f32, f32);

pub fn left_popup(
    reveal: impl Into<ElementId>,
    closing: bool,
    lit: bool,
    max_h: Option<f32>,
    pad: Pad,
    body: impl IntoElement,
) -> AnyElement {
    let (room_l, room_t, room_b) = LEFT_POPUP_ROOM;
    let full = LEFT_POPUP_W + room_l;
    let line = if lit { POPOUT_LINE_FOCUS } else { POPOUT_LINE };
    let shape = canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window, _| {
            let k = f32::from(window.rem_size()) / 16.;
            let j = LEFT_POPUP_JOIN * k;
            let popup = Bounds::new(
                point(f32::from(b.origin.x), f32::from(b.origin.y) + j),
                size(f32::from(b.size.width), f32::from(b.size.height) - 2. * j),
            );
            let r = px(LEFT_POPUP_RADIUS * k);
            window.paint_shadows(
                Bounds::new(
                    point(px(popup.origin.x), px(popup.origin.y)),
                    size(px(popup.size.width), px(popup.size.height)),
                ),
                gpui::Corners {
                    top_left: r,
                    bottom_left: r,
                    ..Default::default()
                },
                &popup_shadow(k),
            );
            let seam = left_popup_seam(popup, k);
            window.paint_quad(fill(
                Bounds::new(
                    point(px(seam.origin.x), px(seam.origin.y)),
                    size(px(seam.size.width), px(seam.size.height)),
                ),
                color(LEFT_POPUP_BG),
            ));
            shapes::paint_popout(
                window,
                left_popup_outline(popup, k),
                color(LEFT_POPUP_BG),
                color(line),
                px(POPOUT_LINE_W * k),
            );
        },
    )
    .absolute()
    .left_0()
    .right_0()
    .top(u(-LEFT_POPUP_JOIN))
    .bottom(u(-LEFT_POPUP_JOIN));
    let (pt, pr, pb, pl) = pad;
    let content = div()
        .relative()
        .flex()
        .flex_col()
        .flex_shrink()
        .min_h_0()
        .overflow_hidden()
        .gap(u(LEFT_POPUP_GAP))
        .pt(u(pt))
        .pr(u(pr))
        .pb(u(pb))
        .pl(u(pl))
        .child(body);
    let mut panel = div()
        .relative()
        .flex_none()
        .w(u(LEFT_POPUP_W))
        .flex()
        .flex_col()
        .rounded_tl(u(LEFT_POPUP_RADIUS))
        .rounded_bl(u(LEFT_POPUP_RADIUS))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(shape)
        .child(content);
    if let Some(h) = max_h {
        panel = panel.max_h(u(h));
    }
    let inner = div()
        .flex_none()
        .w(u(full))
        .pl(u(room_l))
        .pt(u(room_t))
        .pb(u(room_b))
        .child(panel);
    let clip = div()
        .flex_none()
        .overflow_hidden()
        .flex()
        .justify_end()
        .child(inner);
    let clip = wipe(clip, reveal.into(), closing, full);
    div()
        .flex()
        .justify_end()
        .w(u(full))
        .child(clip)
        .into_any_element()
}

/// The close runs under its own id: under the open's id gpui would find that animation already
/// finished and draw the popup shut at once.
fn wipe(clip: gpui::Div, reveal: ElementId, closing: bool, full: f32) -> AnyElement {
    if closing {
        motion::play(
            clip,
            (reveal, "close"),
            motion::LEFT_POPUP_OUT,
            move |d, t| d.w(u(full * (1. - t))),
        )
    } else {
        motion::play(clip, reveal, motion::LEFT_POPUP_IN, move |d, t| {
            d.w(u(full * t))
        })
    }
}

pub fn popup_shadow(k: f32) -> [BoxShadow; 1] {
    [BoxShadow {
        color: color_a(LEFT_POPUP_SHADOW_A),
        offset: point(px(-10. * k), px(12. * k)),
        blur_radius: px(18. * k),
        spread_radius: px(0.),
    }]
}

/// Where a popup hangs while its chat is in full screen: this many design px in from the chat's
/// left edge.
pub const LEFT_POPUP_INSIDE_INSET: f32 = 14.;

pub fn left_popup_inside(
    reveal: impl Into<ElementId>,
    closing: bool,
    lit: bool,
    max_h: Option<f32>,
    pad: Pad,
    body: impl IntoElement,
) -> AnyElement {
    let (pt, pr, pb, pl) = pad;
    let mut panel = div()
        .relative()
        .flex_none()
        .w(u(LEFT_POPUP_W))
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_hidden()
        .rounded(u(LEFT_POPUP_RADIUS))
        .bg(color(LEFT_POPUP_BG))
        .border(u(POPOUT_LINE_W))
        .border_color(color(if lit { POPOUT_LINE_FOCUS } else { POPOUT_LINE }))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .gap(u(LEFT_POPUP_GAP))
                .pt(u(pt))
                .pr(u(pr))
                .pb(u(pb))
                .pl(u(pl))
                .child(body),
        );
    if let Some(h) = max_h {
        panel = panel.max_h(u(h));
    }
    let clip = div()
        .flex_none()
        .overflow_hidden()
        .flex()
        .justify_end()
        .min_h_0()
        .child(panel);
    let clip = wipe(clip, reveal.into(), closing, LEFT_POPUP_W);
    div()
        .flex()
        .justify_end()
        .min_h_0()
        .w(u(LEFT_POPUP_W))
        .child(clip)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> Bounds<f32> {
        Bounds::new(point(500., 100.), size(800., 600.))
    }

    #[test]
    fn the_popup_is_300_wide_and_overlaps_the_chat_by_4() {
        let r = left_popup_rect(chat(), 160., 300.);
        assert_eq!(r.origin, point(204., 160.));
        assert_eq!(r.size, size(300., 300.));
        assert_eq!(r.origin.x + r.size.width, 504.);
    }

    #[test]
    fn the_views_list_sits_a_tenth_down_and_grows_to_four_fifths() {
        assert_eq!(left_popup_place(chat()), (160., 480.));
        let odd = Bounds::new(point(0., 0.), size(10., 333.));
        assert_eq!(left_popup_place(odd), (33., 266.));
    }

    #[test]
    fn the_btw_panel_hangs_its_bottom_lift_above_the_chat_and_is_at_most_80_percent_tall() {
        assert_eq!(left_popup_bottom_place(chat(), 130.), (160., 570., 450.));
        let tall = Bounds::new(point(0., 0.), size(300., 1000.));
        assert_eq!(left_popup_bottom_place(tall, 130.), (100., 870., 800.));
    }

    #[test]
    fn the_element_keeps_room_for_joins_and_shadow() {
        let r = left_popup_rect(chat(), 160., 300.);
        assert_eq!(left_popup_origin(r), point(144., 138.));
    }

    #[test]
    fn the_outline_runs_on_the_hairline_centre_with_joins_onto_the_chat_border() {
        let r = left_popup_rect(chat(), 160., 300.);
        let o = left_popup_outline(r, 1.);
        let (lo, hi) = o.extent();
        assert!((lo.x - 205.).abs() < 0.01, "{lo:?}");
        assert!((hi.x - 501.).abs() < 0.01, "{hi:?}");
        assert!((lo.y - (161. - 19.)).abs() < 0.01, "{lo:?}");
        assert!((hi.y - (459. + 19.)).abs() < 0.01, "{hi:?}");
        assert!((o.start.x - 501.).abs() < 0.01 && (o.end().x - 501.).abs() < 0.01);
    }

    #[test]
    fn the_seam_spans_the_joins_and_the_whole_overlap() {
        for k in [1., 0.5, 2.] {
            let r = left_popup_rect(chat(), 160., 300.);
            let r = Bounds::new(
                point(r.origin.x * k, r.origin.y * k),
                size(r.size.width * k, r.size.height * k),
            );
            let seam = left_popup_seam(r, k);
            let (lo, hi) = left_popup_outline(r, k).extent();
            assert!(seam.origin.y >= lo.y - 0.01, "k {k}: {seam:?} vs {lo:?}");
            assert!(
                seam.origin.y + seam.size.height <= hi.y + 0.01,
                "k {k}: {seam:?} vs {hi:?}"
            );
            let (top, bottom) = (r.origin.y, r.origin.y + r.size.height);
            assert!(
                (seam.origin.y - (top - 18. * k)).abs() < 0.01,
                "k {k}: {seam:?}"
            );
            assert!(
                (seam.origin.y + seam.size.height - (bottom + 18. * k)).abs() < 0.01,
                "k {k}: {seam:?}"
            );
            let right = r.origin.x + r.size.width;
            assert!((seam.origin.x - (right - 4. * k)).abs() < 0.01, "k {k}");
            assert!(seam.origin.x < left_popup_outline(r, k).start.x);
            assert!((seam.origin.x + seam.size.width - right).abs() < 0.01);
        }
    }

    #[test]
    fn the_shadow_scales_with_zoom() {
        let [s] = popup_shadow(0.5);
        assert_eq!(s.offset, point(px(-5.), px(6.)));
        assert_eq!(s.blur_radius, px(9.));
    }

    #[test]
    fn the_outline_scales_with_zoom() {
        let r = Bounds::new(point(0., 0.), size(150., 100.));
        let o = left_popup_outline(r, 0.5);
        let (lo, hi) = o.extent();
        assert!((lo.x - 0.5).abs() < 0.01 && (hi.x - 148.5).abs() < 0.01);
        assert!((lo.y - (0.5 - 9.5)).abs() < 0.01, "{lo:?}");
    }
}
