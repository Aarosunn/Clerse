//! The mark in the colours of a chat's agent: `LOGO_THEMES` in docs/artifact/versions/v3.

use std::cell::OnceCell;

use gpui::{Hsla, Path, Pixels, Point, Rgba, Triangles, point, px, rgb};

use crate::components::AgentLook;
use crate::mark::{CUT_AT, Carried, Pt, body};
use crate::mark_data::BODY;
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
    Sliced(Sliced),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Sliced {
    Bands,
    Sweep,
}

impl BodyFill {
    pub(crate) fn of(look: AgentLook) -> (BodyFill, Hsla) {
        let (body, eye) = match look {
            AgentLook::Codex => (BodyFill::Sliced(Sliced::Bands), MARK_CODEX_EYE),
            AgentLook::Antigravity => (BodyFill::Sliced(Sliced::Sweep), MARK_ANTIGRAVITY_EYE),
            AgentLook::Claude | AgentLook::Other => (BodyFill::Plain(color(BRICK)), CREAM),
        };
        (body, color(eye))
    }
}

/// Of one colour: gpui's gradient follows the part in sight. In one draw order no line shows between.
#[derive(Clone, Debug)]
pub(crate) struct Slice {
    path: Path<Pixels>,
    colour: Hsla,
}

impl Slice {
    pub(crate) fn placed(&self, centre: Point<Pixels>, half: f32) -> (Path<Pixels>, Hsla) {
        let path = self.path.resized(half / CUT_AT).moved(centre);
        (path, self.colour)
    }
}

#[derive(Default)]
pub(crate) struct LastSliced {
    of: Option<(Sliced, Vec<Pt>, Carried)>,
    slices: Vec<Slice>,
}

impl LastSliced {
    pub(crate) fn slices(
        &mut self,
        look: Sliced,
        outline: &[Pt],
        colours: Carried,
        cut: &mut Option<Triangles>,
    ) -> &[Slice] {
        let same =
            |(l, o, c): &(Sliced, Vec<Pt>, Carried)| (*l, &o[..], *c) == (look, outline, colours);
        if !self.of.as_ref().is_some_and(same) {
            let path = body(outline, CUT_AT, Point::default(), cut);
            self.slices = path.map_or(vec![], |path| look.slices(&path, colours));
            self.of = Some((look, outline.to_vec(), colours));
        }
        &self.slices
    }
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

fn at([x, y]: Pt) -> Point<Pixels> {
    point(px(x * CUT_AT), px(y * CUT_AT))
}

impl Sliced {
    pub(crate) fn resting<R>(self, paint: impl FnOnce(&[Slice]) -> R) -> R {
        thread_local! {
            static BANDS: OnceCell<Vec<Slice>> = const { OnceCell::new() };
            static SWEEP: OnceCell<Vec<Slice>> = const { OnceCell::new() };
        }
        let slice = || {
            let path = body(&BODY, CUT_AT, Point::default(), &mut None);
            path.map_or(vec![], |path| {
                self.slices(&path, Carried::round_the_ring(0., 0.))
            })
        };
        let kept = match self {
            Sliced::Bands => &BANDS,
            Sliced::Sweep => &SWEEP,
        };
        kept.with(|kept| paint(kept.get_or_init(slice)))
    }

    fn place_of(self, p: Point<Pixels>, Carried { turn, lift, ring }: Carried) -> f32 {
        match self {
            Sliced::Bands => f32::from(p.y) / CUT_AT - lift,
            Sliced::Sweep => {
                let d = (p - at(ring)).map(f32::from);
                (d.y.atan2(d.x).to_degrees() - turn).rem_euclid(360.)
            }
        }
    }

    fn cut(self, place: f32, Carried { turn, lift, ring }: Carried) -> Cut {
        match self {
            Sliced::Bands => Cut {
                through: at([0., place + lift]),
                ahead: point(0., 1.),
            },
            Sliced::Sweep => {
                let (sin, cos) = (place + turn).to_radians().sin_cos();
                Cut {
                    through: at(ring),
                    ahead: point(-sin, cos),
                }
            }
        }
    }

