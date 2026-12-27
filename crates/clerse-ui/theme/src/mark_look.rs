//! The mark in the colours of a chat's agent: `LOGO_THEMES` in docs/artifact/versions/v3.

use std::cell::OnceCell;

use gpui::{FillOptions, Hsla, Path, PathBuilder, PathStyle, Pixels, Point, Rgba, point, px, rgb};

use crate::components::AgentLook;
use crate::mark::{CUT_AT, Carried, Pt};
use crate::mark_data::BODY;
use crate::tokens::*;

const ANTIGRAVITY_DEG: [f32; 6] = [150., 166., 184., 204., 228., 255.];
const PER_PAIR: usize = 6;
const SLICES: usize = 5 * PER_PAIR;
const FINE: FillOptions = FillOptions::DEFAULT.with_tolerance(0.01);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BodyFill {
    Plain(Hsla),
    Sweep,
}

impl BodyFill {
    pub(crate) fn of(look: AgentLook) -> (BodyFill, Hsla) {
        match look {
            AgentLook::Antigravity => (BodyFill::Sweep, color(MARK_ANTIGRAVITY_EYE)),
            AgentLook::Codex => (BodyFill::Plain(color(look.colour())), color(MARK_CODEX_EYE)),
            AgentLook::Claude | AgentLook::Other => {
                (BodyFill::Plain(color(look.colour())), color(CREAM))
            }
        }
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
    of: Option<(Vec<Pt>, Carried)>,
    slices: Vec<Slice>,
}

impl LastSliced {
    pub(crate) fn slices(&mut self, outline: &[Pt], colours: Carried) -> &[Slice] {
        let same = |(o, c): &(Vec<Pt>, Carried)| (&o[..], *c) == (outline, colours);
        if !self.of.as_ref().is_some_and(same) {
            self.slices = slices(outline, colours);
            self.of = Some((outline.to_vec(), colours));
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

pub(crate) fn resting<R>(paint: impl FnOnce(&[Slice]) -> R) -> R {
    thread_local! {
        static KEPT: OnceCell<Vec<Slice>> = const { OnceCell::new() };
    }
    let slice = || slices(&BODY, Carried::round_the_ring(0., 0.));
    KEPT.with(|kept| paint(kept.get_or_init(slice)))
}

fn cut(deg: f32, Carried { turn, ring }: Carried) -> Cut {
    let (sin, cos) = (deg + turn).to_radians().sin_cos();
    Cut {
        through: at(ring),
        ahead: point(-sin, cos),
    }
}

fn slices(outline: &[Pt], carried: Carried) -> Vec<Slice> {
    let cuts: [Cut; SLICES + 1] = std::array::from_fn(|i| match i {
        0 | SLICES => cut(0., carried),
        i => cut(stop(ANTIGRAVITY_DEG, i), carried),
    });
    let outline: Vec<_> = outline.iter().copied().map(at).collect();
    let (mut half, mut part) = (vec![], vec![]);
    let slice = |i: usize| {
        kept_side(&outline, |p| cuts[i].how_far_ahead(p), &mut half);
        kept_side(&half, |p| -cuts[i + 1].how_far_ahead(p), &mut part);
        if part.is_empty() {
            return None;
        }
        let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FINE));
        path.add_polygon(&part, true);
        let (pair, share) = (i / PER_PAIR, share_of_pair(i) + 0.5 / PER_PAIR as f32);
        Some(Slice {
            path: path.build().ok()?,
            colour: mixed(MARK_ANTIGRAVITY[pair], MARK_ANTIGRAVITY[pair + 1], share),
        })
    };
    (0..SLICES).filter_map(slice).collect()
}

fn stop(stops: [f32; 6], slice: usize) -> f32 {
    let pair = slice / PER_PAIR;
    stops[pair] + (stops[pair + 1] - stops[pair]) * share_of_pair(slice)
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
    let Some(&last) = shape.last() else {
        return;
    };
    let (mut a, mut of_a) = (last, side(last));
    for &b in shape {
        let of_b = side(b);
        if (of_a >= 0.) != (of_b >= 0.) {
            let (from, to) = if (a.x, a.y) <= (b.x, b.y) {
                (a, b)
            } else {
                (b, a)
            };
            let (of_from, of_to) = (side(from), side(to));
            out.push(from + (to - from) * (of_from / (of_from - of_to)));
        }
        if of_b >= 0. {
            out.push(b);
        }
        (a, of_a) = (b, of_b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mark::{
        BACK_SECS, MarkPose, back_pose, body, idle_pose, launch_pose, work_end, work_pose,
    };
    type Corners = [Point<Pixels>; 3];

    fn degrees_of(p: Point<Pixels>, Carried { turn, ring }: Carried) -> f32 {
        let d = (p - at(ring)).map(f32::from);
        (d.y.atan2(d.x).to_degrees() - turn).rem_euclid(360.)
    }

    fn body_of(pose: &MarkPose) -> Path<Pixels> {
        body(&pose.body, CUT_AT, Point::default(), &mut None).unwrap()
    }

    fn twice(&[a, b, c]: &Corners) -> f32 {
        let [ab, ac] = [b - a, c - a].map(|v| v.map(f32::from));
        (ab.x * ac.y - ab.y * ac.x).abs()
    }

    fn apart(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (a.to_rgb(), b.to_rgb());
        let by = [a.r - b.r, a.g - b.g, a.b - b.b];
        by.into_iter().fold(0f32, |most, d| most.max(d.abs())) * 255.
    }

    fn size<'a>(paths: impl IntoIterator<Item = &'a Path<Pixels>>) -> f32 {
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
            let slices = slices(&pose.body, pose.colours);
            let cut = size(slices.iter().map(|s| &s.path));
            assert!((whole - cut).abs() < 1., "{i}: {cut}, not {whole}");
        }
    }

    fn strays(pose: &MarkPose) -> Vec<f32> {
        let rest = Carried::round_the_ring(0., 0.);
        let still = MarkPose::turned(0., 1.);
        let points = pose.body.iter().zip(&still.body);
        let stray =
            |(is, was): (&Pt, &Pt)| degrees_of(at(*is), pose.colours) - degrees_of(at(*was), rest);
        points.map(|two| stray(two).abs()).collect()
    }

    #[test]
    fn a_body_that_moves_takes_its_colours_along() {
        let near = |pose: &MarkPose| strays(pose).iter().all(|deg| *deg < 0.05);
        assert!(near(&MarkPose::turned(40., 0.8)));
        for t in [0., 0.4, 1.1] {
            assert!(near(&idle_pose(t)), "idle {t}");
        }
        for t in [0.3, 0.8, 1., 1.25] {
            assert!(near(&work_pose(t)), "work {t}");
        }
        let end = work_end(9.3);
        let coming = [0.5, 0.8, 1.2, 1.9].map(|t| back_pose(t, &end));
        let going = [1.35, 1.45, 1.55].map(work_pose);
        let launch = [0.3, 0.6, 1.].map(|t| launch_pose(t, t));
        for (i, pose) in coming.iter().chain(&going).chain(&launch).enumerate() {
            let sweep = |p: &Pt| degrees_of(at(*p), pose.colours);
            let strays = strays(pose);
            let (with_it, eaten): (Vec<_>, Vec<_>) =
                (strays.iter().zip(&pose.body)).partition(|(deg, _)| **deg < 0.05);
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
        let mut from = f32::MIN;
        for s in slices(&pose.body, pose.colours) {
            let places: Vec<_> = (middles(&s.path).into_iter())
                .map(|p| degrees_of(p, pose.colours))
                .collect();
            assert!(places.iter().all(|place| *place > from - 1e-3));
            from = places.into_iter().fold(from, f32::max);
        }
    }

    #[test]
    fn a_body_that_rests_is_not_sliced_again() {
        let first = resting(<[Slice]>::as_ptr);
        assert_eq!(resting(<[Slice]>::as_ptr), first);

        let mut last = LastSliced::default();
        let mut slices = |pose: &MarkPose| {
            let of = last.slices(&pose.body, pose.colours);
            let first = of[0].path.corners().next().unwrap();
            (of.as_ptr(), of.len(), first)
        };
        let (parked, moved) = (idle_pose(2.), idle_pose(2.3));
        let was = slices(&parked);
        assert_eq!(slices(&parked), was);
        assert_ne!(slices(&moved).2, was.2);
    }

    fn corners<'a>(paths: impl IntoIterator<Item = &'a Path<Pixels>>) -> f32 {
        let of = |path: &Path<Pixels>| path.corners().count() as f32;
        paths.into_iter().map(of).sum()
    }

    #[test]
    fn a_mark_of_many_colours_costs_few_corners_more_than_one_of_one() {
        let still = corners([&body_of(&MarkPose::turned(0., 1.))]);
        let turns = (0..40).map(|i| i as f32 / 10.);
        let poses = (turns.clone().map(idle_pose)).chain(turns.map(|t| launch_pose(t, t)));
        let rest = resting(|s| corners(s.iter().map(|s| &s.path))) / still;
        let moving = poses.map(|pose| {
            let slices = slices(&pose.body, pose.colours);
            corners(slices.iter().map(|s| &s.path)) / corners([&body_of(&pose)])
        });
        let moving = moving.fold(0., f32::max);
        assert!(rest < 1.25, "at rest: {rest}");
        assert!(moving < 1.35, "moving: {moving}");
    }

    fn oklch([l, c, h]: [f32; 3]) -> [f32; 3] {
        let (sin, cos) = h.to_radians().sin_cos();
        let (a, b) = (c * cos, c * sin);
        let long = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let mid = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let short = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * long - 3.307_711_6 * mid + 0.230_969_94 * short,
            -1.268_438 * long + 2.609_757_4 * mid - 0.341_319_4 * short,
            -0.004_196_086_3 * long - 0.703_418_6 * mid + 1.707_614_7 * short,
        ]
        .map(|v| match v.clamp(0., 1.) {
            v if v <= 0.003_130_8 => 12.92 * v,
            v => 1.055 * v.powf(1. / 2.4) - 0.055,
        })
    }

