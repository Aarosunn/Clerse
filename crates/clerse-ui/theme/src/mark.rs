//! The Clerse mark: one painter for every place it appears (rail, menu top bar, splash, the
//! chat's thread), and the poses its animations drive: the launch, the empty chat's idle, and
//! the working mark at the end of a thread.
//!
//! Outlines come from [`crate::mark_data`] (generated from the owner's SVG): a square box of
//! [-1, 1] about (0, 0), y down. Board rules: grey on the rail and in the menu; brick and cream on
//! the splash and in the chat (ux.html `dBox`).

use gpui::{
    App, Bounds, Hsla, IntoElement, Live, Path, PathBuilder, Pixels, Point, Rems, RenderOnce,
    Styled, Window, canvas, live, point, px,
};

use std::cell::RefCell;
use std::f32::consts::PI;
use std::sync::OnceLock;
use std::time::Instant;

use crate::mark_data::{BODY, PANE, RING};
use crate::shapes::kept::Kept;
use crate::tokens::{BRICK, CREAM, color};

pub type Pt = [f32; 2];

/// One frame of the mark: outlines that replace BODY and PANE (same units), the body's
/// opacity (0..1), and more eye panes when the working eye has split (painted like `pane`).
#[derive(Clone, Debug, PartialEq)]
pub struct MarkPose {
    pub body: Vec<Pt>,
    pub pane: Vec<Pt>,
    pub body_alpha: f32,
    pub panes: Vec<Vec<Pt>>,
    /// How strongly the eye glows (0..1): the working eye's faint halo (page `GLOW`).
    pub glow: f32,
}

impl MarkPose {
    /// The finished mark.
    pub fn rest() -> Self {
        MarkPose {
            body: BODY.to_vec(),
            pane: PANE.to_vec(),
            body_alpha: 1.,
            panes: Vec::new(),
            glow: 0.,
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
            panes: Vec::new(),
            glow: 0.,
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

/// The body's outline in frame `k` with each bud grown `grow`, every point moved by `then`.
fn body_points(k: &Frame, grow: &[f32; 5], then: impl Fn(Pt) -> Pt) -> Vec<Pt> {
    geometry()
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
            then([
                RING[0] + r * k.scale * a.cos(),
                RING[1] + r * k.scale * a.sin(),
            ])
        })
        .collect()
}

/// The body and eye `seconds` into the launch, without the hover when `hover` is false.
fn launch_frame(seconds: f32, hover: bool) -> MarkPose {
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
    // The lively pause's turn and dip, then the hover's tilt and bob.
    let body = body_points(&k, &grow, |p| {
        let p = place(p, RING, TURN * e, 1., [0., DIP * e]);
        place(p, RING, -TILT * c, 1., [0., -BOB * c])
    });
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
        panes: Vec::new(),
        glow: 0.,
    }
}

/// The mark `seconds` into the launch animation. Past [`LAUNCH_SECS`] it keeps hovering and the
/// eye keeps turning (the splash while the daemon is not up yet).
pub fn launch_pose(seconds: f32) -> MarkPose {
    launch_frame(seconds, true)
}

/// The empty chat's mark `seconds` after it showed: the launch's after-life (ux.html
/// `.cwin.empty .markbox`): it hovers and tilts, the eye drifts the other way and turns a
/// quarter every 1.5 s. It starts at a rest.
pub fn idle_pose(seconds: f32) -> MarkPose {
    launch_frame(SETTLED + 2. * EYE_PER + seconds.max(0.), true)
}

// ---- the working mark (ux.html `workPose`, `paintWork`, `paintBack`, eye style "split") ----
// While a turn runs, the mark at the end of the thread holds still, leans back, its body spins
// out of view and the eye grows and turns in quarter steps, splitting into panes and closing
// again like a tiling window manager, round after round. When the turn ends the eye settles
// home and the body grows back the way it does in the launch. Lengths in SVG units here are
// divided by SVG on the way out.

