//! The mark in the colours of a chat's agent: `LOGO_THEMES` in docs/artifact/versions/v3.

use std::cell::OnceCell;

use gpui::{
    Background, Bounds, ContentMask, Hsla, Path, Pixels, Point, Window, linear_color_stop,
    linear_gradient, point, px,
};

use crate::components::AgentLook;
use crate::mark_data::RING;
use crate::tokens::{BRICK, CREAM, color};

const TOP: f32 = (45. - 256.) / 218.;
const FOOT: f32 = (466. - 256.) / 218.;

const CODEX: [(f32, u32); 6] = [
    (0., 0xDCD6FF),
    (0.22, 0x8F8AF2),
    (0.42, 0x5552E2),
    (0.56, 0x8C9CF4),
    (0.74, 0x4A4FE6),
    (1., 0x2A26C8),
];
const CODEX_EYE: u32 = 0xF5F4FF;

const ANTIGRAVITY_DEG: [(f32, u32); 6] = [
    (149., 0x4289F7),
    (165., 0x24A6C5),
    (180., 0x63BE8A),
    (202., 0xC7BC46),
    (222., 0xEA9723),
    (258., 0xEF6149),
];
const ANTIGRAVITY_EYE: u32 = 0xEEF4FF;
/// A piece goes on under the next: two soft edges that only touch leave a line.
const UNDER_DEG: f32 = 7.;

