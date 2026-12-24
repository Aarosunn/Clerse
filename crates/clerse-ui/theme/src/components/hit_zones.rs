use std::rc::Rc;

use gpui::{
    App, Bounds, CursorStyle, Div, InteractiveElement, MouseButton, MouseDownEvent, Stateful,
    StatefulInteractiveElement, Styled, Window, div, point, px, size,
};

use super::text_tip;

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

pub const GRIP: f32 = 14.;
const INTO_TILE: f32 = 4.;
const MOST_PAD: f32 = 30.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleSpec {
    pub right_from_top: f32,
    pub bottom_from_left: f32,
    pub inside_px: f32,
    pub corner_inside_px: f32,
}

impl HandleSpec {
    pub const SECTION: HandleSpec = HandleSpec {
        right_from_top: 24.,
        bottom_from_left: 24.,
        inside_px: 9.,
        corner_inside_px: 19.,
    };

    pub const VIEW: HandleSpec = HandleSpec {
        right_from_top: 58.,
        bottom_from_left: 16.,
        inside_px: 5.,
        corner_inside_px: 15.,
    };

    pub fn corner_reach(&self, zoom: f32) -> f32 {
        (self.corner_inside_px * zoom).clamp(self.inside_px, self.corner_inside_px)
    }

    pub fn rects(&self, (w, h): (f32, f32), zoom: f32) -> [(HitZone, Bounds<f32>); 3] {
        let (w, h) = (w * zoom, h * zoom);
        let (top, left) = (self.right_from_top * zoom, self.bottom_from_left * zoom);
        let corner = self.corner_reach(zoom);
        let square = corner + GRIP - self.inside_px;
        let b =
            |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(x, y), size(w.max(0.), h.max(0.)));
        [
            (HitZone::Right, b(w - self.inside_px, top, GRIP, h - top)),
            (HitZone::Bottom, b(left, h - self.inside_px, w - left, GRIP)),
            (HitZone::Corner, b(w - corner, h - corner, square, square)),
        ]
    }
}

pub fn gutter_rect(r: (f32, f32, f32, f32), beside: bool, zoom: f32) -> Bounds<f32> {
    let (x, y, w, h) = (r.0 * zoom, r.1 * zoom, r.2 * zoom, r.3 * zoom);
    match beside {
        true => {
            let more = (GRIP - w).max(2. * INTO_TILE);
            Bounds::new(point(x - more / 2., y), size(w + more, h))
        }
        false => {
            let more = (GRIP - h).max(INTO_TILE);
            Bounds::new(point(x, y - more), size(w, h + more))
        }
    }
}

pub fn last_tile_rects(
    (x, y, w, h): (f32, f32, f32, f32),
    section: (f32, f32),
    zoom: f32,
) -> impl Iterator<Item = (HitZone, Bounds<f32>)> {
    let (right, bottom) = (section.0 - x - w, section.1 - y - h);
    let from = |v: f32| v * zoom - INTO_TILE;
    let to = |v: f32| v * zoom + INTO_TILE;
    let beside = Bounds::new(point(from(x + w), y * zoom), size(to(right), h * zoom));
    let under = Bounds::new(point(x * zoom, from(y + h)), size(w * zoom, to(bottom)));
    let corner = Bounds::new(point(from(x + w), from(y + h)), size(to(right), to(bottom)));
    let (last_x, last_y) = (right < MOST_PAD, bottom < MOST_PAD);
    [
        last_x.then_some((HitZone::Right, beside)),
        last_y.then_some((HitZone::Bottom, under)),
        (last_x && last_y).then_some((HitZone::Corner, corner)),
    ]
    .into_iter()
    .flatten()
}

fn held_at(r: Bounds<f32>) -> Div {
    div()
        .absolute()
        .left(px(r.origin.x))
        .top(px(r.origin.y))
        .w(px(r.size.width))
        .h(px(r.size.height))
}