/// Seconds: still, the lean back, the spin away, a beat, the eye's growth.
const W_STILL: f32 = 0.6;
const W_BACK: f32 = 0.7;
const W_OUT: f32 = 0.36;
const W_WAIT: f32 = 0.25;
const W_GROW: f32 = 0.9;
/// The lean back: SVG units down, degrees against the spin; the grown eye's size.
const BACK_DIP: f32 = 14.;
const BACK_TURN: f32 = -10.;
const EYE_BIG: f32 = 1.8;
/// One round of nine quarter turns in six groups; the share of each turn spent moving.
const TURN_SECS: [f32; 9] = [1.5, 1.5, 1., 2., 1.5, 1.5, 1., 2., 2.];
const TURN_MOVE: f32 = 0.74;
/// After which turn of the round each split opens and closes: side by side; the right pane
/// top and bottom; the left pane top and bottom.
const SPLIT_PLAN: [(usize, usize); 3] = [(1, 8), (2, 6), (3, 5)];
/// The eye's square (x, y, side, SVG units), a pane's corner radius, the gap between panes, and
/// how much two panes plus a gap overfill the square.
const EYE_BOX: [f32; 3] = [283.6, 214.7, 73.];
const PANE_R: f32 = 15.;
const SPLIT_GAP: f32 = 15.;
const PANE_FIT: f32 = 8.;
/// How far the first pane's left side moves out as the eye turns (SVG units).
const SPLIT_SWELL: f32 = 8.;
/// The way back: the eye settles, the body starts after, and how long it takes to grow back.
const EYE_HOME: f32 = 0.5;
const BODY_AFTER: f32 = 0.3;
/// The eye's glow on the way back: held this long after the body starts, then fading over the next.
const GLOW_HOLD: f32 = 1.2;
const GLOW_FADE: f32 = 0.5;
/// How far the glow reaches: the page's `drop-shadow` blur is this share of the mark's size.
const GLOW_BLUR: f32 = 0.03;
/// The glow's strongest alpha (`0.4 * amount`).
const GLOW_ALPHA: f32 = 0.4;
const BODY_GROW: f32 = 1.6;
/// Seconds from a turn's end until the mark is at rest again (the page's `back` phase).
pub const BACK_SECS: f32 = BODY_AFTER + BODY_GROW + 0.6;

/// Fast out, long soft finish.
fn quint(p: f32) -> f32 {
    1. - (1. - clamp01(p)).powi(5)
}

/// One side of the eye swells through a turn and eases back as it lands; x 0..1 through it
/// (1, or anything that is not a number, is at rest).
fn swell(x: f32) -> f32 {
    if x.is_nan() || x >= 1. || x < 0.12 {
        0.
    } else {
        (PI * (x - 0.12) / 0.88).sin().powf(1.6)
    }
}

/// Where the grown eye is, `u` seconds after it started turning.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    deg: f32,
    size: f32,
    /// How far through the current turn's move (1 while it rests).
    step: f32,
    /// Which turn of the round.
    turn: usize,
    /// 0 through most of the turn, then 0 -> 1 as it lands and rests (a split or a combine).
    change: f32,
    /// This turn's own degrees so far.
    moved: f32,
}

fn work_turn(u: f32) -> Turn {
    if u <= 0. {
        return Turn {
            deg: 0.,
            size: 1.,
            step: 1.,
            turn: 0,
            change: 0.,
            moved: 0.,
        };
    }
    let round: f32 = TURN_SECS.iter().sum();
    let rounds = (u / round).floor();
    let mut into = u - rounds * round;
    let mut turn = 0;
    while turn < TURN_SECS.len() - 1 && into >= TURN_SECS[turn] {
        into -= TURN_SECS[turn];
        turn += 1;
    }
    let secs = TURN_SECS[turn];
    let step = (into / (secs * TURN_MOVE)).min(1.);
    let (moved, size) = quarter(step);
    Turn {
        deg: (rounds * TURN_SECS.len() as f32 + turn as f32) * 90. + moved,
        size,
        step,
        turn,
        change: quint((into - secs * 0.66) / (secs * 0.32)),
        moved,
    }
}