type Corners = [Point<Pixels>; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BodyFill {
    Plain(Hsla),
    Bands,
    Sweep,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub(crate) centre: Point<Pixels>,
    pub(crate) half: f32,
    pub(crate) lift: f32,
    pub(crate) turn: f32,
}

impl Placed {
    fn at(self, x: f32, y: f32) -> Point<Pixels> {
        self.centre + point(px(x * self.half), px((y + self.lift) * self.half))
    }

    fn ring(self) -> Point<Pixels> {
        self.at(RING[0], RING[1])
    }
}

impl BodyFill {
    pub(crate) fn of(look: AgentLook) -> (BodyFill, Hsla) {
        let (body, eye) = match look {
            AgentLook::Codex => (BodyFill::Bands, CODEX_EYE),
            AgentLook::Antigravity => (BodyFill::Sweep, ANTIGRAVITY_EYE),
            AgentLook::Claude | AgentLook::Other => (BodyFill::Plain(color(BRICK)), CREAM),
        };
        (body, color(eye))
    }

    pub(crate) fn paint(self, body: Path<Pixels>, at: Placed, alpha: f32, window: &mut Window) {
        match self {
            BodyFill::Plain(c) => window.paint_path(body, c.opacity(alpha)),
            BodyFill::Bands => {
                let area = area_of(&body);
                for band in bands(area, at, window.scale_factor()) {
                    window.with_content_mask(Some(ContentMask { bounds: band.on }), |window| {
                        let seen = area.intersect(&window.content_mask().bounds);
                        window.paint_path(body.clone(), band.blend.over(seen, alpha));
                    });
                }
            }
            BodyFill::Sweep => paint_sweep(sweep(&body, at), at, alpha, window),
        }
    }

    pub(crate) fn paint_resting(
        self,
        body: impl Fn(f32, Point<Pixels>) -> Option<Path<Pixels>>,
        at: Placed,
        window: &mut Window,
    ) {
        const CUT_AT: f32 = 64.;
        thread_local! {
            static PIECES: OnceCell<Vec<Piece>> = const { OnceCell::new() };
        }
        if self != BodyFill::Sweep {
            if let Some(path) = body(at.half, at.centre) {
                self.paint(path, at, 1., window);
            }
            return;
        }
        let make = || {
            let (centre, half) = (Point::default(), CUT_AT);
            let path = body(half, centre);
            path.map_or(vec![], |p| sweep(&p, Placed { centre, half, ..at }))
        };
        let placed = |p: &Piece| Piece {
            path: p.path.resized(at.half / CUT_AT).moved(at.centre),
            ..*p
        };
        let pieces = PIECES.with(|kept| kept.get_or_init(make).iter().map(placed).collect());
        paint_sweep(pieces, at, 1., window);
    }
}

fn paint_sweep(pieces: Vec<Piece>, at: Placed, alpha: f32, window: &mut Window) {
    for p in pieces {
        let seen = area_of(&p.path).intersect(&window.content_mask().bounds);
        let blend = p.blend(at);
        window.paint_path(p.path, blend.over(seen, alpha));
    }
}

fn area_of(path: &Path<Pixels>) -> Bounds<Pixels> {
    let mut corners = path.corners();
    let first = corners.next().unwrap_or_default();
    let (from, to) = corners.fold((first, first), |(from, to), p| (from.min(&p), to.max(&p)));
    Bounds::from_corners(from, to)
}

fn dot(a: Point<f32>, b: Point<f32>) -> f32 {
    a.x * b.x + a.y * b.y
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Blend {
    unit_way: Point<f32>,
    from: Point<Pixels>,
    to: Point<Pixels>,
    colours: [u32; 2],
}

impl Blend {
    fn in_gpui(&self, seen: Bounds<Pixels>) -> (f32, [f32; 2]) {
        let (w, h) = (f32::from(seen.size.width), f32::from(seen.size.height));
        let unit_way = self.unit_way;
        let before_gpui_squeezes_it = match w > h {
            true => point(unit_way.x, unit_way.y * w / h),
            false => point(unit_way.x * h / w, unit_way.y),
        };
        let angle = before_gpui_squeezes_it
            .y
            .atan2(before_gpui_squeezes_it.x)
            .to_degrees()
            + 90.;
        let side = if unit_way.x.abs() > unit_way.y.abs() {
            w
        } else {
            h
        };
        let place =
            |p: Point<Pixels>| dot((p - seen.center()).map(f32::from), unit_way) / side + 0.5;
        (angle.rem_euclid(360.), [place(self.from), place(self.to)])
    }

    fn over(&self, seen: Bounds<Pixels>, alpha: f32) -> Background {
        let (angle, [from, to]) = self.in_gpui(seen);
        let [a, b] = self.colours.map(|c| color(c).opacity(alpha));
        linear_gradient(angle, linear_color_stop(a, from), linear_color_stop(b, to))
    }
}

#[derive(Clone, Copy, Debug)]
struct Band {
    on: Bounds<Pixels>,
    blend: Blend,
}

fn bands(area: Bounds<Pixels>, at: Placed, scale: f32) -> impl Iterator<Item = Band> {
    let to_device_row = move |y: Pixels| px((f32::from(y) * scale).round() / scale);
    let last = CODEX.len() - 2;
    (CODEX.windows(2).enumerate()).filter_map(move |(i, pair)| {
        let [from, to] = [0, 1].map(|n| at.at(0., TOP + (FOOT - TOP) * pair[n].0));
        let top = if i == 0 {
            area.top()
        } else {
            to_device_row(from.y)
        };
        let foot = if i == last {
            area.bottom()
        } else {
            to_device_row(to.y)
        };
        let on = Bounds::from_corners(
            point(
                area.left() - px(1.),
                if i == 0 { top - px(1.) } else { top },
            ),
            point(
                area.right() + px(1.),
                if i == last { foot + px(1.) } else { foot },
            ),
        );
        let blend = Blend {
            unit_way: point(0., 1.),
            from,
            to,
            colours: [pair[0].1, pair[1].1],
        };
        (top < foot).then_some(Band { on, blend })
    })
}

#[derive(Clone, Debug)]
struct Piece {
    path: Path<Pixels>,
    pair: usize,
    inside: f32,
}

impl Piece {
    fn blend(&self, at: Placed) -> Blend {
        let [(a, from), (b, to)] = [0, 1].map(|n| ANTIGRAVITY_DEG[self.pair + n]);
        let (sin, cos) = ((a + b) / 2. + at.turn).to_radians().sin_cos();
        let unit_way = point(-sin, cos);
        let reach = self.inside * at.half * ((b - a) / 2.).to_radians().sin();
        let along = unit_way.map(|v| px(v * reach));
        Blend {
            unit_way,
            from: at.ring() - along,
            to: at.ring() + along,
            colours: [from, to],
        }
    }
}

fn sweep(body: &Path<Pixels>, at: Placed) -> Vec<Piece> {
    let corners: Vec<_> = body.corners().collect();
    let triangles = corners.as_chunks::<3>().0;
    let ring = at.ring();
    let from_ring = |p: &Point<Pixels>| {
        let d = (*p - ring).map(f32::from);
        dot(d, d)
    };
    let nearest = corners.iter().map(from_ring).fold(f32::MAX, f32::min);
    let last = ANTIGRAVITY_DEG.len() - 2;
    (0..=last)
        .filter_map(|pair| {
            let edge = |i: usize| ANTIGRAVITY_DEG[i].0;
            let from = if pair == 0 { 0. } else { edge(pair) };
            let to = match pair == last {
                true => 360.,
                false => edge(pair + 1) + UNDER_DEG,
            };
            Some(Piece {
                path: clockwise_between(triangles, ring, from + at.turn, to + at.turn)?,
                pair,
                inside: nearest.sqrt() / at.half,
            })
        })
        .collect()
}

fn clockwise_between(
    triangles: &[Corners],
    middle: Point<Pixels>,
    from: f32,
    to: f32,
) -> Option<Path<Pixels>> {
    let side = |deg: f32, sign: f32| {
        let (sin, cos) = deg.to_radians().sin_cos();
        let across = point(-sin * sign, cos * sign);
        move |p: Point<Pixels>| dot((p - middle).map(f32::from), across)
    };
    let (after, before) = (side(from, 1.), side(to, -1.));
    let mut path: Option<Path<Pixels>> = None;
    let straight = point(0., 1.);
    let (mut half, mut part) = (Vec::with_capacity(5), Vec::with_capacity(5));
    for t in triangles {
        kept_side(t, after, &mut half);
        kept_side(&half, before, &mut part);
        for i in 2..part.len() {
            path.get_or_insert_with(|| Path::new(part[0]))
                .push_triangle(
                    (part[0], part[i - 1], part[i]),
                    (straight, straight, straight),
                );
        }
    }
    path
}

fn kept_side(
    shape: &[Point<Pixels>],
    side: impl Fn(Point<Pixels>) -> f32,
    out: &mut Vec<Point<Pixels>>,
) {
    out.clear();
    for (i, &a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        let (of_a, of_b) = (side(a), side(b));
        if of_a >= 0. {
            out.push(a);
        }
        if (of_a >= 0.) != (of_b >= 0.) {
            out.push(a + (b - a) * (of_a / (of_a - of_b)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mark::{BACK_SECS, back_pose, idle_pose, launch_pose, work_end, work_pose};
    use crate::mark_data::BODY;

    type Rgb = [f32; 3];

    fn bytes(hex: u32) -> Rgb {
        [16, 8, 0].map(|by| (hex >> by & 0xFF) as f32)
    }

    fn mixed([a, b]: [u32; 2], share: f32) -> Rgb {
        let (a, b, share) = (bytes(a), bytes(b), share.clamp(0., 1.));
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * share)
    }

    fn drawn_by_gpui(blend: &Blend, seen: Bounds<Pixels>, p: Point<Pixels>) -> Rgb {
        let (angle, [from, to]) = blend.in_gpui(seen);
        let (sin, cos) = (angle % 360. - 90.).to_radians().sin_cos();
        let (w, h) = (f32::from(seen.size.width), f32::from(seen.size.height));
        let unit_way = match w > h {
            true => point(cos, sin * h / w),
            false => point(cos * w / h, sin),
        };
        let along =
            dot((p - seen.center()).map(f32::from), unit_way) / unit_way.x.hypot(unit_way.y);
        let side = if unit_way.x.abs() > unit_way.y.abs() {
            w
        } else {
            h
        };
        mixed(blend.colours, (along / side + 0.5 - from) / (to - from))
    }

    fn apart(a: Rgb, b: Rgb) -> f32 {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f32::max)
    }

    fn body_of(outline: &[[f32; 2]], at: Placed) -> Path<Pixels> {
        let on = |p: &[f32; 2]| at.centre + point(px(p[0] * at.half), px(p[1] * at.half));
        let mut b = gpui::PathBuilder::fill();
        b.move_to(on(&outline[0]));
        outline[1..].iter().for_each(|p| b.line_to(on(p)));
        b.close();
        b.build().unwrap()
    }

    fn placed(lift: f32, turn: f32) -> Placed {
        Placed {
            centre: point(px(310.5), px(142.)),
            half: 14.5,
            lift,
            turn,
        }
    }

    fn holds(path: &Path<Pixels>, p: Point<Pixels>) -> bool {
        let corners: Vec<_> = path.corners().collect();
        let side = |a: Point<Pixels>, b: Point<Pixels>| {
            let [ab, ap] = [b - a, p - a].map(|v| v.map(f32::from));
            ab.x * ap.y - ab.y * ap.x
        };
        corners.as_chunks::<3>().0.iter().any(|&[a, b, c]| {
            let sides = [side(a, b), side(b, c), side(c, a)];
            sides.iter().all(|s| *s >= -1e-3) || sides.iter().all(|s| *s <= 1e-3)
        })
    }

    #[test]
    fn the_pieces_of_a_moving_body_are_the_whole_body() {
        let end = work_end(9.3);
        let every = |secs: f32| (0..(secs * 4.) as usize).map(|i| i as f32 / 4.);
        let poses = (every(9.).map(|t| launch_pose(t, t)))
            .chain(every(4.).map(idle_pose))
            .chain(every(1.6).map(work_pose))
            .chain(every(BACK_SECS).map(|t| back_pose(t, &end)));
        for (i, pose) in poses.enumerate() {
            let at = placed(pose.lift, pose.turn);
            let body = body_of(&pose.body, at);
            let pieces = sweep(&body, at);
            let corners: Vec<_> = body.corners().collect();
            for [a, b, c] in corners.as_chunks::<3>().0.iter().step_by(5) {
                let middle = *a + (*b - *a + (*c - *a)) * (1. / 3.);
                let held = pieces.iter().any(|p| holds(&p.path, middle));
                assert!(held, "pose {i}: a gap at {middle:?}");
            }
        }
    }

    #[test]
    fn a_piece_goes_on_under_the_next_so_no_line_shows_between_them() {
        let at = placed(0., 0.);
        let pieces = sweep(&body_of(&BODY, at), at);
        for two in pieces.windows(2) {
            let deg = ANTIGRAVITY_DEG[two[1].pair].0 + UNDER_DEG / 2.;
            let (sin, cos) = deg.to_radians().sin_cos();
            let p = at.ring() + point(px(cos * 0.64 * at.half), px(sin * 0.64 * at.half));
            assert!(two.iter().all(|piece| holds(&piece.path, p)), "at {deg}");
        }
    }

    #[test]
    fn neighbours_have_one_colour_where_they_meet() {
        for (lift, turn) in [(0., 0.), (-0.05, 40.), (0.06, -170.)] {
            let at = placed(lift, turn);
            let outline = crate::mark::MarkPose::turned(turn, 1.).body;
            let body = body_of(&outline, Placed { lift: 0., ..at });
            let pieces = sweep(&body, Placed { lift: 0., ..at });
            assert_eq!(pieces.len(), ANTIGRAVITY_DEG.len() - 1);
            for two in pieces.windows(2) {
                let deg = ANTIGRAVITY_DEG[two[1].pair].0 + turn;
                let (sin, cos) = deg.to_radians().sin_cos();
                for r in [0.53, 0.64, 0.8, 1.] {
                    let at = Placed { lift: 0., ..at };
                    let p = at.ring() + point(px(cos * r * at.half), px(sin * r * at.half));
                    let [a, b] = [&two[0], &two[1]]
                        .map(|piece| drawn_by_gpui(&piece.blend(at), area_of(&piece.path), p));
                    assert!(apart(a, b) < 3., "at {deg}, {r}: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_bands_follow_the_page_from_top_to_foot_without_a_gap() {
        for scale in [1., 1.5, 2.] {
            let at = placed(0., 0.);
            let area = area_of(&body_of(&BODY, at));
            let bands: Vec<_> = bands(area, at, scale).collect();
            assert_eq!(bands.len(), CODEX.len() - 1);
            for two in bands.windows(2) {
                let seam = two[0].on.bottom();
                assert_eq!(seam, two[1].on.top());
                let row = f32::from(seam) * scale;
                assert!((row - row.round()).abs() < 1e-3);
            }
            assert!(bands[0].on.top() < area.top());
            assert!(bands[4].on.bottom() > area.bottom());
            for band in &bands {
                let seen = area.intersect(&band.on);
                for share in [0.01, 0.5, 0.99] {
                    let y = seen.top() + seen.size.height * share;
                    let on_mark = (f32::from(y - at.centre.y) / at.half - TOP) / (FOOT - TOP);
                    let i = CODEX
                        .iter()
                        .rposition(|s| s.0 <= on_mark)
                        .unwrap_or(0)
                        .min(4);
                    let [(a, from), (b, to)] = [CODEX[i], CODEX[i + 1]];
                    let page = mixed([from, to], (on_mark - a) / (b - a));
                    let ours = drawn_by_gpui(&band.blend, seen, point(seen.center().x, y));
                    assert!(apart(page, ours) < 6., "{on_mark}: {ours:?}, not {page:?}");
                }
            }
        }
    }

    #[test]
    fn a_body_that_is_partly_out_of_sight_keeps_its_colours() {
        let at = placed(0., 0.);
        let pieces = sweep(&body_of(&BODY, at), at);
        for piece in &pieces {
            let area = area_of(&piece.path);
            let mut seen = area;
            seen.size.height *= 0.4;
            let blend = piece.blend(at);
            let p = seen.center();
            assert!(
                apart(
                    drawn_by_gpui(&blend, area, p),
                    drawn_by_gpui(&blend, seen, p)
                ) < 1.
            );
        }
    }
}
