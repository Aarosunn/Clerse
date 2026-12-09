//! C0: drag and resize hit zones of a window, and the pointer cursor each one shows.
//!
//! Artifact: a chat's handles `.rs-r` / `.rs-b` / `.rs-c` (index.html 1081-1084), a View's
//! (`.tview .rs-*`, 717-719), and the chat's head (`.play .cwin-head { cursor: grab }`, 400).
//! Each handle is a strip straddling the window's edge: it starts `out` px outside the edge and
//! reaches as far inside. A chat's handles hang off its body (`.cwin-body`, below the head), so
//! their offsets count from the head's bottom; a View's hang off the whole View. Pure geometry in design px (canvas space at zoom 1: callers scale both
//! the rect and the point alike). [`resize_handles`] (C6) turns the rects into invisible
//! elements with their cursors; the window that owns them wires what a press does.

use std::rc::Rc;

use gpui::{
    App, Bounds, CursorStyle, Div, InteractiveElement, MouseButton, MouseDownEvent, Point,
    Stateful, StatefulInteractiveElement, Styled, Window, div, point, size,
};

use super::text_tip;
use crate::tokens::u;

/// The handles' tooltip, the artifact's `title` (index.html 2296, 3008).
pub const RESIZE_TIP: &str = "Drag to resize, double-click for the default size";

/// What a pointer press at a spot of a window would start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitZone {
    /// Right edge: resize the width.
    Right,
    /// Bottom edge: resize the height.
    Bottom,
    /// Bottom-right corner: resize both.
    Corner,
    /// The head (title bar): move the window.
    Head,
}

impl HitZone {
    /// The cursor the artifact shows over the zone (`ew-resize`, `ns-resize`, `nwse-resize`,
    /// `grab`). While a head drag is held the caller shows `ClosedHand`.
    pub fn cursor(self) -> CursorStyle {
        match self {
            HitZone::Right => CursorStyle::ResizeLeftRight,
            HitZone::Bottom => CursorStyle::ResizeUpDown,
            HitZone::Corner => CursorStyle::ResizeUpLeftDownRight,
            HitZone::Head => CursorStyle::OpenHand,
        }
    }
}

/// Where a window's resize handles sit (design px, from the artifact's CSS).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleSpec {
    /// The right strip runs from this far below the top ...
    pub right_from_top: f32,
    /// ... to this far above the bottom.
    pub right_to_bottom: f32,
    /// The bottom strip runs from this far right of the left edge ...
    pub bottom_from_left: f32,
    /// ... to this far left of the right edge.
    pub bottom_to_right: f32,
    /// Strip thickness (centred on the edge: `thickness / 2` outside).
    pub thickness: f32,
    /// Corner square's side, and how far it reaches past the right and bottom edges.
    pub corner: f32,
    pub corner_out: f32,
}

impl HandleSpec {
    /// A chat (and a branch): `.rs-r { right: -5px; top: 12px; bottom: 14px; width: 10px }`,
    /// `.rs-b { bottom: -5px; left: 12px; right: 14px; height: 10px }`,
    /// `.rs-c { right: -5px; bottom: -5px; width: 18px; height: 18px }`.
    pub const CHAT: HandleSpec = HandleSpec {
        right_from_top: 12.,
        right_to_bottom: 14.,
        bottom_from_left: 12.,
        bottom_to_right: 14.,
        thickness: 10.,
        corner: 18.,
        corner_out: 5.,
    };

    /// A View: the right strip starts below its head (`top: 58px; bottom: 16px`), the bottom one
    /// 16 px in from both ends, the corner 22 px reaching 6 px out.
    pub const VIEW: HandleSpec = HandleSpec {
        right_from_top: 58.,
        right_to_bottom: 16.,
        bottom_from_left: 16.,
        bottom_to_right: 16.,
        thickness: 10.,
        corner: 22.,
        corner_out: 6.,
    };