    fn slices(self, body: &Path<Pixels>, carried: Carried) -> Vec<Slice> {
        let (stops, colours, opening) = match self {
            Sliced::Bands => (CODEX_AT.map(|s| TOP + (FOOT - TOP) * s), MARK_CODEX, None),
            Sliced::Sweep => {
                let opening = Some(self.cut(0., carried));
                (ANTIGRAVITY_DEG, MARK_ANTIGRAVITY, opening)
            }
        };
        let inner: [f32; SLICES - 1] = std::array::from_fn(|i| stop(stops, i + 1));
        let cuts: [Option<Cut>; SLICES + 1] = std::array::from_fn(|i| match i {
            0 | SLICES => opening,
            i => Some(self.cut(inner[i - 1], carried)),
        });
        let slice_of = |p| {
            let of_p = self.place_of(p, carried);
            inner.partition_point(|place| *place <= of_p)
        };

        let mut paths = [const { None }; SLICES];
        let corners: Vec<_> = body.corners().collect();
        let (mut half, mut part) = (Vec::with_capacity(5), Vec::with_capacity(5));
        for t in corners.as_chunks::<3>().0 {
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
    type Corners = [Point<Pixels>; 3];

    const LOOKS: [Sliced; 2] = [Sliced::Bands, Sliced::Sweep];

    fn body_of(pose: &MarkPose) -> Path<Pixels> {
        body(&pose.body, CUT_AT, Point::default(), &mut None).unwrap()
    }

    fn size<'a>(paths: impl IntoIterator<Item = &'a Path<Pixels>>) -> f32 {
        let twice = |&[a, b, c]: &Corners| {
            let [ab, ac] = [b - a, c - a].map(|v| v.map(f32::from));
            (ab.x * ac.y - ab.y * ac.x).abs()
        };
        let of = |path: &Path<Pixels>| {
            let corners: Vec<_> = path.corners().collect();
            corners.as_chunks().0.iter().map(twice).sum::<f32>() / 2.
        };
        paths.into_iter().map(of).sum()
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
            let body = body_of(&pose);
            let whole = size([&body]);
            for look in LOOKS {
                let slices = look.slices(&body, pose.colours);
                let cut = size(slices.iter().map(|s| &s.path));
                assert!((whole - cut).abs() < 1., "{i} {look:?}: {cut}, not {whole}");
            }
        }
    }

    fn strays(pose: &MarkPose) -> Vec<[f32; 2]> {
        let rest = Carried::round_the_ring(0., 0.);
        let Carried { turn, ring, .. } = pose.colours;
        let (sin, cos) = (-turn).to_radians().sin_cos();
        let level = |[x, y]: Pt| {
            let (x, y) = (x - ring[0], y - ring[1]);
            [ring[0] + x * cos - y * sin, ring[1] + x * sin + y * cos]
        };
        let still = MarkPose::turned(0., 1.);
        let points = pose.body.iter().zip(&still.body);
        let stray = |(is, was): (&Pt, &Pt)| {
            let sweep = |p: &Pt, c| Sliced::Sweep.place_of(at(*p), c);
            let bands = |p: Pt, c| Sliced::Bands.place_of(at(p), c);
            [
                (sweep(is, pose.colours) - sweep(was, rest)).abs(),
                (bands(level(*is), pose.colours) - bands(*was, rest)).abs(),
            ]
        };
        points.map(stray).collect()
    }