/// How far each of the three splits is open (0..1).
fn split_steps(w: &Turn) -> [f32; 3] {
    SPLIT_PLAN.map(|(opens, closes)| {
        if w.turn < opens || w.turn > closes {
            0.
        } else if w.turn == opens {
            w.change
        } else if w.turn == closes {
            1. - w.change
        } else {
            1.
        }
    })
}

/// One rounded pane (SVG units), turned `turn` degrees about its own centre, in mark units.
fn pane_outline(x: f32, y: f32, w: f32, h: f32, turn: f32) -> Vec<Pt> {
    const ARC: usize = 6;
    let r = PANE_R.min(0.28 * w.min(h));
    let c = [x + w / 2., y + h / 2.];
    // Corner centres, clockwise from the top right, and the angle each arc starts at.
    let corners = [
        ([x + w - r, y + r], -90.),
        ([x + w - r, y + h - r], 0.),
        ([x + r, y + h - r], 90.),
        ([x + r, y + r], 180.),
    ];
    let mut out = Vec::with_capacity(4 * (ARC + 1));
    for (o, from) in corners {
        for i in 0..=ARC {
            let a = (from + 90. * i as f32 / ARC as f32).to_radians();
            let p = place(
                [o[0] + r * a.cos(), o[1] + r * a.sin()],
                c,
                turn,
                1.,
                [0., 0.],
            );
            out.push([(p[0] - 256.) / SVG, (p[1] - 256.) / SVG]);
        }
    }
    out
}

/// The eye's panes with the three splits `first`, `second`, `third` open that far (ux.html
/// `splitPath`): side by side first, then the right column top and bottom, then the left one.
fn split_panes(splits: [f32; 3], bulge: f32, turn: f32) -> Vec<Vec<Pt>> {
    let [first, second, third] = splits;
    let [x0, y0, side] = EYE_BOX;
    let half = (side - PANE_FIT) / 2.;
    let w_a = side - first * (side - half);
    let w_b = first * half;
    let x_a = x0 - first * (SPLIT_GAP - PANE_FIT) / 2.;
    let x_b = x_a + w_a + first * SPLIT_GAP;
    let column = |x: f32, w: f32, open: f32, grow: f32, out: &mut Vec<Vec<Pt>>| {
        let top = side - open * (side - half);
        let bottom = open * half;
        let y = y0 - open * (SPLIT_GAP - PANE_FIT) / 2.;
        out.push(pane_outline(x - grow, y, w + grow, top, turn));
        if bottom > 0.5 {
            out.push(pane_outline(x, y + top + open * SPLIT_GAP, w, bottom, turn));
        }
    };
    let mut out = Vec::new();
    column(x_a, w_a, third, bulge, &mut out);
    if w_b > 0.5 {
        column(x_b, w_b, second, 0., &mut out);
    }
    out
}

/// Where the eye was when the turn ended: the way back starts from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkEnd {
    deg: f32,
    size: f32,
    splits: [f32; 3],
}

impl WorkEnd {
    /// The end of a turn that never started working (the mark at rest).
    pub fn rest() -> Self {
        WorkEnd {
            deg: 0.,
            size: 1.,
            splits: [0.; 3],
        }
    }
}

/// The eye's turn and size `t` seconds into a turn, and how far it has grown (0..1).
fn work_eye(t: f32) -> (Turn, f32, f32) {
    let tt = t - W_STILL - W_BACK;
    if tt < 0. {
        return (work_turn(0.), 1., 0.);
    }
    let grown = glide((tt - W_OUT - W_WAIT) / W_GROW);
    let w = work_turn(tt - W_OUT - W_WAIT);
    (w, w.size * (1. + (EYE_BIG - 1.) * grown), grown)
}

/// Where the eye is `t` seconds into a turn, for the way back when the turn ends there.
pub fn work_end(t: f32) -> WorkEnd {
    let (w, size, _) = work_eye(t.max(0.));
    WorkEnd {
        deg: w.deg,
        size,
        splits: split_steps(&w),
    }
}

