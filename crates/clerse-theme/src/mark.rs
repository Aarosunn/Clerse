//! The Clerse mark: one painter for every place it appears (rail, menu top bar, splash), and the
//! hook its launch animation drives.
//!
//! Outlines come from [`crate::mark_data`] (generated from the owner's SVG): a square box of
//! [-1, 1] about (0, 0), y down. Board rules: grey in the app, brick only on the splash.

use gpui::{
    App, Hsla, IntoElement, PathBuilder, Rems, RenderOnce, Styled, Window, canvas, point, px,
};

use std::f32::consts::PI;
use std::sync::OnceLock;

use crate::mark_data::{BODY, PANE, RING};
use crate::tokens::{BRICK, CREAM, color};

pub type Pt = [f32; 2];

/// One frame of the mark: outlines that replace BODY and PANE (same units), and the body's
/// opacity (0..1).
#[derive(Clone, Debug, PartialEq)]
pub struct MarkPose {
    pub body: Vec<Pt>,
    pub pane: Vec<Pt>,
    pub body_alpha: f32,
}

impl MarkPose {
    /// The finished mark.
    pub fn rest() -> Self {
        MarkPose {
            body: BODY.to_vec(),
            pane: PANE.to_vec(),
            body_alpha: 1.,
        }
    }

    /// The finished mark turned `deg` clockwise and scaled `k` about its centre (the rail logo's
    /// turn when the menu closes, index.html `logoTurn`: from -90 degrees at 0.8 to rest).
    pub fn turned(deg: f32, k: f32) -> Self {
        let at = |outline: &[Pt]| {
            outline
                .iter()
                .map(|&p| place(p, [0., 0.], deg, k, [0., 0.]))
                .collect()
        };
        MarkPose {
            body: at(&BODY),
            pane: at(&PANE),
            body_alpha: 1.,
        }
    }
}

// ---- the launch animation (ported from the approved preview `waiting.html`; in git history) ----
// Appear, a short lively pause, rotate away, appear again, settle; an ambient hover throughout,
// and once settled the eye starts quarter turns. Everything is a function of time.
// Angles are degrees, clockwise from +x (y is down); lengths are mark units (SVG units / 218).

const SVG: f32 = 218.;
/// The middle of the C's opening; bud and growth angles count from here.
const A0: f32 = 8.;
/// Just inside the stem's outer edge: what sticks out past it is a bud and grows.
const RO: f32 = 166. / SVG;
/// The stem's centreline radius: a growing end closes down onto it.
const RM: f32 = 140. / SVG;
/// Bud centres (from A0; the last is the end bud) and how wide each one's growth reaches.
const BUDS: [f32; 5] = [107., 149.5, 183., 218., 304.5];
const HALF: [f32; 5] = [18., 18., 17., 18., 25.];
/// Degrees over which a growing end swells from a round tip to the full shape.
const CAP: f32 = 26.;
/// Where the growing head and the closing tail run.
const HEAD: (f32, f32) = (44., 350.);
const TAIL: (f32, f32) = (10., 336.);
const APPEAR: f32 = 1.4;
const HOLD: f32 = 0.75;
const VANISH: f32 = 1.15;
/// How long the launch runs, seconds: appear, hold, vanish, appear, settle.
pub const LAUNCH_SECS: f32 = APPEAR + HOLD + VANISH + APPEAR + 0.9;
/// Bud wave: +-4% of a bud's height, period, and the share of a cycle between neighbours.
const WAVE: (f32, f32, f32) = (0.04, 2.6, 0.17);
/// The pause after the first appearance: dip down, turn right, buds wave this much harder.
const DIP: f32 = 9. / SVG;
const TURN: f32 = 2.6;
const BUD_BOOST: f32 = 3.;
/// Hover: bob (share of the box), tilt about the stem centre; the eye drifts the other way.
/// One direction takes HOVER_HALF seconds, eased like CSS `cubic-bezier(.37,0,.63,1)`.
const HOVER_HALF: f32 = 1.5;
const BOB: f32 = 0.054;
const TILT: f32 = 1.9;
const EYE_BOB: f32 = 0.008;
const EYE_TILT: f32 = 5.;
/// The eye's centre (its spin pivot).
const EYE_C: Pt = [(320.1 - 256.) / SVG, (251.2 - 256.) / SVG];
/// The eye's quarter turns start just before the launch ends: one every EYE_PER s, EYE_MOVE moving.
const SETTLED: f32 = LAUNCH_SECS - 0.5;
const EYE_PER: f32 = 1.5;
const EYE_MOVE: f32 = 1.25;
/// A quarter turn winds up left this far first, over this share of the step.
const WIND: f32 = 22.;
const WIND_END: f32 = 0.30;

