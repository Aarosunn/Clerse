//! C0: the left popup shell, the popup that grows out of a chat's left edge (artifact `.vlib`,
//! index.html 185-197; the btw panel `.cside` 473-480 and tool panel `.tpanel` 629-640 share
//! its look). 300 px wide, it overlaps the chat by 4 px; 2 px hairline on every side but the
//! chat's, outer corners 18, and concave 20 px joins above and below where it meets the chat
//! (`::before` / `::after`); a drop shadow kept off the chat; it opens with a clip that grows
//! leftward from the chat's edge (`libIn` .28 s) and closes the same way back (`libOut` .19 s).
//!
//! The shell only draws: which popup is open (one at a time, C15 / C16) is app state. Geometry
//! is pure, in design px, scaled by `k` (canvas zoom) where it is painted.
//!
//! Deliberate deviations: the joins are filled with the popup's own fill (the CSS fades them
//! into `--pbg`, 2 levels darker), and they meet the popup's top and bottom hairline without the
//! CSS's 2 px step (its 21 px tall corner boxes).

use super::*;
use crate::motion;
use crate::shapes::{self, Outline, Side};
use gpui::{
    AnyElement, Bounds, BoxShadow, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, Styled, canvas, div, fill, point, px, size,
};

/// Room the element keeps around the popup for its joins and shadow, inside the open clip
/// (`--lp-open: polygon(-60px -22px, ..., -60px calc(100% + 60px))`): left, top, bottom.
pub const LEFT_POPUP_ROOM: (f32, f32, f32) = (60., 22., 60.);

/// The popup's rect for a chat at `chat`: its right edge `LEFT_POPUP_OVERLAP` inside the chat's
/// left edge, `top` and `height` as the caller wants them.
pub fn left_popup_rect(chat: Bounds<f32>, top: f32, height: f32) -> Bounds<f32> {
    Bounds::new(
        point(chat.origin.x - LEFT_POPUP_W + LEFT_POPUP_OVERLAP, top),
        size(LEFT_POPUP_W, height),
    )
}

/// Where the Views list puts its top and how tall it may grow (`libPos`, index.html 3109): 10 %
/// of the chat's height below its top, at most 80 % of it tall.
pub fn left_popup_place(chat: Bounds<f32>) -> (f32, f32) {
    let h = chat.size.height;
    (chat.origin.y + (h * 0.1).round(), (h * 0.8).round())
}

/// Where the btw panel puts itself (`posSide`, index.html 2516): `(top, bottom, max_h)` in the
/// chat's units. Its bottom edge sits `lift` above the chat's bottom and it grows upward until
/// its top reaches `top`, 10 % of the chat's height down; it may be at most 80 % of the chat
/// tall (and leave 150 clear below), then it scrolls.
pub fn left_popup_bottom_place(chat: Bounds<f32>, lift: f32) -> (f32, f32, f32) {
    let h = chat.size.height;
    (
        chat.origin.y + h * 0.1,
        chat.origin.y + h - lift,
        (h * 0.8).min(h - 150.).round(),
    )
}

/// Where the element [`left_popup`] returns goes for a popup at `rect`: the rect's origin less
/// the room for joins and shadow ([`LEFT_POPUP_ROOM`]).
pub fn left_popup_origin(rect: Bounds<f32>) -> Point<f32> {
    point(
        rect.origin.x - LEFT_POPUP_ROOM.0,
        rect.origin.y - LEFT_POPUP_ROOM.1,
    )
}

/// The shell's outline for a popup at `popup` (screen px, `k` px per design px), along the
/// hairline's centre: convex outer corners, concave joins above and below ending on the chat's
/// 2 px border, closed by a last segment along that border (so [`shapes::rim`] leaves it out).
pub fn left_popup_outline(popup: Bounds<f32>, k: f32) -> Outline {
    let half = POPOUT_LINE_W * k / 2.;
    let right = popup.origin.x + popup.size.width;
    // The chat's border centre: the popup overlaps the chat by LEFT_POPUP_OVERLAP.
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
        Side::Left,
    )
}

/// The strip of the popup's fill over the chat's border, joins included, so the seam is open (no
/// hairline). It covers the whole overlap (the chat's border and what is past it: the outline's
/// fill ends on the border's centre and leaves its outer half showing), and only as far up and
/// down as the joins reach, so the chat's border above and below them stays whole.
pub fn left_popup_seam(popup: Bounds<f32>, k: f32) -> Bounds<f32> {
    // The outline's top and bottom are its joins' ends on the chat's border.
    let (lo, hi) = left_popup_outline(popup, k).extent();
    let right = popup.origin.x + popup.size.width;
    let x = right - LEFT_POPUP_OVERLAP * k;
    Bounds::new(point(x, lo.y), size(right - x, hi.y - lo.y))
}