/// `outline` (mark units) turned `deg` and scaled `k` about the eye's centre.
fn about_eye(outline: Vec<Pt>, deg: f32, k: f32) -> Vec<Pt> {
    outline
        .into_iter()
        .map(|p| place(p, EYE_C, deg, k, [0., 0.]))
        .collect()
}

/// The eye as panes: the first is `pane`, the rest `panes`.
fn eye_pose(
    body: Vec<Pt>,
    body_alpha: f32,
    panes: Vec<Vec<Pt>>,
    deg: f32,
    k: f32,
    glow: f32,
) -> MarkPose {
    let mut panes = panes.into_iter().map(|p| about_eye(p, deg, k));
    let pane = panes.next().unwrap_or_default();
    MarkPose {
        body,
        pane,
        body_alpha,
        panes: panes.collect(),
        glow,
    }
}

/// The working mark `t` seconds into a turn. It loops for as long as the turn runs.
pub fn work_pose(t: f32) -> MarkPose {
    let t = t.max(0.);
    let (w, size, grown) = work_eye(t);
    let turning = 1. + 0.10 * swell(w.step);
    let bulge = SPLIT_SWELL * swell(w.step);
    // With four panes up (turns 5 and 6), each small pane also turns about its own centre.
    let pane_turn = if (w.turn == 4 || w.turn == 5) && w.step < 1. {
        w.moved
    } else {
        0.
    };
    let panes = split_panes(split_steps(&w), bulge, pane_turn);
    if t < W_STILL + W_BACK {
        // Still, then the lean back: the resting body dips and turns against the spin.
        let e = glide((t - W_STILL) / W_BACK);
        let body = BODY
            .iter()
            .map(|&p| place(p, RING, BACK_TURN * e, 1., [0., BACK_DIP * e / SVG]))
            .collect();
        return eye_pose(body, 1., panes, w.deg, size * turning, grown);
    }
    // The body spins out of view while it rises back from the dip.
    let c = clamp01((t - W_STILL - W_BACK) / W_OUT);
    let e = c * c;
    let tail = TAIL.0 + (TAIL.1 - TAIL.0) * e;
    let k = Frame {
        head: 1000.,
        tail,
        rot: BACK_TURN + (170. - BACK_TURN) * e,
        scale: 1. - 0.15 * e,
        grow: BUDS.map(|u| 1. - smooth(clamp01((tail - (u - 46.)) / 24.))),
        alpha: 1. - smooth(clamp01((e - 0.8) / 0.2)),
    };
    let dy = BACK_DIP * (1. - smooth(clamp01(c / 0.35))) / SVG;
    let body = body_points(&k, &k.grow, |p| [p[0], p[1] + dy]);
    eye_pose(body, k.alpha, panes, w.deg, size * turning, grown)
}

/// The mark coming back `tb` seconds after a turn ended at `end`: the eye settles to its own
/// size and shape (panes combine, the turn finishes), then the body grows back as in the launch.
pub fn back_pose(tb: f32, end: &WorkEnd) -> MarkPose {
    let tb = tb.max(0.);
    let e = glide(tb / EYE_HOME);
    let k = appear((tb - BODY_AFTER).max(0.), -180., 0., 0.6);
    let body = body_points(&k, &k.grow, |p| p);
    let alpha = if tb < BODY_AFTER { 0. } else { k.alpha };
    // The glow stays on while the body grows back, and fades once it has.
    let glow = 1. - glide((tb - BODY_AFTER - GLOW_HOLD) / GLOW_FADE);
    if e >= 1. {
        return MarkPose {
            body,
            pane: PANE.to_vec(),
            body_alpha: alpha,
            panes: Vec::new(),
            glow,
        };
    }
    let home = (end.deg / 90.).round() * 90.;
    let panes = split_panes(end.splits.map(|v| v * (1. - e)), 0., 0.);
    eye_pose(
        body,
        alpha,
        panes,
        end.deg + (home - end.deg) * e,
        end.size + (1. - end.size) * e,
        glow,
    )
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
            move |bounds, _, window, _| self.paint(bounds, window),
        )
        .size(size)
        .flex_none()
    }
}