fn clamp01(x: f32) -> f32 {
    x.clamp(0., 1.)
}
fn smooth(x: f32) -> f32 {
    x * x * (3. - 2. * x)
}
/// Slow start, slow stop.
fn glide(p: f32) -> f32 {
    0.5 - 0.5 * (PI * clamp01(p)).cos()
}
/// 0 -> overshoot -> 1.
fn spring(p: f32, damp: f32, freq: f32) -> f32 {
    if p <= 0. {
        0.
    } else {
        1. - (-damp * p).exp() * (freq * p).cos()
    }
}
/// A round tip's profile over the first CAP degrees.
fn round_tip(x: f32) -> f32 {
    if x >= CAP {
        1.
    } else {
        (1. - (1. - x / CAP).powi(2)).max(0.).sqrt()
    }
}
fn head_at(t: f32) -> f32 {
    HEAD.0 + (HEAD.1 - HEAD.0) * glide(t / 1.15)
}

/// A body point as (angle from A0, radius) about the stem centre, and which buds' growth it
/// follows: between two buds it blends, so the outline never steps where one is out and the next
/// is not.
struct Polar {
    u: f32,
    r: f32,
    lo: usize,
    hi: usize,
    mix: f32,
}

struct Geometry {
    polar: Vec<Polar>,
    /// When each bud pops: the growing head has just passed it.
    bud_at: [f32; 5],
}

fn geometry() -> &'static Geometry {
    static G: OnceLock<Geometry> = OnceLock::new();
    G.get_or_init(|| {
        let span: Vec<(f32, f32)> = (0..5)
            .map(|i| {
                let c = BUDS[i];
                let left = if i > 0 {
                    (c - BUDS[i - 1]) / 2. - 3.
                } else {
                    1e3
                };
                let right = if i < 4 {
                    (BUDS[i + 1] - c) / 2. - 3.
                } else {
                    1e3
                };
                (c - HALF[i].min(left), c + HALF[i].min(right))
            })
            .collect();
        let polar = BODY
            .iter()
            .map(|p| {
                let (dx, dy) = (p[0] - RING[0], p[1] - RING[1]);
                let u = (dy.atan2(dx).to_degrees() - A0).rem_euclid(360.);
                let (mut lo, mut hi, mut mix) = (0, 0, 0.);
                for i in 0..5 {
                    if u >= span[i].0 {
                        (lo, hi, mix) = (i, i, 0.);
                    }
                    if u > span[i].1 && i < 4 && u < span[i + 1].0 {
                        let m = (u - span[i].1) / (span[i + 1].0 - span[i].1);
                        (lo, hi, mix) = (i, i + 1, smooth(m));
                    }
                }
                Polar {
                    u,
                    r: dx.hypot(dy),
                    lo,
                    hi,
                    mix,
                }
            })
            .collect();
        let bud_at = BUDS.map(|u| {
            let mut t = 0.;
            while head_at(t) < u + 6. && t < APPEAR {
                t += 0.005;
            }
            t
        });
        Geometry { polar, bud_at }
    })
}

/// The body's state at one moment: growing head and closing tail (degrees from A0), turn,
/// scale, each bud's growth, opacity.
struct Frame {
    head: f32,
    tail: f32,
    rot: f32,
    scale: f32,
    grow: [f32; 5],
    alpha: f32,
}

/// The stem grows from the tail behind a round head while the mark turns `from` -> `to`.
fn appear(t: f32, from: f32, to: f32, small: f32) -> Frame {
    let bud_at = geometry().bud_at;
    Frame {
        head: head_at(t),
        tail: -1000.,
        rot: from + (to - from) * glide(t / 1.3),
        scale: small + (1. - small) * glide(t / 0.6),
        grow: bud_at.map(|at| spring((t - at) / 0.5, 6., 10.)),
        alpha: clamp01(t / 0.12),
    }
}

fn frame(t: f32) -> Frame {
    if t < APPEAR + HOLD {
        return appear(t, -180., 0., 0.6);
    }
    if t < APPEAR + HOLD + VANISH {
        // Rotate away: the tail runs round to the head while the mark keeps turning; buds go
        // just before it reaches them. Starts gently, speeds up.
        let e = clamp01((t - APPEAR - HOLD) / VANISH).powi(2);
        let tail = TAIL.0 + (TAIL.1 - TAIL.0) * e;
        return Frame {
            head: 1000.,
            tail,
            rot: 170. * e,
            scale: 1. - 0.15 * e,
            grow: BUDS.map(|u| 1. - smooth(clamp01((tail - (u - 46.)) / 24.))),
            alpha: 1. - smooth(clamp01((e - 0.8) / 0.2)),
        };
    }
    appear(t - APPEAR - HOLD - VANISH, 170., 360., 0.85)
}