    /// The three handle rects for a window at `rect`: right, bottom, corner.
    pub fn rects(&self, rect: Bounds<f32>) -> [(HitZone, Bounds<f32>); 3] {
        let (x0, y0) = (rect.origin.x, rect.origin.y);
        let (x1, y1) = (x0 + rect.size.width, y0 + rect.size.height);
        let half = self.thickness / 2.;
        let b =
            |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(x, y), size(w.max(0.), h.max(0.)));
        [
            (
                HitZone::Right,
                b(
                    x1 - half,
                    y0 + self.right_from_top,
                    self.thickness,
                    rect.size.height - self.right_from_top - self.right_to_bottom,
                ),
            ),
            (
                HitZone::Bottom,
                b(
                    x0 + self.bottom_from_left,
                    y1 - half,
                    rect.size.width - self.bottom_from_left - self.bottom_to_right,
                    self.thickness,
                ),
            ),
            (
                HitZone::Corner,
                b(
                    x1 + self.corner_out - self.corner,
                    y1 + self.corner_out - self.corner,
                    self.corner,
                    self.corner,
                ),
            ),
        ]
    }
}

/// Half-open containment (`origin <= p < origin + size`), so neighbouring zones never both claim
/// a point on their shared line.
fn inside(b: Bounds<f32>, p: Point<f32>) -> bool {
    p.x >= b.origin.x
        && p.y >= b.origin.y
        && p.x < b.origin.x + b.size.width
        && p.y < b.origin.y + b.size.height
}

/// The part of a window at `rect` its handles hang off: below a head `head_h` tall (the chat's
/// `.cwin-body`), or all of it when there is no drag head.
pub fn handle_host(rect: Bounds<f32>, head_h: Option<f32>) -> Bounds<f32> {
    let h = head_h.unwrap_or(0.).clamp(0., rect.size.height);
    Bounds::new(
        point(rect.origin.x, rect.origin.y + h),
        size(rect.size.width, rect.size.height - h),
    )
}

/// The zone under `p` for a window at `rect` with handles `spec`, and a head `head_h` tall across
/// the window's top (`None`: no drag head, e.g. a View whose head the caller handles itself).
/// The handles hang off [`handle_host`], so they never reach into the head (nor its controls).
/// The corner wins over the edges.
pub fn zone_at(
    rect: Bounds<f32>,
    p: Point<f32>,
    spec: &HandleSpec,
    head_h: Option<f32>,
) -> Option<HitZone> {
    let [right, bottom, corner] = spec.rects(handle_host(rect, head_h));
    for (zone, b) in [corner, right, bottom] {
        if inside(b, p) {
            return Some(zone);
        }
    }
    let head = Bounds::new(rect.origin, size(rect.size.width, head_h?));
    inside(head, p).then_some(HitZone::Head)
}