    fn sweep_of_the_page(deg: f32) -> Hsla {
        let stops = [
            (10., [0.52, 0.1, 240.]),
            (150., [0.52, 0.1, 240.]),
            (190., [0.57, 0.085, 195.]),
            (255., [0.66, 0.1, 150.]),
            (348., [0.66, 0.1, 150.]),
        ];
        let i = stops.partition_point(|(at, _)| *at < deg).clamp(1, 4);
        let ((from, a), (to, b)) = (stops[i - 1], stops[i]);
        let share = ((deg - from) / (to - from)).clamp(0., 1.);
        let [r, g, b] = oklch(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * share));
        Hsla::from(Rgba { r, g, b, a: 1. })
    }

    #[test]
    fn the_antigravity_mark_has_the_colours_and_as_much_blue_as_the_pages() {
        let (mut all, mut ours, mut pages, mut off) = (0., 0., 0., 0.);
        let is_blue = |c: Hsla| (0.55..0.75).contains(&c.h);
        let slices = slices(&BODY, Carried::round_the_ring(0., 0.));
        for s in &slices {
            let corners: Vec<_> = s.path.corners().collect();
            for t in corners.as_chunks::<3>().0 {
                let middle = t[0] + (t[1] - t[0] + (t[2] - t[0])) * (1. / 3.);
                let deg = degrees_of(middle, Carried::round_the_ring(0., 0.));
                let page = sweep_of_the_page(deg);
                let far = apart(s.colour, page);
                assert!(far < 24., "{far} at {deg}: {:?}, not {page:?}", s.colour);
                let area = twice(t);
                all += area;
                off += far * area;
                ours += if is_blue(s.colour) { area } else { 0. };
                pages += if is_blue(page) { area } else { 0. };
            }
        }
        let (ours, pages, off) = (ours / all, pages / all, off / all);
        assert!(off < 8., "{off} of 255 on average");
        assert!(
            (ours - pages).abs() < 0.01,
            "{ours} is blue, not {pages}; {off} off"
        );
    }

    #[test]
    fn a_slice_is_placed_in_every_size() {
        let whole = size([&body_of(&MarkPose::turned(0., 1.))]);
        for half in [5.5, 14., 90.] {
            let centre = point(px(310.), px(42.));
            let placed = resting(|s| {
                let paths = s.iter().map(|s| s.placed(centre, half).0);
                paths.collect::<Vec<_>>()
            });
            let grown = size(&placed) / (half / CUT_AT).powi(2);
            assert!((grown / whole - 1.).abs() < 1e-3, "{half}");
            let near = |p: Point<Pixels>| (p - centre).magnitude() < f64::from(half) * 1.5;
            assert!(placed.iter().flat_map(Path::corners).all(near));
        }
    }

    #[test]
    fn the_colours_go_from_the_first_of_the_page_to_its_last_in_small_steps() {
        let mut all = vec![color(MARK_ANTIGRAVITY[0])];
        resting(|slices| {
            assert_eq!(slices.len(), 5 * PER_PAIR);
            all.extend(slices.iter().map(|s| s.colour));
        });
        all.push(color(MARK_ANTIGRAVITY[5]));
        for two in all.windows(2) {
            assert!(apart(two[0], two[1]) < 18., "{two:?}");
        }
    }
}
