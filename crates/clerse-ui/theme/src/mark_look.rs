//! The mark in the colours of a chat's agent: `LOGO_THEMES` in docs/artifact/versions/v3.

use std::cell::OnceCell;

use gpui::{Hsla, Path, Pixels, Point, Rgba, Window, point, px, rgb};

use crate::components::AgentLook;
use crate::mark_data::RING;
use crate::tokens::*;

const TOP: f32 = (45. - 256.) / 218.;
const FOOT: f32 = (466. - 256.) / 218.;
const CODEX_AT: [f32; 6] = [0., 0.22, 0.42, 0.56, 0.74, 1.];
const ANTIGRAVITY_DEG: [f32; 6] = [149., 165., 180., 202., 222., 258.];
const SLICES_PER_PAIR: usize = 6;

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
}

/// Of one colour: gpui's gradient follows the part in sight. In one draw order no line shows between.
#[derive(Clone, Debug)]
struct Slice {
    path: Path<Pixels>,
    colour: Hsla,
}

#[derive(Clone, Copy, Debug)]
struct Cut {
    through: Point<Pixels>,
    ahead: Point<f32>,
}

impl Cut {
    fn across(at: Placed, y: f32) -> Self {
        let (through, ahead) = (at.at(0., y), point(0., 1.));
        Self { through, ahead }
    }

    fn ray(at: Placed, deg: f32) -> Self {
        let (sin, cos) = (deg + at.turn).to_radians().sin_cos();
        let (through, ahead) = (at.at(RING[0], RING[1]), point(-sin, cos));
        Self { through, ahead }
    }

    fn how_far_ahead(self, p: Point<Pixels>) -> f32 {
        let d = (p - self.through).map(f32::from);
        d.x * self.ahead.x + d.y * self.ahead.y
    }
}

impl BodyFill {
    pub(crate) fn of(look: AgentLook) -> (BodyFill, Hsla) {
        let (body, eye) = match look {
            AgentLook::Codex => (BodyFill::Bands, MARK_CODEX_EYE),
            AgentLook::Antigravity => (BodyFill::Sweep, MARK_ANTIGRAVITY_EYE),
            AgentLook::Claude | AgentLook::Other => (BodyFill::Plain(color(BRICK)), CREAM),
        };
        (body, color(eye))
    }

    pub(crate) fn is_sliced(self) -> bool {
        !matches!(self, BodyFill::Plain(_))
    }

    pub(crate) fn paint(self, body: Path<Pixels>, at: Placed, alpha: f32, window: &mut Window) {
        if let BodyFill::Plain(c) = self {
            window.paint_path(body, c.opacity(alpha));
            return;
        }
        for Slice { path, colour } in self.slices(&body, at) {
            window.paint_path(path, colour.opacity(alpha));
        }
    }

    pub(crate) fn paint_resting(
        self,
        body: impl Fn(f32, Point<Pixels>) -> Option<Path<Pixels>>,
        centre: Point<Pixels>,
        half: f32,
        window: &mut Window,
    ) {
        const CUT_AT: f32 = 64.;
        thread_local! {
            static BANDS: OnceCell<Vec<Slice>> = const { OnceCell::new() };
            static SWEEP: OnceCell<Vec<Slice>> = const { OnceCell::new() };
        }
        let kept = match self {
            BodyFill::Plain(c) => {
                if let Some(path) = body(half, centre) {
                    window.paint_path(path, c);
                }
                return;
            }
            BodyFill::Bands => &BANDS,
            BodyFill::Sweep => &SWEEP,
        };
        let slice = || {
            let at = Placed {
                centre: Point::default(),
                half: CUT_AT,
                lift: 0.,
                turn: 0.,
            };
            body(at.half, at.centre).map_or(vec![], |path| self.slices(&path, at))
        };
        kept.with(|kept| {
            for Slice { path, colour } in kept.get_or_init(slice) {
                window.paint_path(path.resized(half / CUT_AT).moved(centre), *colour);
            }
        });
    }

