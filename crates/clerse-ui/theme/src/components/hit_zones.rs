use std::rc::Rc;

use gpui::{
    App, Bounds, CursorStyle, Div, InteractiveElement, MouseButton, MouseDownEvent, Stateful,
    StatefulInteractiveElement, Styled, Window, div, point, size,
};

use super::text_tip;
use crate::tokens::u;

pub const RESIZE_TIP: &str = "Drag to resize, double-click for the default size";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitZone {
    Right,
    Bottom,
    Corner,
    Head,
}

impl HitZone {
    pub fn cursor(self) -> CursorStyle {
        match self {
            HitZone::Right => CursorStyle::ResizeLeftRight,
            HitZone::Bottom => CursorStyle::ResizeUpDown,
            HitZone::Corner => CursorStyle::ResizeUpLeftDownRight,
            HitZone::Head => CursorStyle::OpenHand,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleSpec {
    pub right_from_top: f32,
    pub right_to_bottom: f32,
    pub bottom_from_left: f32,
    pub bottom_to_right: f32,
    pub thickness: f32,
    pub out: f32,
    pub corner: f32,
    pub corner_out: f32,
}

impl HandleSpec {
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

/// Laid over a window of `w` x `h` design px with the same origin. The corner comes last, on top of
/// the strips it overlaps.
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