/// 0 outside the pause after the first appearance, 1 at its middle.
fn lively(t: f32) -> f32 {
    let x = (t - APPEAR + 0.1) / (HOLD + 0.1);
    if x <= 0. || x >= 1. {
        0.
    } else {
        (PI * x).sin().powi(2)
    }
}

/// The eye's quarter turn, x 0..1 through a step: wind up left, past the quarter, back onto it.
/// Returns (degrees, size).
fn quarter(x: f32) -> (f32, f32) {
    if x < WIND_END {
        let g = glide(x / WIND_END);
        (-WIND * g, 1. - 0.06 * g)
    } else if x < 0.86 {
        let g = glide((x - WIND_END) / (0.86 - WIND_END));
        (-WIND + (94. + WIND) * g, 0.94 + 0.08 * g)
    } else if x < 1. {
        let g = glide((x - 0.86) / 0.14);
        (94. - 4. * g, 1.02 - 0.02 * g)
    } else {
        (90., 1.)
    }
}

/// Quarter turns from t = 0, one every EYE_PER seconds. Returns (degrees, size).
fn eye_spin(t: f32) -> (f32, f32) {
    if t <= 0. {
        return (0., 1.);
    }
    let n = (t / EYE_PER).floor();
    let (d, s) = quarter(((t - n * EYE_PER) / EYE_MOVE).min(1.));
    (n * 90. + d, s)
}

/// `p` turned `deg` clockwise and scaled `k` about `c`, then moved by `d`.
fn place(p: Pt, c: Pt, deg: f32, k: f32, d: Pt) -> Pt {
    let (s, co) = deg.to_radians().sin_cos();
    let (x, y) = ((p[0] - c[0]) * k, (p[1] - c[1]) * k);
    [c[0] + x * co - y * s + d[0], c[1] + x * s + y * co + d[1]]
}

/// The body and eye `seconds` into the launch, without the hover when `hover` is false.
fn launch_frame(seconds: f32, hover: bool) -> MarkPose {
    let g = geometry();
    let t = seconds.max(0.);
    let k = frame(t.min(LAUNCH_SECS));
    let e = lively(t);
    let boost = 1. + BUD_BOOST * e;
    let grow: [f32; 5] = std::array::from_fn(|b| {
        let v = k.grow[b];
        let phase = 2. * PI * (t / WAVE.1 - b as f32 * WAVE.2);
        v * (1. + WAVE.0 * boost * phase.sin() * v.min(1.).powi(2))
    });
    // The hover's one cosine: at t = 0 the mark is up and turned left, the eye down and right.
    let c = if hover {
        (PI * t / HOVER_HALF).cos()
    } else {
        0.
    };
    let body = g
        .polar
        .iter()
        .map(|pt| {
            let (mut u, mut r) = (pt.u, pt.r);
            if r > RO {
                r = RO + (r - RO) * (grow[pt.lo] * (1. - pt.mix) + grow[pt.hi] * pt.mix);
            }
            let (ahead, behind) = (k.head - u, u - k.tail);
            if ahead <= 0. {
                (u, r) = (k.head, RM); // not grown yet: tucked into the head's tip
            } else if behind <= 0. {
                (u, r) = (k.tail, RM); // already closed: tucked into the tail's tip
            } else {
                r = RM + (r - RM) * round_tip(ahead) * round_tip(behind);
            }
            let a = (A0 + u + k.rot).to_radians();
            let p = [
                RING[0] + r * k.scale * a.cos(),
                RING[1] + r * k.scale * a.sin(),
            ];
            // The lively pause's turn and dip, then the hover's tilt and bob.
            let p = place(p, RING, TURN * e, 1., [0., DIP * e]);
            place(p, RING, -TILT * c, 1., [0., -BOB * c])
        })
        .collect();
    let (deg, size) = eye_spin(t - SETTLED);
    let pane = PANE
        .iter()
        .map(|&p| {
            let p = place(p, EYE_C, deg, size, [0., 0.]);
            place(p, EYE_C, EYE_TILT * c, 1., [0., EYE_BOB * c])
        })
        .collect();
    MarkPose {
        body,
        pane,
        body_alpha: k.alpha,
    }
}

/// The mark `seconds` into the launch animation. Past [`LAUNCH_SECS`] it keeps hovering and the
/// eye keeps turning (the splash while the daemon is not up yet).
pub fn launch_pose(seconds: f32) -> MarkPose {
    launch_frame(seconds, true)
}

/// The mark, `size` square. Defaults: brick body, cream pane, at rest.
#[derive(IntoElement, Clone)]
pub struct Mark {
    size: Rems,
    body: Hsla,
    pane: Hsla,
    pose: Option<MarkPose>,
}