    fn slices(self, body: &Path<Pixels>, at: Placed) -> Vec<Slice> {
        let stop = |stops: [f32; 6], i: usize| {
            let (pair, share) = (i / SLICES_PER_PAIR, share_of_pair(i));
            stops[pair] + (stops[pair + 1] - stops[pair]) * share
        };
        let last = (CODEX_AT.len() - 1) * SLICES_PER_PAIR;
        let (colours, opening, inner): (_, _, Vec<Cut>) = match self {
            BodyFill::Plain(_) => return vec![],
            BodyFill::Bands => {
                let y = |i| TOP + (FOOT - TOP) * stop(CODEX_AT, i);
                let cuts = (1..last).map(|i| Cut::across(at, y(i)));
                (MARK_CODEX, None, cuts.collect())
            }
            BodyFill::Sweep => {
                let cuts = (1..last).map(|i| Cut::ray(at, stop(ANTIGRAVITY_DEG, i)));
                (MARK_ANTIGRAVITY, Some(Cut::ray(at, 0.)), cuts.collect())
            }
        };
        let mut cuts = vec![opening];
        cuts.extend(inner.into_iter().map(Some));
        cuts.push(opening);
        let corners: Vec<_> = body.corners().collect();
        let triangles = corners.as_chunks::<3>().0;
        let slice = |(i, ends): (usize, &[Option<Cut>])| {
            let path = between(triangles, ends[0], ends[1])?;
            let pair = i / SLICES_PER_PAIR;
            let share = share_of_pair(i) + 0.5 / SLICES_PER_PAIR as f32;
            let colour = mixed(colours[pair], colours[pair + 1], share);
            Some(Slice { path, colour })
        };
        cuts.windows(2).enumerate().filter_map(slice).collect()
    }
}

fn share_of_pair(slice: usize) -> f32 {
    (slice % SLICES_PER_PAIR) as f32 / SLICES_PER_PAIR as f32
}

fn mixed(from: u32, to: u32, share: f32) -> Hsla {
    let (a, b) = (rgb(from), rgb(to));
    let mix = |a: f32, b: f32| a + (b - a) * share;
    Hsla::from(Rgba {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: 1.,
    })
}