pub fn resize_handles(
    spec: &HandleSpec,
    size: (f32, f32),
    zoom: f32,
    on_down: impl Fn(HitZone, &MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Vec<(HitZone, Stateful<Div>)> {
    let on_down = Rc::new(on_down);
    spec.rects(size, zoom)
        .into_iter()
        .map(|(zone, r)| {
            let on = on_down.clone();
            let el = held_at(r)
                .id(match zone {
                    HitZone::Right => "rs-r",
                    HitZone::Bottom => "rs-b",
                    HitZone::Corner => "rs-c",
                    HitZone::Head => "rs-head",
                })
                .cursor(zone.cursor())
                .tooltip(text_tip(RESIZE_TIP))
                .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                    cx.stop_propagation();
                    on(zone, e, w, cx);
                });
            (zone, el)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZOOMS: [f32; 5] = [0.35, 0.5, 1., 1.5, 2.];

    fn zones(spec: &HandleSpec, zoom: f32) -> impl Fn(f32, f32) -> Option<HitZone> {
        let rects = spec.rects((500., 400.), zoom);
        move |x, y| {
            let (x, y) = (500. * zoom + x, 400. * zoom + y);
            let holds = |b: &Bounds<f32>| {
                (b.origin.x..b.origin.x + b.size.width).contains(&x)
                    && (b.origin.y..b.origin.y + b.size.height).contains(&y)
            };
            (rects.iter().rev())
                .find(|(_, b)| holds(b))
                .map(|(z, _)| *z)
        }
    }

    #[test]
    fn a_strip_is_as_wide_on_the_screen_at_every_zoom() {
        for zoom in ZOOMS {
            for (spec, inside, out) in [(HandleSpec::SECTION, 9., 5.), (HandleSpec::VIEW, 5., 9.)] {
                let at = zones(&spec, zoom);
                let up = -200. * zoom;
                assert_eq!(at(-inside, up), Some(HitZone::Right));
                assert_eq!(at(out - 0.1, up), Some(HitZone::Right));
                assert_eq!((at(-inside - 0.1, up), at(out, up)), (None, None));
                assert_eq!(at(up, -inside), Some(HitZone::Bottom));
                assert_eq!(at(up, out - 0.1), Some(HitZone::Bottom));
                assert_eq!((at(up, -inside - 0.1), at(up, out)), (None, None));
            }
        }
    }

    #[test]
    fn strips_run_from_under_the_head_to_the_corner() {
        for zoom in ZOOMS {
            for spec in [HandleSpec::SECTION, HandleSpec::VIEW] {
                let at = zones(&spec, zoom);
                let from = (spec.right_from_top - 400.) * zoom;
                assert_eq!(at(0., from - 0.1), None);
                let from = from.ceil() as i32;
                assert!((from..0).all(|y| at(0., y as f32).is_some()), "{zoom}");
                let from = (spec.bottom_from_left - 500.) * zoom;
                assert_eq!(at(from - 0.1, 0.), None);
                let from = from.ceil() as i32;
                assert!((from..0).all(|x| at(x as f32, 0.).is_some()), "{zoom}");
            }
        }
    }

    #[test]
    fn the_corner_wins_over_the_strips_and_is_no_smaller() {
        for zoom in ZOOMS {
            for spec in [HandleSpec::SECTION, HandleSpec::VIEW] {
                let at = zones(&spec, zoom);
                let reach = spec.corner_reach(zoom);
                assert!(reach >= spec.inside_px && reach <= spec.corner_inside_px);
                for to in [-reach, 0., GRIP - spec.inside_px - 0.1] {
                    assert_eq!(at(to, to), Some(HitZone::Corner), "{zoom}: {to}");
                }
                assert_ne!(at(-reach - 0.1, 0.), Some(HitZone::Corner));
            }
        }
    }

    #[test]
    fn a_gap_is_held_by_all_of_it_and_the_edges_of_the_windows_beside_it() {
        for zoom in ZOOMS {
            let gap = 14. * zoom;
            let beside = gutter_rect((100., 20., 14., 300.), true, zoom);
            assert!((beside.size.width - (gap + 8.).max(GRIP)).abs() < 1e-3);
            assert!((beside.center().x - (100. * zoom + gap / 2.)).abs() < 1e-3);
            let under = gutter_rect((0., 100., 300., 14.), false, zoom);
            assert!((under.size.height - (gap + 4.).max(GRIP)).abs() < 1e-3);
            assert!(
                (under.bottom() - 114. * zoom).abs() < 1e-3,
                "not over the tab below"
            );
        }
    }

    #[test]
    fn a_sections_pad_is_held_from_inside_its_last_windows() {
        let zones = |tile| last_tile_rects(tile, (500., 400.), 0.5).collect::<Vec<_>>();
        let last = zones((14., 12., 472., 374.));
        let kinds: Vec<_> = last.iter().map(|(z, _)| *z).collect();
        assert_eq!(kinds, [HitZone::Right, HitZone::Bottom, HitZone::Corner]);
        let ends = |b: &Bounds<f32>| (b.origin.x, b.right(), b.origin.y, b.bottom());
        assert_eq!(ends(&last[0].1), (239., 250., 6., 193.));
        assert_eq!(ends(&last[1].1), (7., 243., 189., 200.));
        assert_eq!(ends(&last[2].1), (239., 250., 189., 200.));
        assert_eq!(zones((14., 12., 200., 200.)), []);
    }

    #[test]
    fn each_zone_shows_its_cursor() {
        assert_eq!(HitZone::Right.cursor(), CursorStyle::ResizeLeftRight);
        assert_eq!(HitZone::Bottom.cursor(), CursorStyle::ResizeUpDown);
        assert_eq!(HitZone::Corner.cursor(), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(HitZone::Head.cursor(), CursorStyle::OpenHand);
    }
}