thread_local! {
    /// The resting mark's outlines about (0, 0). The mark stands in several places on every
    /// screen, and grows with the zoom.
    static RESTING: RefCell<Kept<Piece>> = const { RefCell::new(Kept::new()) };
}

/// What of the resting mark is one path: all of it if it has one colour, since paths in two draw
/// orders cost the renderer a pass each.
#[derive(Clone, Copy, PartialEq)]
enum Piece {
    Body,
    Pane,
    Whole,
}

impl Piece {
    fn outlines(self) -> &'static [&'static [Pt]] {
        match self {
            Piece::Body => &[&BODY],
            Piece::Pane => &[&PANE],
            Piece::Whole => &[&BODY, &PANE],
        }
    }
}

/// Half the size [`RESTING`] is cut at. Its outlines are straight lines, so any size is as sharp.
const CUT_AT: f32 = 64.;

/// A piece of the resting mark, `k` px per unit about `c`.
fn resting(piece: Piece, k: f32, c: Point<Pixels>) -> Option<Path<Pixels>> {
    RESTING.with_borrow_mut(|kept| {
        let cut = || Some((piece, filled(piece.outlines(), CUT_AT, Point::default())?));
        let path = kept.path(|of| *of == piece, cut)?;
        Some(path.resized(k / CUT_AT).moved(c))
    })
}

/// `outline`, which goes round once, bulges out everywhere (or is as good as straight).
fn bulges(outline: &[Pt]) -> bool {
    let n = outline.len();
    let turns = (0..n).map(|i| {
        let [a, b, c] = [0, 1, 2].map(|on| outline[(i + on) % n]);
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
    });
    let (least, most) = turns.fold((0f32, 0f32), |(l, m), t| (l.min(t), m.max(t)));
    least > -1e-6 || most < 1e-6
}

/// A pane, `k` px per unit about `c`. The triangles of one that bulges all start at one corner: no need
/// to look for them.
fn pane(outline: &[Pt], k: f32, c: Point<Pixels>) -> Option<Path<Pixels>> {
    if !bulges(outline) {
        return filled(&[outline], k, c);
    }
    let at = |p: &Pt| c + point(px(p[0] * k), px(p[1] * k));
    let (first, rest) = outline.split_first()?;
    let mut path = Path::new(at(first));
    for p in rest {
        path.line_to(at(p));
    }
    Some(path)
}

/// `outlines` as one filled path, `k` px per unit about `c`.
fn filled(outlines: &[&[Pt]], k: f32, c: Point<Pixels>) -> Option<Path<Pixels>> {
    let at = |p: &Pt| c + point(px(p[0] * k), px(p[1] * k));
    let mut b = PathBuilder::fill();
    for outline in outlines {
        let (first, rest) = outline.split_first()?;
        b.move_to(at(first));
        for p in rest {
            b.line_to(at(p));
        }
        b.close();
    }
    b.build().ok()
}