fn between(triangles: &[Corners], from: Option<Cut>, to: Option<Cut>) -> Option<Path<Pixels>> {
    let after = |p| from.map_or(1., |cut| cut.how_far_ahead(p));
    let before = |p| to.map_or(1., |cut| -cut.how_far_ahead(p));
    let mut path: Option<Path<Pixels>> = None;
    let straight = point(0., 1.);
    let (mut half, mut part) = (Vec::with_capacity(5), Vec::with_capacity(5));
    for t in triangles {
        if t.iter().all(|p| after(*p) <= 0.) || t.iter().all(|p| before(*p) <= 0.) {
            continue;
        }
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
            let (from, to) = if (a.x, a.y) <= (b.x, b.y) {
                (a, b)
            } else {
                (b, a)
            };
            let (of_from, of_to) = (side(from), side(to));
            out.push(from + (to - from) * (of_from / (of_from - of_to)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mark::{
        BACK_SECS, MarkPose, back_pose, idle_pose, launch_pose, work_end, work_pose,
    };
    use gpui::PathBuilder;

    const SLICED: [BodyFill; 2] = [BodyFill::Bands, BodyFill::Sweep];

    fn placed(pose: &MarkPose) -> Placed {
        Placed {
            centre: point(px(310.5), px(142.)),
            half: 14.5,
            lift: pose.lift,
            turn: pose.turn,
        }
    }

    fn body_of(pose: &MarkPose, at: Placed) -> Path<Pixels> {
        let on = |p: &[f32; 2]| at.centre + point(px(p[0] * at.half), px(p[1] * at.half));
        let mut b = PathBuilder::fill();
        b.move_to(on(&pose.body[0]));
        pose.body[1..].iter().for_each(|p| b.line_to(on(p)));
        b.close();
        b.build().unwrap()
    }

    fn size(path: &Path<Pixels>) -> f32 {
        let twice = |&[a, b, c]: &Corners| {
            let [ab, ac] = [b - a, c - a].map(|v| v.map(f32::from));
            (ab.x * ac.y - ab.y * ac.x).abs()
        };
        let corners: Vec<_> = path.corners().collect();
        corners.as_chunks().0.iter().map(twice).sum::<f32>() / 2.
    }

    fn middles(path: &Path<Pixels>) -> Vec<Point<Pixels>> {
        let corners: Vec<_> = path.corners().collect();
        let middle = |[a, b, c]: &Corners| *a + (*b - *a + (*c - *a)) * (1. / 3.);
        corners.as_chunks().0.iter().map(middle).collect()
    }

    #[test]
    fn the_slices_of_a_moving_body_are_the_body_once() {
        let end = work_end(9.3);
        let every = |secs: f32| (0..(secs * 4.) as usize).map(|i| i as f32 / 4.);
        let poses = (every(9.).map(|t| launch_pose(t, t)))
            .chain(every(4.).map(idle_pose))
            .chain(every(1.6).map(work_pose))
            .chain(every(BACK_SECS).map(|t| back_pose(t, &end)));
        for (i, pose) in poses.enumerate() {
            let at = placed(&pose);
            let body = body_of(&pose, at);
            for fill in SLICED {
                let cut: f32 = fill.slices(&body, at).iter().map(|s| size(&s.path)).sum();
                let whole = size(&body);
                assert!(
                    (whole - cut).abs() < 0.05,
                    "{i} {fill:?}: {cut}, not {whole}"
                );
            }
        }
    }

    #[test]
    fn a_turned_body_takes_its_sweep_along_and_keeps_the_bands_level() {
        for turn in [0., 40., -170.] {
            let pose = MarkPose::turned(turn, 1.);
            let at = placed(&pose);
            let body = body_of(&pose, at);
            for (i, s) in BodyFill::Sweep.slices(&body, at).iter().enumerate() {
                let from = |i: usize| match i {
                    0 => 0.,
                    30 => 360.,
                    i => {
                        let (pair, share) = (i / 6, (i % 6) as f32 / 6.);
                        let [a, b] = [ANTIGRAVITY_DEG[pair], ANTIGRAVITY_DEG[pair + 1]];
                        a + (b - a) * share
                    }
                };
                for p in middles(&s.path) {
                    let d = (p - at.at(RING[0], RING[1])).map(f32::from);
                    let deg = (d.y.atan2(d.x).to_degrees() - turn).rem_euclid(360.);
                    let on = from(i) - 0.1..from(i + 1) + 0.1;
                    assert!(on.contains(&deg), "{turn}, slice {i}: {deg}");
                }
            }
            let mut foot = f32::MIN;
            for s in BodyFill::Bands.slices(&body, at) {
                let ys: Vec<_> = middles(&s.path).iter().map(|p| f32::from(p.y)).collect();
                assert!(ys.iter().all(|y| *y > foot), "{turn}");
                foot = ys.into_iter().fold(foot, f32::max);
            }
        }
    }

    #[test]
    fn the_colours_go_from_the_first_of_the_page_to_its_last_in_small_steps() {
        let pose = MarkPose::turned(0., 1.);
        let at = placed(&pose);
        for (fill, ends) in SLICED.into_iter().zip([MARK_CODEX, MARK_ANTIGRAVITY]) {
            let slices = fill.slices(&body_of(&pose, at), at);
            assert_eq!(slices.len(), 5 * SLICES_PER_PAIR);
            let apart = |a: Hsla, b: Hsla| {
                let (a, b) = (a.to_rgb(), b.to_rgb());
                let by = [a.r - b.r, a.g - b.g, a.b - b.b];
                by.into_iter().fold(0f32, |most, d| most.max(d.abs())) * 255.
            };
            let mut all = vec![color(ends[0])];
            all.extend(slices.iter().map(|s| s.colour));
            all.push(color(ends[5]));
            for two in all.windows(2) {
                assert!(apart(two[0], two[1]) < 18., "{fill:?}: {two:?}");
            }
        }
    }
}
