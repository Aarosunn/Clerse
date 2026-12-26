//! The mark in the colours of a chat's agent: `LOGO_THEMES` in docs/artifact/versions/v3.

use std::cell::OnceCell;

use gpui::{Hsla, Path, Pixels, Point, Rgba, Window, point, px, rgb};

use crate::components::AgentLook;
use crate::mark::{Carried, Pt};
use crate::tokens::*;

const TOP: f32 = (45. - 256.) / 218.;
const FOOT: f32 = (466. - 256.) / 218.;
const CODEX_AT: [f32; 6] = [0., 0.22, 0.42, 0.56, 0.74, 1.];
const ANTIGRAVITY_DEG: [f32; 6] = [149., 165., 180., 202., 222., 258.];
const PER_PAIR: usize = 6;
const SLICES: usize = 5 * PER_PAIR;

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
    pub(crate) colours: Carried,
}

impl Placed {
    fn at(self, [x, y]: Pt) -> Point<Pixels> {
        self.centre + point(px(x * self.half), px(y * self.half))
    }

    fn from(self, p: Point<Pixels>, middle: Pt) -> Point<f32> {
        (p - self.at(middle)).map(|v| f32::from(v) / self.half)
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
        if let BodyFill::Plain(c) = self {
            if let Some(path) = body(half, centre) {
                window.paint_path(path, c);
            }
            return;
        }
        for Slice { path, colour } in self.resting(body, centre, half) {
            window.paint_path(path, colour);
        }
    }

    fn resting(
        self,
        body: impl Fn(f32, Point<Pixels>) -> Option<Path<Pixels>>,
        centre: Point<Pixels>,
        half: f32,
    ) -> Vec<Slice> {
        const CUT_AT: f32 = 64.;
        thread_local! {
            static BANDS: OnceCell<Vec<Slice>> = const { OnceCell::new() };
            static SWEEP: OnceCell<Vec<Slice>> = const { OnceCell::new() };
        }
        let slice = || {
            let at = Placed {
                centre: Point::default(),
                half: CUT_AT,
                colours: Carried::round_the_ring(0., 0.),
            };
            body(at.half, at.centre).map_or(vec![], |path| self.slices(&path, at))
        };
        let place = |s: &Slice| Slice {
            path: s.path.resized(half / CUT_AT).moved(centre),
            ..*s
        };
        let kept = if self == BodyFill::Bands {
            &BANDS
        } else {
            &SWEEP
        };
        kept.with(|kept| kept.get_or_init(slice).iter().map(place).collect())
    }

    fn place_of(self, p: Point<Pixels>, at: Placed) -> f32 {
        let Carried { turn, lift, ring } = at.colours;
        if self == BodyFill::Bands {
            return at.from(p, [0., lift]).y;
        }
        let d = at.from(p, ring);
        (d.y.atan2(d.x).to_degrees() - turn).rem_euclid(360.)
    }

    fn cut(self, at: Placed, place: f32) -> Cut {
        let Carried { turn, lift, ring } = at.colours;
        let (sin, cos) = (place + turn).to_radians().sin_cos();
        let (through, ahead) = match self {
            BodyFill::Bands => ([0., place + lift], point(0., 1.)),
            _ => (ring, point(-sin, cos)),
        };
        Cut {
            through: at.at(through),
            ahead,
        }
    }

    fn slices(self, body: &Path<Pixels>, at: Placed) -> Vec<Slice> {
        let (stops, colours, opening) = match self {
            BodyFill::Plain(_) => return vec![],
            BodyFill::Bands => (CODEX_AT.map(|s| TOP + (FOOT - TOP) * s), MARK_CODEX, None),
            BodyFill::Sweep => {
                let opening = Some(self.cut(at, 0.));
                (ANTIGRAVITY_DEG, MARK_ANTIGRAVITY, opening)
            }
        };
        let inner: Vec<f32> = (1..SLICES).map(|i| stop(stops, i)).collect();
        let mut cuts = vec![opening];
        cuts.extend(inner.iter().map(|place| Some(self.cut(at, *place))));
        cuts.push(opening);

        let mut paths = vec![None; SLICES];
        let corners: Vec<_> = body.corners().collect();
        let (mut half, mut part) = (Vec::with_capacity(5), Vec::with_capacity(5));
        for t in corners.as_chunks::<3>().0 {
            let slice_of = |p| inner.partition_point(|place| *place <= self.place_of(p, at));
            let [a, b, c] = t.map(slice_of);
            let (first, last) = (a.min(b).min(c), a.max(b).max(c));
            if first == last {
                push(&mut paths[first], t);
                continue;
            }
            for i in first..=last {
                kept_side(t, |p| cuts[i].map_or(1., |c| c.how_far_ahead(p)), &mut half);
                let before = |p| cuts[i + 1].map_or(1., |c| -c.how_far_ahead(p));
                kept_side(&half, before, &mut part);
                push(&mut paths[i], &part);
            }
        }
        let slice = |(i, path): (usize, Option<Path<Pixels>>)| {
            let (pair, share) = (i / PER_PAIR, share_of_pair(i) + 0.5 / PER_PAIR as f32);
            let colour = mixed(colours[pair], colours[pair + 1], share);
            Some(Slice {
                path: path?,
                colour,
            })
        };
        paths.into_iter().enumerate().filter_map(slice).collect()
    }
}