impl Mark {
    /// The mark moving by itself: `pose` gives its outlines `t` seconds from now, and whether it
    /// moves on after that. The view it is in is not rendered for its frames.
    pub fn moving(self, pose: impl Fn(f64) -> (Option<MarkPose>, bool) + 'static) -> Live {
        let size = self.size;
        let start = Instant::now();
        live(move |bounds, window, _| {
            let (pose, moves) = pose(start.elapsed().as_secs_f64());
            self.clone().pose(pose).paint(bounds, window);
            if moves {
                window.request_animation_frame();
            }
        })
        .size(size)
        .flex_none()
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let k = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
        let c = bounds.center();
        let at = |p: &Pt| point(c.x + px(p[0] * k), c.y + px(p[1] * k));
        // The eye's halo: its outline stroked wide and faint, then narrower (a blur of
        // `GLOW_BLUR` of the mark's size, in two soft steps), under the eye itself.
        let halo = |outline: &[Pt], glow: f32, window: &mut Window| {
            let (Some(first), true) = (outline.first(), glow > 0.01) else {
                return;
            };
            let blur = k * 2. * GLOW_BLUR;
            for reach in [2.4, 1.2] {
                let mut b = PathBuilder::stroke(px(blur * reach));
                b.move_to(at(first));
                for p in &outline[1..] {
                    b.line_to(at(p));
                }
                b.close();
                if let Ok(path) = b.build() {
                    let mut c = self.pane;
                    c.a *= GLOW_ALPHA * glow / 2.;
                    window.paint_path(path, c);
                }
            }
        };
        match &self.pose {
            Some(p) => {
                let mut body = self.body;
                body.a *= p.body_alpha;
                // Gone for most of a turn: only the eye works.
                if body.a > 0.
                    && let Some(path) = filled(&[&p.body], k, c)
                {
                    window.paint_path(path, body);
                }
                for outline in std::iter::once(&p.pane).chain(&p.panes) {
                    halo(outline, p.glow, window);
                }
                for outline in std::iter::once(&p.pane).chain(&p.panes) {
                    if let Some(path) = pane(outline, k, c) {
                        window.paint_path(path, self.pane);
                    }
                }
            }
            None => {
                let pieces: &[(Piece, Hsla)] = if self.body == self.pane {
                    &[(Piece::Whole, self.body)]
                } else {
                    &[(Piece::Body, self.body), (Piece::Pane, self.pane)]
                };
                for &(piece, col) in pieces {
                    if let Some(path) = resting(piece, k, c) {
                        window.paint_path(path, col);
                    }
                }
            }
        }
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
    fn the_resting_mark_is_cut_once_for_all_sizes() {
        let corners = |p: Path<Pixels>| -> Vec<f32> {
            (p.corners())
                .flat_map(|p| [p.x.into(), p.y.into()])
                .collect()
        };
        let c = point(px(310.5), px(42.));
        for piece in [Piece::Body, Piece::Pane, Piece::Whole] {
            for k in [5.5, 14., 90.] {
                let kept = corners(resting(piece, k, c).unwrap());
                let new = corners(filled(piece.outlines(), k, c).unwrap());
                assert!(!new.is_empty() && kept.len() == new.len());
                for (a, b) in kept.iter().zip(&new) {
                    assert!((a - b).abs() < 0.01, "at {k}: {a} {b}");
                }
            }
        }
        assert_eq!(RESTING.with_borrow(Kept::len), 3);
    }

    #[test]
    fn a_working_eye_is_filled_from_one_corner_and_a_wavy_one_is_not() {
        let end = work_end(9.3);
        for t in (0..2000).map(|i| i as f32 * 0.01) {
            for p in [work_pose(t), back_pose(t.min(0.49), &end)] {
                assert!(
                    std::iter::once(&p.pane).chain(&p.panes).all(|o| bulges(o)),
                    "at {t}"
                );
            }
        }
        let square = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
        let back: Vec<Pt> = square.iter().rev().copied().collect();
        assert!(bulges(&square) && bulges(&back));
        assert!(!bulges(&[
            [-1., -1.],
            [0., 0.],
            [1., -1.],
            [1., 1.],
            [-1., 1.]
        ]));
        assert!(!bulges(&PANE) && !bulges(&BODY));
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

    /// Largest distance from a point of `a` to the nearest point of `b` (shapes, not orders).
    fn off(a: &[Pt], b: &[Pt]) -> f32 {
        a.iter()
            .map(|p| {
                b.iter()
                    .map(|q| (p[0] - q[0]).hypot(p[1] - q[1]))
                    .fold(f32::MAX, f32::min)
            })
            .fold(0., f32::max)
    }

    #[test]
    fn the_working_mark_starts_at_rest_and_its_one_pane_is_the_eye() {
        let p = work_pose(0.);
        assert!(farthest(&p.body, &BODY) < 1e-5);
        assert_eq!(p.body_alpha, 1.);
        assert!(p.panes.is_empty());
        assert!(off(&p.pane, &PANE) < 0.03, "{}", off(&p.pane, &PANE));
    }

    #[test]
    fn the_working_mark_loops_for_as_long_as_the_turn_runs() {
        let intro = W_STILL + W_BACK + W_OUT + W_WAIT;
        let round: f32 = TURN_SECS.iter().sum();
        // The body is gone and the eye keeps turning: a round later it is a full round on.
        for t in [3., 7.3, 11.9] {
            let (a, b) = (work_end(intro + t), work_end(intro + t + round));
            assert_eq!(a.splits, b.splits);
            assert!((b.deg - a.deg - 9. * 90.).abs() < 1e-2, "{a:?} {b:?}");
            assert_eq!(work_pose(intro + t + round).body_alpha, 0.);
        }
        // It never rests for long: within any second the eye moves.
        for i in 0..120 {
            let t = intro + W_GROW + i as f32 * 0.5;
            assert_ne!(work_end(t).deg, work_end(t + 1.).deg, "{t}");
        }
        // Everything stays finite and near the box (the grown eye stays inside it).
        for i in 0..400 {
            let p = work_pose(i as f32 * 0.1);
            for q in p.body.iter().chain(&p.pane).chain(p.panes.iter().flatten()) {
                assert!(
                    q[0].is_finite() && q[0].abs() < 1.5 && q[1].abs() < 1.5,
                    "{i} {q:?}"
                );
            }
        }
    }

    #[test]
    fn the_eye_splits_into_four_panes_mid_round_and_closes_to_one() {
        let intro = W_STILL + W_BACK + W_OUT + W_WAIT;
        // Turn 4 of the round (0-based) rests with all three splits open.
        let at: f32 = TURN_SECS[..4].iter().sum::<f32>() + 0.5;
        let p = work_pose(intro + at);
        assert_eq!(1 + p.panes.len(), 4);
        assert_eq!(work_end(intro + at).splits, [1.; 3]);
        // The round's first turn has one pane.
        assert!(work_pose(intro + 0.3).panes.is_empty());
    }

    #[test]
    fn the_way_back_ends_on_the_resting_mark() {
        let end = work_end(9.);
        assert_ne!(end, WorkEnd::rest());
        let mid = back_pose(0.2, &end);
        assert_eq!(mid.body_alpha, 0., "the body waits for the eye");
        let done = back_pose(BACK_SECS, &end);
        assert_eq!(done.pane, PANE.to_vec());
        assert!(done.panes.is_empty());
        assert_eq!(done.body_alpha, 1.);
        assert!(farthest(&done.body, &BODY) < 0.02);
    }

    /// Page `GLOW`: the working eye's halo comes up as the eye grows (once the body is gone),
    /// stays through the turn and on the way back, and fades out 1.2 s after the body starts to
    /// grow back.
    #[test]
    fn the_eye_glows_while_it_works_and_fades_on_the_way_back() {
        assert_eq!(work_pose(0.).glow, 0.);
        assert_eq!(MarkPose::rest().glow, 0.);
        let intro = W_STILL + W_BACK + W_OUT + W_WAIT + W_GROW;
        assert!(work_pose(intro - W_GROW / 2.).glow > 0.4);
        assert!((work_pose(intro + 1.).glow - 1.).abs() < 1e-5);
        let end = work_end(9.);
        assert_eq!(back_pose(0.1, &end).glow, 1.);
        assert_eq!(back_pose(BODY_AFTER + GLOW_HOLD, &end).glow, 1.);
        assert_eq!(back_pose(BODY_AFTER + GLOW_HOLD + GLOW_FADE, &end).glow, 0.);
        assert_eq!(back_pose(BACK_SECS, &end).glow, 0.);
    }

    #[test]
    fn the_idle_mark_keeps_moving_and_starts_at_a_rest() {
        assert!(off(&idle_pose(0.).pane, &PANE) < 0.03);
        assert_ne!(idle_pose(0.), idle_pose(0.75));
        assert_ne!(idle_pose(100.), idle_pose(100.75));
    }
}