/// The left popup: `body` laid out in a 300 px column (padding and row gap from the artifact),
/// at most `max_h` design px tall. `lit` = the lighter hairline (btw, tool panel). `reveal`
/// keys the open (or, with `closing`, the close) animation; a closing popup stays drawn until
/// the caller drops it after `LEFT_POPUP_CLOSE_MS`. Place it at [`left_popup_origin`].
/// A popup's padding: top, right, bottom, left (design px). `.vlib`'s is [`LEFT_POPUP_PAD`]; a
/// panel that pads its own parts passes [`LEFT_POPUP_BARE`].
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
            // The drop shadow goes under everything and, painted here with the rem size in hand,
            // zooms with the canvas (`BoxShadow` takes `Pixels` only).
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
            // Painted first, so the joins' hairline ends stay on top of it.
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
    // Shrinks to the panel's max height and clips what is past it, so a long list never runs
    // over the bottom hairline and join (the panel itself stays unclipped: the shape's joins
    // reach 20 px above and below it).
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
        // A press inside never reaches the canvas or the chat behind it (the room around the
        // panel, kept for joins and shadow, lets presses through).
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
    // The clip grows from the chat's edge (its right side) leftward; the content stays put.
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

/// The wipe of the popup's clip, `full` design px wide: it grows from the chat's edge on open
/// (UX `libIn` / `spOpen`) and shrinks back into it on close (`libOut` / `spClose`, ease-in).
/// The close runs under its own id: under the open's id gpui would find that animation already
/// finished and draw the popup shut at once.
fn wipe(clip: gpui::Div, reveal: ElementId, closing: bool, full: f32) -> AnyElement {
    if closing {
        motion::animate_eased(
            clip,
            (reveal, "close"),
            motion::dur(LEFT_POPUP_CLOSE_MS),
            motion::ease_drawer_out,
            move |d, t| d.w(u(full * (1. - t))),
        )
    } else {
        motion::animate_eased(
            clip,
            reveal,
            motion::dur(LEFT_POPUP_OPEN_MS),
            motion::ease_lift,
            move |d, t| d.w(u(full * t)),
        )
    }
}

/// The popup's drop shadow at canvas zoom `k` (`.vlib`, `.cside`, `.tpanel`:
/// `drop-shadow(-10px 12px 18px rgba(0, 0, 0, .35))` in world px).
pub fn popup_shadow(k: f32) -> [BoxShadow; 1] {
    [BoxShadow {
        color: color_a(LEFT_POPUP_SHADOW_A),
        offset: point(px(-10. * k), px(12. * k)),
        blur_radius: px(18. * k),
        spread_radius: px(0.),
    }]
}

/// Where a popup hangs while its chat is in full screen (`.tpanel.inside`, `posSide`): over the
/// chat's own left side, this many design px in from its left edge. Place the element
/// [`left_popup_inside`] returns at the chat's left edge plus this, and at the top the popup
/// wants.
pub const LEFT_POPUP_INSIDE_INSET: f32 = 14.;

/// The left popup over its chat, for a chat in full screen: no room beside it, so it stands
/// inside, a closed 2 px hairline round it, every corner 18 and no joins. `lit` = the lighter
/// hairline; `closing`, `max_h`, `body` and the animation key `reveal` as in [`left_popup`].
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
    // The same wipe as beside the chat (UX `spOpen`): in from the right edge, the content still.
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
        // libPos rounds both.
        let odd = Bounds::new(point(0., 0.), size(10., 333.));
        assert_eq!(left_popup_place(odd), (33., 266.));
    }

    #[test]
    fn the_btw_panel_hangs_its_bottom_lift_above_the_chat_and_is_at_most_80_percent_tall() {
        // 600 tall: 10 % line at 160, bottom 130 up from 700; 80 % = 480 but 150 stays clear.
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
        // Left hairline centre 1 px in; the joins end on the chat's border centre (x 501),
        // 19 px (join radius at the hairline centre) beyond the popup's top and bottom.
        assert!((lo.x - 205.).abs() < 0.01, "{lo:?}");
        assert!((hi.x - 501.).abs() < 0.01, "{hi:?}");
        assert!((lo.y - (161. - 19.)).abs() < 0.01, "{lo:?}");
        assert!((hi.y - (459. + 19.)).abs() < 0.01, "{hi:?}");
        // Closed along the chat's border: start and end both on it.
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
            // Never above or below where the outline (the joins' rim) ends: the chat's border
            // there stays.
            let (lo, hi) = left_popup_outline(r, k).extent();
            assert!(seam.origin.y >= lo.y - 0.01, "k {k}: {seam:?} vs {lo:?}");
            assert!(
                seam.origin.y + seam.size.height <= hi.y + 0.01,
                "k {k}: {seam:?} vs {hi:?}"
            );
            // The joins' rim ends 18 px (join 20 less the 2 px hairline) above the popup's top
            // and below its bottom: the seam runs exactly that far, no further (the chat's
            // border beyond stays whole).
            let (top, bottom) = (r.origin.y, r.origin.y + r.size.height);
            assert!(
                (seam.origin.y - (top - 18. * k)).abs() < 0.01,
                "k {k}: {seam:?}"
            );
            assert!(
                (seam.origin.y + seam.size.height - (bottom + 18. * k)).abs() < 0.01,
                "k {k}: {seam:?}"
            );
            // The whole 4 px overlap: the chat's 2 px border (both halves) and past it; the
            // outline's fill stops on the border's centre.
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
        // Hairline 1 px at half zoom: centre .5 in; overlap 2, joins 9.5.
        assert!((lo.x - 0.5).abs() < 0.01 && (hi.x - 148.5).abs() < 0.01);
        assert!((lo.y - (0.5 - 9.5)).abs() < 0.01, "{lo:?}");
    }
}