fn stop(stops: [f32; 6], slice: usize) -> f32 {
    let pair = slice / PER_PAIR;
    stops[pair] + (stops[pair + 1] - stops[pair]) * share_of_pair(slice)
}

fn push(path: &mut Option<Path<Pixels>>, shape: &[Point<Pixels>]) {
    let straight = point(0., 1.);
    for i in 2..shape.len() {
        path.get_or_insert_with(|| Path::new(shape[0]))
            .push_triangle(
                (shape[0], shape[i - 1], shape[i]),
                (straight, straight, straight),
            );
    }
}

fn share_of_pair(slice: usize) -> f32 {
    (slice % PER_PAIR) as f32 / PER_PAIR as f32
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

    type Corners = [Point<Pixels>; 3];

    const SLICED: [BodyFill; 2] = [BodyFill::Bands, BodyFill::Sweep];

    fn placed(pose: &MarkPose) -> Placed {
        Placed {
            centre: point(px(310.5), px(142.)),
            half: 14.5,
            colours: pose.colours,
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
    fn a_body_that_moves_takes_its_colours_along() {
        let still = MarkPose::turned(0., 1.);
        let mut lifted = still.clone();
        lifted.body.iter_mut().for_each(|p| p[1] -= 0.3);
        lifted.colours = Carried::round_the_ring(0., -0.3);
        let turned = [40., -170.].map(|deg| (BodyFill::Sweep, MarkPose::turned(deg, 1.)));
        let hovering = [0., 0.4, 1.1].map(|t| (BodyFill::Sweep, idle_pose(t)));
        let up = SLICED.map(|fill| (fill, lifted.clone()));
        for (fill, pose) in turned.into_iter().chain(hovering).chain(up) {
            let (was, is) = (placed(&still), placed(&pose));
            for (p, moved) in still.body.iter().zip(&pose.body) {
                let place = |at: Placed, p: &Pt| fill.place_of(at.at(*p), at);
                let (before, now) = (place(was, p), place(is, moved));
                let near = if fill == BodyFill::Sweep { 2. } else { 1e-3 };
                assert!((before - now).abs() < near, "{fill:?} {before} {now}");
            }
        }
    }

    #[test]
    fn a_slice_holds_what_is_between_its_cuts() {
        let pose = idle_pose(0.4);
        let at = placed(&pose);
        for fill in SLICED {
            let mut from = f32::MIN;
            for s in fill.slices(&body_of(&pose, at), at) {
                let places: Vec<_> = (middles(&s.path).into_iter())
                    .map(|p| fill.place_of(p, at))
                    .collect();
                assert!(places.iter().all(|place| *place > from - 1e-3), "{fill:?}");
                from = places.into_iter().fold(from, f32::max);
            }
        }
    }

    #[test]
    fn a_resting_body_is_sliced_once_for_all_sizes() {
        let pose = MarkPose::turned(0., 1.);
        for fill in SLICED {
            let cut = std::cell::Cell::new(0);
            let body = |half, centre| {
                cut.set(cut.get() + 1);
                let at = Placed {
                    half,
                    centre,
                    ..placed(&pose)
                };
                Some(body_of(&pose, at))
            };
            for half in [5.5, 14., 90.] {
                let slices = fill.resting(body, point(px(310.), px(42.)), half);
                let all: f32 = slices.iter().map(|s| size(&s.path)).sum();
                let whole = size(&body_of(
                    &pose,
                    Placed {
                        half,
                        ..placed(&pose)
                    },
                ));
                assert!((all / whole - 1.).abs() < 1e-3, "{fill:?}, {half}");
            }
            assert_eq!(cut.get(), 1, "{fill:?}");
        }
    }

    #[test]
    fn the_colours_go_from_the_first_of_the_page_to_its_last_in_small_steps() {
        let pose = MarkPose::turned(0., 1.);
        let at = placed(&pose);
        for (fill, ends) in SLICED.into_iter().zip([MARK_CODEX, MARK_ANTIGRAVITY]) {
            let slices = fill.slices(&body_of(&pose, at), at);
            assert_eq!(slices.len(), 5 * PER_PAIR);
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