/// The invisible handle elements of a window `w` x `h` design px (spec `spec`, a head `head_h`
/// tall: see [`zone_at`]), to lay over the window's own element (same origin): each is placed at
/// its rect from [`HandleSpec::rects`], shows its zone's cursor and the artifact's tooltip, and
/// calls `on_down` with its zone on a left press (the press stops there). Returned with their
/// zones, in [`HandleSpec::rects`] order; corner last, so it is
/// on top where it overlaps an edge strip: the same precedence as [`zone_at`].
pub fn resize_handles(
    spec: &HandleSpec,
    w: f32,
    h: f32,
    head_h: Option<f32>,
    on_down: impl Fn(HitZone, &MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Vec<(HitZone, Stateful<Div>)> {
    let on_down = Rc::new(on_down);
    let host = handle_host(Bounds::new(point(0., 0.), size(w, h)), head_h);
    spec.rects(host)
        .into_iter()
        .map(|(zone, r)| {
            let on = on_down.clone();
            let el = div()
                .id(match zone {
                    HitZone::Right => "rs-r",
                    HitZone::Bottom => "rs-b",
                    HitZone::Corner => "rs-c",
                    HitZone::Head => "rs-head",
                })
                .absolute()
                .left(u(r.origin.x))
                .top(u(r.origin.y))
                .w(u(r.size.width))
                .h(u(r.size.height))
                .cursor(zone.cursor())
                .tooltip(text_tip(RESIZE_TIP))
                .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                    cx.stop_propagation();
                    on(zone, e, w, cx)
                });
            (zone, el)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 500 x 400 chat at (100, 50): right edge x = 600, bottom y = 450.
    fn chat() -> Bounds<f32> {
        Bounds::new(point(100., 50.), size(500., 400.))
    }

    fn at(x: f32, y: f32) -> Option<HitZone> {
        zone_at(chat(), point(x, y), &HandleSpec::CHAT, Some(30.))
    }

    #[test]
    fn the_right_strip_straddles_the_edge_5_px_each_way() {
        assert_eq!(at(595., 200.), Some(HitZone::Right));
        assert_eq!(at(604.9, 200.), Some(HitZone::Right));
        assert_eq!(at(605., 200.), None);
        assert_eq!(at(594.9, 200.), None);
    }

    #[test]
    fn the_right_strip_runs_from_12_below_the_head_to_14_above_the_bottom() {
        // The head is 30 tall, so the body (the strips' host) starts at y 80.
        assert_eq!(at(600., 92.), Some(HitZone::Right));
        assert_eq!(at(600., 91.9), None, "the body's first 12 px are no zone");
        assert_eq!(at(600., 435.9), Some(HitZone::Right));
        // 436..441 is neither: the right strip ended and the corner starts at 437.
        assert_eq!(at(600., 436.5), None);
    }

    #[test]
    fn no_handle_reaches_into_the_head() {
        // The head's right end, where the controls sit, is all head, up to the edge.
        for y in [50., 62., 70., 79.9] {
            for x in [590., 599., 599.9] {
                assert_eq!(at(x, y), Some(HitZone::Head), "({x}, {y})");
            }
        }
        // Without a head the strips count from the window's own top.
        let no_head = |x: f32, y: f32| zone_at(chat(), point(x, y), &HandleSpec::CHAT, None);
        assert_eq!(no_head(600., 62.), Some(HitZone::Right));
    }

    #[test]
    fn the_bottom_strip_runs_from_12_to_14_short_of_the_ends() {
        assert_eq!(at(112., 450.), Some(HitZone::Bottom));
        assert_eq!(at(111.9, 450.), None);
        assert_eq!(at(585.9, 450.), Some(HitZone::Bottom));
        assert_eq!(at(350., 454.9), Some(HitZone::Bottom));
        assert_eq!(at(350., 455.), None);
    }

    #[test]
    fn the_corner_is_18_square_reaching_5_out() {
        // Corner: x 587..605, y 437..455.
        assert_eq!(at(600., 450.), Some(HitZone::Corner));
        assert_eq!(at(587., 437.), Some(HitZone::Corner));
        assert_eq!(at(604.9, 454.9), Some(HitZone::Corner));
        // The bottom strip stops 14 short of the edge (x 586), a px before the corner starts.
        assert_eq!(at(586.5, 450.), None);
    }

    #[test]
    fn the_corner_wins_over_an_edge_strip_it_overlaps() {
        // The chat's strips stop short of its corner; this spec's run to the very ends, so
        // both strips cover the corner square too.
        let full = HandleSpec {
            right_to_bottom: 0.,
            bottom_to_right: 0.,
            ..HandleSpec::CHAT
        };
        // Inside every one of them (the strips end half-open at the window's right edge).
        let p = point(598., 448.);
        let [right, bottom, corner] = full.rects(chat());
        assert!(inside(right.1, p) && inside(bottom.1, p) && inside(corner.1, p));
        assert_eq!(zone_at(chat(), p, &full, None), Some(HitZone::Corner));
    }

    #[test]
    fn the_head_moves_and_the_body_is_no_zone() {
        assert_eq!(at(300., 60.), Some(HitZone::Head));
        assert_eq!(at(300., 80.), None);
        assert_eq!(
            zone_at(chat(), point(300., 60.), &HandleSpec::CHAT, None),
            None,
            "no head given, no head zone"
        );
    }

    #[test]
    fn a_view_has_its_own_handle_spec() {
        let v = |x: f32, y: f32| zone_at(chat(), point(x, y), &HandleSpec::VIEW, None);
        assert_eq!(
            v(600., 107.9),
            None,
            "the right strip starts 58 below the top"
        );
        assert_eq!(v(600., 108.), Some(HitZone::Right));
        assert_eq!(v(115.9, 450.), None, "the bottom strip starts 16 in");
        // Corner: 22 square reaching 6 out: x 584..606.
        assert_eq!(v(605.9, 455.9), Some(HitZone::Corner));
        assert_eq!(v(584., 434.), Some(HitZone::Corner));
    }

    #[test]
    fn each_zone_shows_its_cursor() {
        assert_eq!(HitZone::Right.cursor(), CursorStyle::ResizeLeftRight);
        assert_eq!(HitZone::Bottom.cursor(), CursorStyle::ResizeUpDown);
        assert_eq!(HitZone::Corner.cursor(), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(HitZone::Head.cursor(), CursorStyle::OpenHand);
    }
}