    #[test]
    fn a_body_that_moves_takes_its_colours_along() {
        let near = |pose: &MarkPose, y_too: bool| {
            let near = |[deg, y]: &[f32; 2]| *deg < 0.05 && (!y_too || *y < 1e-3);
            strays(pose).iter().all(near)
        };
        for t in [0., 0.4, 1.1] {
            assert!(near(&idle_pose(t), false), "idle {t}");
        }
        for t in [0.3, 0.8, 1., 1.25] {
            assert!(near(&work_pose(t), true), "work {t}");
        }
        let end = work_end(9.3);
        let coming = [0.5, 0.8, 1.2, 1.9].map(|t| back_pose(t, &end));
        let going = [1.35, 1.45, 1.55].map(work_pose);
        let launch = [0.3, 0.6, 1.].map(|t| launch_pose(t, t));
        for (i, pose) in coming.iter().chain(&going).chain(&launch).enumerate() {
            let sweep = |p: &Pt| Sliced::Sweep.place_of(at(*p), pose.colours);
            let strays = strays(pose);
            let (with_it, eaten): (Vec<_>, Vec<_>) =
                (strays.iter().zip(&pose.body)).partition(|([deg, _], _)| *deg < 0.05);
            assert!(with_it.len() > 20, "pose {i}: {}", with_it.len());
            let mut tips: Vec<_> = eaten.iter().map(|(_, p)| sweep(p)).collect();
            tips.sort_by(f32::total_cmp);
            tips.dedup_by(|a, b| (*a - *b).abs() < 0.05);
            assert!(tips.len() <= 2, "pose {i}: the rest is at a tip: {tips:?}");
        }
    }

    #[test]
    fn a_slice_holds_what_is_between_its_cuts() {
        let pose = idle_pose(0.4);
        for look in LOOKS {
            let mut from = f32::MIN;
            for s in look.slices(&body_of(&pose), pose.colours) {
                let places: Vec<_> = (middles(&s.path).into_iter())
                    .map(|p| look.place_of(p, pose.colours))
                    .collect();
                assert!(places.iter().all(|place| *place > from - 1e-3), "{look:?}");
                from = places.into_iter().fold(from, f32::max);
            }
        }
    }

    #[test]
    fn a_body_that_rests_is_not_sliced_again() {
        for look in LOOKS {
            let first = look.resting(<[Slice]>::as_ptr);
            assert_eq!(look.resting(<[Slice]>::as_ptr), first);

            let (mut last, mut cut) = (LastSliced::default(), None);
            let mut slices = |pose: &MarkPose| {
                let of = last.slices(look, &pose.body, pose.colours, &mut cut);
                let first = of[0].path.corners().next().unwrap();
                (of.as_ptr(), of.len(), first)
            };
            let (parked, moved) = (idle_pose(2.), idle_pose(2.3));
            let was = slices(&parked);
            assert_eq!(slices(&parked), was);
            assert_ne!(slices(&moved).2, was.2, "{look:?}");
        }
    }

    #[test]
    fn a_slice_is_placed_in_every_size() {
        let whole = size([&body_of(&MarkPose::turned(0., 1.))]);
        for look in LOOKS {
            for half in [5.5, 14., 90.] {
                let centre = point(px(310.), px(42.));
                let placed = look.resting(|s| {
                    let paths = s.iter().map(|s| s.placed(centre, half).0);
                    paths.collect::<Vec<_>>()
                });
                let grown = size(&placed) / (half / CUT_AT).powi(2);
                assert!((grown / whole - 1.).abs() < 1e-3, "{look:?}, {half}");
                let near = |p: Point<Pixels>| (p - centre).magnitude() < f64::from(half) * 1.5;
                assert!(placed.iter().flat_map(Path::corners).all(near));
            }
        }
    }

    #[test]
    fn the_colours_go_from_the_first_of_the_page_to_its_last_in_small_steps() {
        for (look, ends) in [
            (AgentLook::Codex, MARK_CODEX),
            (AgentLook::Antigravity, MARK_ANTIGRAVITY),
        ] {
            let (BodyFill::Sliced(sliced), _) = BodyFill::of(look) else {
                panic!("{look:?} has one colour")
            };
            let mut all = vec![color(ends[0])];
            sliced.resting(|slices| {
                assert_eq!(slices.len(), 5 * PER_PAIR);
                all.extend(slices.iter().map(|s| s.colour));
            });
            all.push(color(ends[5]));
            let apart = |a: Hsla, b: Hsla| {
                let (a, b) = (a.to_rgb(), b.to_rgb());
                let by = [a.r - b.r, a.g - b.g, a.b - b.b];
                by.into_iter().fold(0f32, |most, d| most.max(d.abs())) * 255.
            };
            for two in all.windows(2) {
                assert!(apart(two[0], two[1]) < 18., "{look:?}: {two:?}");
            }
        }
    }
}
