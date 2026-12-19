//! C0: drag and resize hit zones of a window, and the pointer cursor each one shows.
//!
//! A section's handles are the UX page's `.shd`; a loose View's the artifact's `.tview .rs-*`
//! (index.html 717-719). A chat and its branches have none: their section does. Each handle is a
//! strip over the window's edge, `out` px of it outside. Pure geometry in design px (canvas space at zoom 1: callers scale both
//! the rect and the point alike). [`resize_handles`] (C6) turns the rects into invisible
//! elements with their cursors; the window that owns them wires what a press does.

use std::rc::Rc;

use gpui::{
    App, Bounds, CursorStyle, Div, InteractiveElement, MouseButton, MouseDownEvent, Stateful,
    StatefulInteractiveElement, Styled, Window, div, point, size,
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
    /// Strip thickness, and how far of it lies outside the edge.
    pub thickness: f32,
    pub out: f32,
    /// Corner square's side, and how far it reaches past the right and bottom edges.
    pub corner: f32,
    pub corner_out: f32,
}

impl HandleSpec {
    /// A section (UX page `.shd`): strips 14 px thick and a 24 px corner, 5 px out, the strips
    /// 24 px in from both ends.
    pub const SECTION: HandleSpec = HandleSpec {
        right_from_top: 24.,
        right_to_bottom: 24.,
        bottom_from_left: 24.,
        bottom_to_right: 24.,
        thickness: 14.,
        out: 5.,
        corner: 24.,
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
        out: 5.,
        corner: 22.,
        corner_out: 6.,
    };

    /// The three handle rects for a window at `rect`: right, bottom, corner.
    pub fn rects(&self, rect: Bounds<f32>) -> [(HitZone, Bounds<f32>); 3] {
        let (x0, y0) = (rect.origin.x, rect.origin.y);
        let (x1, y1) = (x0 + rect.size.width, y0 + rect.size.height);
        let inside = self.thickness - self.out;
        let b =
            |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(x, y), size(w.max(0.), h.max(0.)));
        [
            (
                HitZone::Right,
                b(
                    x1 - inside,
                    y0 + self.right_from_top,
                    self.thickness,
                    rect.size.height - self.right_from_top - self.right_to_bottom,
                ),
            ),
            (
                HitZone::Bottom,
                b(
                    x0 + self.bottom_from_left,
                    y1 - inside,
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

/// The invisible handle elements of a window or section `w` x `h` design px, to lay over its own
/// element (same origin): each is placed at its rect from [`HandleSpec::rects`], shows its zone's
/// cursor and the tooltip, and calls `on_down` with its zone on a left press (the press stops
/// there). Returned with their zones; corner last, so it is on top of an edge strip it overlaps.
pub fn resize_handles(
    spec: &HandleSpec,
    w: f32,
    h: f32,
    on_down: impl Fn(HitZone, &MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Vec<(HitZone, Stateful<Div>)> {
    let on_down = Rc::new(on_down);
    spec.rects(Bounds::new(point(0., 0.), size(w, h)))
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

    /// The zone under (`x`, `y`) of a 500 x 400 box at (100, 50) (right edge x = 600, bottom
    /// y = 450): the last drawn handle that holds it. A rect holds its start, not its end.
    fn at(spec: &HandleSpec, x: f32, y: f32) -> Option<HitZone> {
        let rect = Bounds::new(point(100., 50.), size(500., 400.));
        let holds = |b: &Bounds<f32>| {
            (b.origin.x..b.origin.x + b.size.width).contains(&x)
                && (b.origin.y..b.origin.y + b.size.height).contains(&y)
        };
        (spec.rects(rect).iter().rev())
            .find(|(_, b)| holds(b))
            .map(|(z, _)| *z)
    }
    fn section(x: f32, y: f32) -> Option<HitZone> {
        at(&HandleSpec::SECTION, x, y)
    }

    #[test]
    fn a_sections_strips_reach_5_out_and_9_in() {
        assert_eq!(section(591., 200.), Some(HitZone::Right));
        assert_eq!(section(604.9, 200.), Some(HitZone::Right));
        assert_eq!(section(605., 200.), None);
        assert_eq!(section(590.9, 200.), None);
        assert_eq!(section(350., 441.), Some(HitZone::Bottom));
        assert_eq!(section(350., 454.9), Some(HitZone::Bottom));
        assert_eq!(section(350., 455.), None);
        assert_eq!(section(350., 440.9), None);
    }

    #[test]
    fn a_sections_strips_stop_24_short_of_its_corners() {
        assert_eq!(section(600., 74.), Some(HitZone::Right));
        assert_eq!(section(600., 73.9), None);
        assert_eq!(section(124., 450.), Some(HitZone::Bottom));
        assert_eq!(section(123.9, 450.), None);
    }

    #[test]
    fn a_sections_corner_is_24_square_reaching_5_out() {
        // x 581..605, y 431..455.
        assert_eq!(section(581., 431.), Some(HitZone::Corner));
        assert_eq!(section(604.9, 454.9), Some(HitZone::Corner));
        assert_eq!(section(580.9, 431.), None);
    }

    #[test]
    fn the_corner_wins_over_an_edge_strip_it_overlaps() {
        let full = HandleSpec {
            right_to_bottom: 0.,
            bottom_to_right: 0.,
            ..HandleSpec::SECTION
        };
        let [right, bottom, _] = full.rects(Bounds::new(point(100., 50.), size(500., 400.)));
        let p = point(598., 448.);
        assert!(p.y < right.1.origin.y + right.1.size.height);
        assert!(p.x < bottom.1.origin.x + bottom.1.size.width);
        assert_eq!(at(&full, p.x, p.y), Some(HitZone::Corner));
    }

    #[test]
    fn a_view_has_its_own_handle_spec() {
        let v = |x: f32, y: f32| at(&HandleSpec::VIEW, x, y);
        assert_eq!(
            v(600., 107.9),
            None,
            "the right strip starts 58 below the top, under the head"
        );
        assert_eq!(v(600., 108.), Some(HitZone::Right));
        assert_eq!((v(594.9, 200.), v(605., 200.)), (None, None));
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