/// The mark painted in a `size` square (the [-1, 1] box fills it). One drawing at every size.
pub fn mark(size: Rems) -> Mark {
    Mark {
        size,
        body: color(BRICK),
        pane: color(CREAM),
        pose: None,
    }
}

impl Mark {
    pub fn body(mut self, c: Hsla) -> Self {
        self.body = c;
        self
    }
    pub fn pane(mut self, c: Hsla) -> Self {
        self.pane = c;
        self
    }
    /// One colour for body and pane (the grey app mark).
    pub fn mono(self, c: Hsla) -> Self {
        self.body(c).pane(c)
    }
    /// Draw these outlines instead of the resting ones (an animation frame).
    pub fn pose(mut self, pose: Option<MarkPose>) -> Self {
        self.pose = pose;
        self
    }
}

impl RenderOnce for Mark {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let size = self.size;
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let k = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
                let c = bounds.center();
                let at = |p: &Pt| point(c.x + px(p[0] * k), c.y + px(p[1] * k));
                let fill = |outline: &[Pt], col: Hsla, window: &mut Window| {
                    let Some((first, rest)) = outline.split_first() else {
                        return;
                    };
                    let mut b = PathBuilder::fill();
                    b.move_to(at(first));
                    for p in rest {
                        b.line_to(at(p));
                    }
                    b.close();
                    if let Ok(path) = b.build() {
                        window.paint_path(path, col);
                    }
                };
                match &self.pose {
                    Some(p) => {
                        let mut body = self.body;
                        body.a *= p.body_alpha;
                        fill(&p.body, body, window);
                        fill(&p.pane, self.pane, window);
                    }
                    None => {
                        fill(&BODY, self.body, window);
                        fill(&PANE, self.pane, window);
                    }
                }
            },
        )
        .size(size)
        .flex_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn farthest(a: &[Pt], b: &[Pt]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]))
            .fold(0., f32::max)
    }

    #[test]
    fn a_turned_mark_is_the_resting_one_at_no_turn_and_a_quarter_round_at_minus_ninety() {
        assert_eq!(MarkPose::turned(0., 1.), MarkPose::rest());
        let quarter = MarkPose::turned(-90., 1.);
        // Anticlockwise quarter turn (x, y) -> (y, -x), the points' order kept.
        for (p, q) in BODY.iter().zip(&quarter.body) {
            assert!((q[0] - p[1]).abs() < 1e-5 && (q[1] + p[0]).abs() < 1e-5);
        }
        let small = MarkPose::turned(0., 0.8);
        assert!((small.body[0][0] - BODY[0][0] * 0.8).abs() < 1e-5);
    }

    #[test]
    fn outlines_fit_the_box() {
        for p in BODY.iter().chain(PANE.iter()) {
            assert!(p[0].abs() <= 1. && p[1].abs() <= 1., "{p:?}");
        }
    }

    #[test]
    fn the_launch_settles_on_the_resting_mark() {
        // Without the hover, only the buds' gentle wave is left at the end.
        let end = launch_frame(LAUNCH_SECS, false);
        assert!(farthest(&end.body, &BODY) < 0.02);
        assert_eq!(end.body_alpha, 1.);
        // The eye starts its first quarter turn half a second before the end, and each whole
        // quarter lands square again.
        assert!(farthest(&launch_frame(SETTLED, false).pane, &PANE) < 1e-4);
        let turned = launch_frame(SETTLED + EYE_PER, false);
        // A quarter turn moves every point to another one's place: compare as shapes.
        let off = turned
            .pane
            .iter()
            .map(|p| {
                PANE.iter()
                    .map(|q| (p[0] - q[0]).hypot(p[1] - q[1]))
                    .fold(f32::MAX, f32::min)
            })
            .fold(0., f32::max);
        assert!(off < 0.03, "a whole quarter lands square: {off}");
    }

    #[test]
    fn the_launch_starts_hidden_and_stays_in_the_box() {
        let first = launch_pose(0.);
        assert_eq!(first.body_alpha, 0.);
        // Mid-vanish the body is turned well away from rest.
        assert!(farthest(&launch_frame(2.9, false).body, &BODY) > 0.3);
        // Turning about the stem centre (right of the box centre) swings the buds a little past
        // the box while it appears; nothing flies off.
        for i in 0..100 {
            let p = launch_pose(i as f32 * 0.1);
            for q in p.body.iter().chain(&p.pane) {
                assert!(
                    q[0].is_finite() && q[0].abs() < 1.5 && q[1].abs() < 1.5,
                    "{i} {q:?}"
                );
            }
        }
    }
}
