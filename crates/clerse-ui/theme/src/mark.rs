//! The Clerse mark and the poses its animations drive. Outlines come from [`crate::mark_data`]: a
//! square box of [-1, 1] about (0, 0), y down.

use gpui::{
    App, Bounds, Hsla, IntoElement, Live, Path, PathBuilder, Pixels, Point, Rems, RenderOnce,
    Styled, Triangles, Window, canvas, live, point, px,
};

use std::cell::{Cell, RefCell};
use std::f32::consts::PI;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::components::AgentLook;
use crate::mark_data::{BODY, PANE, RING};
use crate::mark_look::{BodyFill, LastSliced};
use crate::shapes::kept::Kept;

pub type Pt = [f32; 2];

#[derive(Clone, Debug, PartialEq)]
pub struct MarkPose {
    pub body: Vec<Pt>,
    pub pane: Vec<Pt>,
    pub body_alpha: f32,
    pub panes: Vec<Vec<Pt>>,
    pub glow: f32,
    pub colours: Carried,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carried {
    pub turn: f32,
    pub lift: f32,
    pub ring: Pt,
}

impl Carried {
    pub(crate) fn round_the_ring(turn: f32, lift: f32) -> Self {
        let ring = [RING[0], RING[1] + lift];
        Self { turn, lift, ring }
    }
}

impl MarkPose {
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
            colours: Carried {
                turn: deg,
                lift: 0.,
                ring: place(RING, [0., 0.], deg, k, [0., 0.]),
            },
        }
    }
}

// The launch: appear, a pause in which the eye turns, rotate away, and again. Angles are degrees, clockwise
// from +x (y is down); lengths are mark units (SVG units / 218).

const SVG: f32 = 218.;
const OPENING_DEG: f32 = 8.;
const STEM_OUTER: f32 = 166. / SVG;
const STEM_MIDDLE: f32 = 140. / SVG;
const BUD_CENTRES_DEG: [f32; 5] = [107., 149.5, 183., 218., 304.5];
const BUD_HALF_WIDTHS_DEG: [f32; 5] = [18., 18., 17., 18., 25.];
const TIP_SWELL_DEG: f32 = 26.;
const HEAD: (f32, f32) = (44., 350.);
const TAIL: (f32, f32) = (10., 336.);
const APPEAR: f32 = 1.4;
const HOLD: f32 = 1.4;
const VANISH: f32 = 1.15;
const SPIN: f32 = VANISH + APPEAR + HOLD;
const WAVE_HEIGHT_SHARE: f32 = 0.04;
const WAVE_SECS: f32 = 2.6;
const WAVE_CYCLES_BETWEEN_BUDS: f32 = 0.17;
const HOVER_HALF: f32 = 1.5;
const BOB: f32 = 0.054;
const TILT: f32 = 1.9;
const EYE_BOB: f32 = 0.008;
const EYE_TILT: f32 = 5.;
const EYE_C: Pt = [(320.1 - 256.) / SVG, (251.2 - 256.) / SVG];
const EYE_FIRST: f32 = APPEAR + 0.05;
const EYE_PER: f32 = 1.5;
const EYE_MOVE: f32 = 1.25;
pub const ONE_SPIN: f32 = EYE_FIRST + EYE_MOVE;
pub const NEXT_SPIN: f32 = APPEAR + HOLD;
const WIND_UP_DEG: f32 = 22.;
const WIND_UP_SHARE: f32 = 0.30;

fn clamp01(x: f32) -> f32 {
    x.clamp(0., 1.)
}
fn smooth(x: f32) -> f32 {
    x * x * (3. - 2. * x)
}
fn glide(p: f32) -> f32 {
    0.5 - 0.5 * (PI * clamp01(p)).cos()
}
fn spring(p: f32, damp: f32, freq: f32) -> f32 {
    if p <= 0. {
        0.
    } else {
        1. - (-damp * p).exp() * (freq * p).cos()
    }
}
fn round_tip(x: f32) -> f32 {
    if x >= TIP_SWELL_DEG {
        1.
    } else {
        (1. - (1. - x / TIP_SWELL_DEG).powi(2)).max(0.).sqrt()
    }
}
fn head_at(t: f32) -> f32 {
    HEAD.0 + (HEAD.1 - HEAD.0) * glide(t / 1.15)
}

struct Polar {
    u: f32,
    r: f32,
    lo: usize,
    hi: usize,
    mix: f32,
}

struct Geometry {
    polar: Vec<Polar>,
    bud_at: [f32; 5],
}

fn geometry() -> &'static Geometry {
    static G: OnceLock<Geometry> = OnceLock::new();
    G.get_or_init(|| {
        let span: Vec<(f32, f32)> = (0..5)
            .map(|i| {
                let c = BUD_CENTRES_DEG[i];
                let left = if i > 0 {
                    (c - BUD_CENTRES_DEG[i - 1]) / 2. - 3.
                } else {
                    1e3
                };
                let right = if i < 4 {
                    (BUD_CENTRES_DEG[i + 1] - c) / 2. - 3.
                } else {
                    1e3
                };
                (
                    c - BUD_HALF_WIDTHS_DEG[i].min(left),
                    c + BUD_HALF_WIDTHS_DEG[i].min(right),
                )
            })
            .collect();
        let polar = BODY
            .iter()
            .map(|p| {
                let (dx, dy) = (p[0] - RING[0], p[1] - RING[1]);
                let u = (dy.atan2(dx).to_degrees() - OPENING_DEG).rem_euclid(360.);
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
        let bud_at = BUD_CENTRES_DEG.map(|u| {
            let mut t = 0.;
            while head_at(t) < u + 6. && t < APPEAR {
                t += 0.005;
            }
            t
        });
        Geometry { polar, bud_at }
    })
}

struct Frame {
    head: f32,
    tail: f32,
    rot: f32,
    scale: f32,
    grow: [f32; 5],
    alpha: f32,
}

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
    if t < NEXT_SPIN {
        return appear(t, -180., 0., 0.6);
    }
    let into = (t - NEXT_SPIN) % SPIN;
    if into >= VANISH {
        return appear(into - VANISH, 170., 360., 0.85);
    }
    let e = (into / VANISH).powi(2);
    let tail = TAIL.0 + (TAIL.1 - TAIL.0) * e;
    Frame {
        head: 1000.,
        tail,
        rot: 170. * e,
        scale: 1. - 0.15 * e,
        grow: BUD_CENTRES_DEG.map(|u| 1. - smooth(clamp01((tail - (u - 46.)) / 24.))),
        alpha: 1. - smooth(clamp01((e - 0.8) / 0.2)),
    }
}

pub fn rest_after(seconds: f32) -> f32 {
    if seconds <= ONE_SPIN {
        return ONE_SPIN;
    }
    let into = (seconds - ONE_SPIN) % SPIN;
    let away = NEXT_SPIN - ONE_SPIN;
    let spun = away + VANISH + APPEAR;
    let wait = match into {
        _ if into <= away => 0.,
        _ if into <= spun => spun - into,
        _ => SPIN - into,
    };
    seconds + wait
}

fn quarter(x: f32) -> (f32, f32) {
    if x < WIND_UP_SHARE {
        let g = glide(x / WIND_UP_SHARE);
        (-WIND_UP_DEG * g, 1. - 0.06 * g)
    } else if x < 0.86 {
        let g = glide((x - WIND_UP_SHARE) / (0.86 - WIND_UP_SHARE));
        (-WIND_UP_DEG + (94. + WIND_UP_DEG) * g, 0.94 + 0.08 * g)
    } else if x < 1. {
        let g = glide((x - 0.86) / 0.14);
        (94. - 4. * g, 1.02 - 0.02 * g)
    } else {
        (90., 1.)
    }
}

fn eye_spin(t: f32, per: f32) -> (f32, f32) {
    if t <= 0. {
        return (0., 1.);
    }
    let n = (t / per).floor();
    let (d, s) = quarter(((t - n * per) / EYE_MOVE).min(1.));
    (n * 90. + d, s)
}

fn place(p: Pt, c: Pt, deg: f32, k: f32, d: Pt) -> Pt {
    let (s, co) = deg.to_radians().sin_cos();
    let (x, y) = ((p[0] - c[0]) * k, (p[1] - c[1]) * k);
    [c[0] + x * co - y * s + d[0], c[1] + x * s + y * co + d[1]]
}

fn body_points(k: &Frame, grow: &[f32; 5], then: impl Fn(Pt) -> Pt) -> Vec<Pt> {
    geometry()
        .polar
        .iter()
        .map(|pt| {
            let (mut u, mut r) = (pt.u, pt.r);
            if r > STEM_OUTER {
                r = STEM_OUTER
                    + (r - STEM_OUTER) * (grow[pt.lo] * (1. - pt.mix) + grow[pt.hi] * pt.mix);
            }
            let (ahead, behind) = (k.head - u, u - k.tail);
            if ahead <= 0. {
                (u, r) = (k.head, STEM_MIDDLE);
            } else if behind <= 0. {
                (u, r) = (k.tail, STEM_MIDDLE);
            } else {
                r = STEM_MIDDLE + (r - STEM_MIDDLE) * round_tip(ahead) * round_tip(behind);
            }
            let a = (OPENING_DEG + u + k.rot).to_radians();
            then([
                RING[0] + r * k.scale * a.cos(),
                RING[1] + r * k.scale * a.sin(),
            ])
        })
        .collect()
}

fn hover(seconds: f32) -> f32 {
    (PI * seconds / HOVER_HALF).cos()
}

fn posed(k: &Frame, t: f32, (deg, size): (f32, f32), hover: f32) -> MarkPose {
    let grow: [f32; 5] = std::array::from_fn(|b| {
        let v = k.grow[b];
        let phase = 2. * PI * (t / WAVE_SECS - b as f32 * WAVE_CYCLES_BETWEEN_BUDS);
        v * (1. + WAVE_HEIGHT_SHARE * phase.sin() * v.min(1.).powi(2))
    });
    let body = body_points(k, &grow, |p| {
        place(p, RING, -TILT * hover, 1., [0., -BOB * hover])
    });
    let pane = PANE
        .iter()
        .map(|&p| {
            let p = place(p, EYE_C, deg, size, [0., 0.]);
            place(p, EYE_C, EYE_TILT * hover, 1., [0., EYE_BOB * hover])
        })
        .collect();
    MarkPose {
        body,
        pane,
        body_alpha: k.alpha,
        panes: Vec::new(),
        glow: 0.,
        colours: Carried::round_the_ring(k.rot - TILT * hover, -BOB * hover),
    }
}

fn launch(seconds: f32, hover: f32) -> MarkPose {
    let t = seconds.max(0.);
    posed(&frame(t), t, eye_spin(t - EYE_FIRST, SPIN), hover)
}

pub fn launch_pose(seconds: f32, hovering: f32) -> MarkPose {
    launch(seconds, hover(hovering))
}

pub fn idle_pose(seconds: f32) -> MarkPose {
    let t = seconds.max(0.);
    posed(&frame(ONE_SPIN), t, eye_spin(t, EYE_PER), hover(t))
}

const IDLES_FOR: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Idle {
    moved: f64,
    at: Option<f64>,
    rests: bool,
}

impl Idle {
    fn step(self, now: f64, untouched: Duration) -> Idle {
        let tired = untouched >= IDLES_FOR;
        let passed = self.at.map_or(0., |at| (now - at).max(0.));
        let mut next = Idle {
            at: Some(now),
            rests: self.rests && tired,
            ..self
        };
        if self.rests {
            return next;
        }
        next.moved += passed;
        let turn = f64::from(HOVER_HALF);
        let turned = (next.moved / turn).floor() * turn;
        if tired && turned > self.moved {
            (next.moved, next.rests) = (turned, true);
        }
        next
    }
}

const W_STILL: f32 = 0.6;
const W_BACK: f32 = 0.7;
const W_OUT: f32 = 0.36;
const W_WAIT: f32 = 0.25;
const W_GROW: f32 = 0.9;
const BACK_DIP: f32 = 14.;
const BACK_TURN: f32 = -10.;
const EYE_BIG: f32 = 1.8;
const TURN_SECS: [f32; 9] = [1.5, 1.5, 1., 2., 1.5, 1.5, 1., 2., 2.];
const TURN_MOVE: f32 = 0.74;
const SPLIT_PLAN: [(usize, usize); 3] = [(1, 8), (2, 6), (3, 5)];
const EYE_BOX: [f32; 3] = [283.6, 214.7, 73.];
const PANE_R: f32 = 15.;
const SPLIT_GAP: f32 = 15.;
const PANE_FIT: f32 = 8.;
const SPLIT_SWELL: f32 = 8.;
const EYE_HOME: f32 = 0.5;
const BODY_AFTER: f32 = 0.3;
const GLOW_HOLD: f32 = 1.2;
const GLOW_FADE: f32 = 0.5;
const GLOW_BLUR: f32 = 0.03;
const GLOW_ALPHA: f32 = 0.4;
const BODY_GROW: f32 = 1.6;
pub const BACK_SECS: f32 = BODY_AFTER + BODY_GROW + 0.6;

fn quint(p: f32) -> f32 {
    1. - (1. - clamp01(p)).powi(5)
}

fn swell(x: f32) -> f32 {
    if x.is_nan() || x >= 1. || x < 0.12 {
        0.
    } else {
        (PI * (x - 0.12) / 0.88).sin().powf(1.6)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    deg: f32,
    size: f32,
    step: f32,
    turn: usize,
    change: f32,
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

fn pane_outline(x: f32, y: f32, w: f32, h: f32, turn: f32) -> Vec<Pt> {
    const ARC: usize = 6;
    let r = PANE_R.min(0.28 * w.min(h));
    let c = [x + w / 2., y + h / 2.];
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkEnd {
    deg: f32,
    size: f32,
    splits: [f32; 3],
}

fn work_eye(t: f32) -> (Turn, f32, f32) {
    let tt = t - W_STILL - W_BACK;
    if tt < 0. {
        return (work_turn(0.), 1., 0.);
    }
    let grown = glide((tt - W_OUT - W_WAIT) / W_GROW);
    let w = work_turn(tt - W_OUT - W_WAIT);
    (w, w.size * (1. + (EYE_BIG - 1.) * grown), grown)
}

pub fn work_end(t: f32) -> WorkEnd {
    let (w, size, _) = work_eye(t.max(0.));
    WorkEnd {
        deg: w.deg,
        size,
        splits: split_steps(&w),
    }
}

fn about_eye(outline: Vec<Pt>, deg: f32, k: f32) -> Vec<Pt> {
    outline
        .into_iter()
        .map(|p| place(p, EYE_C, deg, k, [0., 0.]))
        .collect()
}

fn eye_pose(
    body: Vec<Pt>,
    colours: Carried,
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
        colours,
    }
}

pub fn work_pose(t: f32) -> MarkPose {
    let t = t.max(0.);
    let (w, size, grown) = work_eye(t);
    let turning = 1. + 0.10 * swell(w.step);
    let bulge = SPLIT_SWELL * swell(w.step);
    let pane_turn = if (w.turn == 4 || w.turn == 5) && w.step < 1. {
        w.moved
    } else {
        0.
    };
    let panes = split_panes(split_steps(&w), bulge, pane_turn);
    if t < W_STILL + W_BACK {
        let e = glide((t - W_STILL) / W_BACK);
        let body = BODY
            .iter()
            .map(|&p| place(p, RING, BACK_TURN * e, 1., [0., BACK_DIP * e / SVG]))
            .collect();
        let colours = Carried::round_the_ring(BACK_TURN * e, BACK_DIP * e / SVG);
        return eye_pose(body, colours, 1., panes, w.deg, size * turning, grown);
    }
    let c = clamp01((t - W_STILL - W_BACK) / W_OUT);
    let e = c * c;
    let tail = TAIL.0 + (TAIL.1 - TAIL.0) * e;
    let k = Frame {
        head: 1000.,
        tail,
        rot: BACK_TURN + (170. - BACK_TURN) * e,
        scale: 1. - 0.15 * e,
        grow: BUD_CENTRES_DEG.map(|u| 1. - smooth(clamp01((tail - (u - 46.)) / 24.))),
        alpha: 1. - smooth(clamp01((e - 0.8) / 0.2)),
    };
    let dy = BACK_DIP * (1. - smooth(clamp01(c / 0.35))) / SVG;
    let body = body_points(&k, &k.grow, |p| [p[0], p[1] + dy]);
    let colours = Carried::round_the_ring(k.rot, dy);
    eye_pose(body, colours, k.alpha, panes, w.deg, size * turning, grown)
}

pub fn back_pose(tb: f32, end: &WorkEnd) -> MarkPose {
    let tb = tb.max(0.);
    let e = glide(tb / EYE_HOME);
    let k = appear((tb - BODY_AFTER).max(0.), -180., 0., 0.6);
    let body = body_points(&k, &k.grow, |p| p);
    let alpha = if tb < BODY_AFTER { 0. } else { k.alpha };
    let colours = Carried::round_the_ring(k.rot, 0.);
    let glow = 1. - glide((tb - BODY_AFTER - GLOW_HOLD) / GLOW_FADE);
    if e >= 1. {
        return MarkPose {
            body,
            pane: PANE.to_vec(),
            body_alpha: alpha,
            panes: Vec::new(),
            glow,
            colours,
        };
    }
    let home = (end.deg / 90.).round() * 90.;
    let panes = split_panes(end.splits.map(|v| v * (1. - e)), 0., 0.);
    let deg = end.deg + (home - end.deg) * e;
    let size = end.size + (1. - end.size) * e;
    eye_pose(body, colours, alpha, panes, deg, size, glow)
}

#[derive(Default)]
struct Cuts {
    body: Option<Triangles>,
    sliced: LastSliced,
}

#[derive(IntoElement, Clone)]
pub struct Mark {
    size: Rems,
    body: BodyFill,
    pane: Hsla,
    pose: Option<MarkPose>,
}

pub fn mark(size: Rems) -> Mark {
    let (body, pane) = BodyFill::of(AgentLook::Claude);
    Mark {
        size,
        body,
        pane,
        pose: None,
    }
}

impl Mark {
    pub fn of(mut self, agent: AgentLook) -> Self {
        (self.body, self.pane) = BodyFill::of(agent);
        self
    }
    pub fn body(mut self, c: Hsla) -> Self {
        self.body = BodyFill::Plain(c);
        self
    }
    pub fn pane(mut self, c: Hsla) -> Self {
        self.pane = c;
        self
    }
    pub fn mono(self, c: Hsla) -> Self {
        self.body(c).pane(c)
    }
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
            move |bounds, _, window, _| self.paint(bounds, &mut Cuts::default(), window),
        )
        .size(size)
        .flex_none()
    }
}

thread_local! {
    static RESTING: RefCell<Kept<Piece>> = const { RefCell::new(Kept::new()) };
}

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

pub(crate) const CUT_AT: f32 = 64.;

fn resting(piece: Piece, k: f32, c: Point<Pixels>) -> Option<Path<Pixels>> {
    RESTING.with_borrow_mut(|kept| {
        let cut = || Some((piece, filled(piece.outlines(), CUT_AT, Point::default())?));
        let path = kept.path(|of| *of == piece, cut)?;
        Some(path.resized(k / CUT_AT).moved(c))
    })
}

fn bulges(outline: &[Pt]) -> bool {
    let n = outline.len();
    let turns = (0..n).map(|i| {
        let [a, b, c] = [0, 1, 2].map(|on| outline[(i + on) % n]);
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
    });
    let (least, most) = turns.fold((0f32, 0f32), |(l, m), t| (l.min(t), m.max(t)));
    least > -1e-6 || most < 1e-6
}

pub(crate) fn body(
    outline: &[Pt],
    k: f32,
    c: Point<Pixels>,
    cut: &mut Option<Triangles>,
) -> Option<Path<Pixels>> {
    let at = |p: &Pt| c + point(px(p[0] * k), px(p[1] * k));
    let points: Vec<_> = outline.iter().map(at).collect();
    if let Some(path) = cut.as_ref().and_then(|cut| cut.fill(&points)) {
        return Some(path);
    }
    *cut = Triangles::of(&points);
    match cut {
        Some(cut) => cut.fill(&points),
        None => filled(&[outline], k, c),
    }
}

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
    pub fn moving(self, pose: impl Fn(f64) -> (Option<MarkPose>, bool) + 'static) -> Live {
        let size = self.size;
        let start = Instant::now();
        let cuts = RefCell::new(Cuts::default());
        live(move |bounds, window, _| {
            let (pose, moves) = pose(start.elapsed().as_secs_f64());
            (self.clone().pose(pose)).paint(bounds, &mut cuts.borrow_mut(), window);
            if moves {
                window.request_animation_frame();
            }
        })
        .size(size)
        .flex_none()
    }

    pub fn idling(self, idle: Rc<Cell<Idle>>) -> Live {
        let size = self.size;
        let cuts = RefCell::new(Cuts::default());
        live(move |bounds, window, _| {
            let now = crate::motion::now_ms() / 1e3;
            let step = idle.get().step(now, window.untouched_for());
            idle.set(step);
            let pose = idle_pose(step.moved as f32);
            (self.clone().pose(Some(pose))).paint(bounds, &mut cuts.borrow_mut(), window);
            if step.rests {
                window.animate_after_input();
            } else {
                window.request_animation_frame();
            }
        })
        .size(size)
        .flex_none()
    }

    fn paint(&self, bounds: Bounds<Pixels>, cuts: &mut Cuts, window: &mut Window) {
        if matches!(self.body, BodyFill::Sliced(_)) {
            window.paint_layer(bounds, |window| self.paint_pieces(bounds, cuts, window));
        } else {
            self.paint_pieces(bounds, cuts, window);
        }
    }

    fn paint_pieces(&self, bounds: Bounds<Pixels>, cuts: &mut Cuts, window: &mut Window) {
        let k = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
        let c = bounds.center();
        let at = |p: &Pt| point(c.x + px(p[0] * k), c.y + px(p[1] * k));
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
                let Cuts { body: cut, sliced } = cuts;
                match self.body {
                    _ if p.body_alpha <= 0. => {}
                    BodyFill::Plain(colour) => {
                        if let Some(path) = body(&p.body, k, c, cut) {
                            window.paint_path(path, colour.opacity(p.body_alpha));
                        }
                    }
                    BodyFill::Sliced(look) => {
                        for slice in sliced.slices(look, &p.body, p.colours, cut) {
                            let (path, colour) = slice.placed(c, k);
                            window.paint_path(path, colour.opacity(p.body_alpha));
                        }
                    }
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
                let pieces: &[(Piece, Hsla)] = match self.body {
                    BodyFill::Plain(body) if body == self.pane => &[(Piece::Whole, body)],
                    BodyFill::Plain(body) => &[(Piece::Body, body), (Piece::Pane, self.pane)],
                    BodyFill::Sliced(look) => {
                        look.resting(|slices| {
                            for (path, colour) in slices.iter().map(|s| s.placed(c, k)) {
                                window.paint_path(path, colour);
                            }
                        });
                        &[(Piece::Pane, self.pane)]
                    }
                };
                for &(piece, colour) in pieces {
                    if let Some(path) = resting(piece, k, c) {
                        window.paint_path(path, colour);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl MarkPose {
        fn rest() -> Self {
            MarkPose {
                body: BODY.to_vec(),
                pane: PANE.to_vec(),
                body_alpha: 1.,
                panes: Vec::new(),
                glow: 0.,
                colours: Carried::round_the_ring(0., 0.),
            }
        }
    }

    impl WorkEnd {
        fn rest() -> Self {
            WorkEnd {
                deg: 0.,
                size: 1.,
                splits: [0.; 3],
            }
        }
    }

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
    fn the_triangles_of_a_moving_body_fill_it_and_the_idle_ones_last() {
        let c = point(px(823.), px(386.));
        let area = |path: Path<Pixels>| -> f32 {
            let corners: Vec<_> = path.corners().collect();
            let twice = |&[a, b, c]: &[Point<Pixels>; 3]| {
                let ([ab, ac], f) = ([b - a, c - a], |v: Pixels| f32::from(v));
                f(ab.x) * f(ac.y) - f(ab.y) * f(ac.x)
            };
            let areas = corners.as_chunks().0.iter().map(|t| twice(t).abs());
            areas.sum::<f32>() / 2.
        };
        let back = |t| back_pose(t, &WorkEnd::rest());
        let poses: [(&dyn Fn(f32) -> MarkPose, f32); 4] = [
            (&idle_pose, 10.),
            (&|t| launch_pose(t, t), NEXT_SPIN + SPIN),
            (&work_pose, 2.),
            (&back, BACK_SECS),
        ];
        let cuts = poses.map(|(pose, secs)| {
            let (mut cut, mut cuts) = (None, 0);
            for t in (0..(secs * 60.) as usize).map(|i| i as f32 / 60.) {
                let (outline, last) = (pose(t).body, cut.clone());
                let filled = area(filled(&[&outline], 23., c).unwrap());
                let kept = area(body(&outline, 23., c, &mut cut).unwrap());
                assert!((kept - filled).abs() < 0.1, "at {t}: {kept}, not {filled}");
                cuts += usize::from(cut != last);
            }
            cuts
        });
        assert!(cuts[0] < 10, "cut {} times in 600 frames", cuts[0]);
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
    fn a_launch_is_one_spin_and_one_turn_of_the_eye_as_on_the_page() {
        assert!((ONE_SPIN - 2.7).abs() < 1e-5 && (NEXT_SPIN - 2.8).abs() < 1e-5);
        assert_eq!(launch(0., 0.).body_alpha, 0.);
        assert_eq!((frame(0.).rot, frame(1.3).rot), (-180., 0.));
        assert!(farthest(&launch(EYE_FIRST, 0.).pane, &PANE) < 1e-4);
        assert!((eye_spin(ONE_SPIN - EYE_FIRST, SPIN).0 - 90.).abs() < 1e-2);
        let end = launch(ONE_SPIN, 0.);
        assert!(farthest(&end.body, &BODY) < 0.02);
        assert_eq!(end.body_alpha, 1.);
        assert!(off(&end.pane, &PANE) < 0.03, "a quarter lands square");
    }

    #[test]
    fn a_longer_launch_spins_on_without_a_jump() {
        for spin in 0..3 {
            let t = NEXT_SPIN + spin as f32 * SPIN;
            let (before, after) = (launch(t - 1e-3, 0.), launch(t + 1e-3, 0.));
            let most = farthest(&before.body, &after.body);
            assert!(most < 0.02, "{most}");
            assert!(farthest(&before.pane, &after.pane) < 1e-3);
            assert_eq!((before.body_alpha, after.body_alpha), (1., 1.));
            let hidden = [t + VANISH - 1e-3, t + VANISH + 1e-3];
            assert!(hidden.iter().all(|&t| launch(t, 0.).body_alpha < 0.02));
            assert!(farthest(&launch(t + VANISH - 0.1, 0.).body, &BODY) > 0.3);
        }
    }

    #[test]
    fn a_launch_ends_only_at_a_rest() {
        let near = |t: f32, rest: f32| {
            let got = rest_after(t);
            assert!((got - rest).abs() < 1e-3, "{t}: {got}, not {rest}");
        };
        near(0., 2.7);
        for (t, rest) in [(2.6, 2.7), (2.75, 2.75), (2.85, 5.35), (5.3, 5.35)] {
            near(t, rest);
            near(t + SPIN, rest + SPIN);
        }
        for i in 0..2000 {
            let t = i as f32 * 0.01;
            let rest = rest_after(t);
            assert!(rest >= t && rest - t <= ONE_SPIN, "{t}: {rest}");
            assert!(farthest(&launch(rest, 0.).body, &BODY) < 0.03, "{t}");
            assert!(off(&launch(rest, 0.).pane, &PANE) < 0.03, "{t}");
        }
    }

    #[test]
    fn the_launch_stays_in_the_box() {
        for i in 0..100 {
            let p = launch_pose(i as f32 * 0.1, i as f32 * 0.1);
            for q in p.body.iter().chain(&p.pane) {
                assert!(
                    q[0].is_finite() && q[0].abs() < 1.5 && q[1].abs() < 1.5,
                    "{i} {q:?}"
                );
            }
        }
    }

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
        for t in [3., 7.3, 11.9] {
            let (a, b) = (work_end(intro + t), work_end(intro + t + round));
            assert_eq!(a.splits, b.splits);
            assert!((b.deg - a.deg - 9. * 90.).abs() < 1e-2, "{a:?} {b:?}");
            assert_eq!(work_pose(intro + t + round).body_alpha, 0.);
        }
        for i in 0..120 {
            let t = intro + W_GROW + i as f32 * 0.5;
            assert_ne!(work_end(t).deg, work_end(t + 1.).deg, "{t}");
        }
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
        let at: f32 = TURN_SECS[..4].iter().sum::<f32>() + 0.5;
        let p = work_pose(intro + at);
        assert_eq!(1 + p.panes.len(), 4);
        assert_eq!(work_end(intro + at).splits, [1.; 3]);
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

    #[test]
    fn the_idle_mark_rests_at_a_turn_and_goes_on_from_there() {
        let (frame, used) = (1. / 60., Duration::ZERO);
        let mut idle = Idle::default();
        let mut now = 7.;
        let mut step = |untouched: Duration, passed: f64| {
            now += passed;
            let was = idle.moved;
            idle = idle.step(now, untouched);
            (idle, idle.moved - was)
        };
        for _ in 0..200 {
            assert!(!step(used, frame).0.rests);
        }
        let mut frames = 0;
        while !step(IDLES_FOR, frame).0.rests {
            frames += 1;
            assert!(frames < 90, "it rests at the next turn");
        }
        let (rests, _) = step(IDLES_FOR, 3600.);
        assert_eq!(rests.moved, 4.5);
        let (woken, moved) = step(used, 0.5);
        assert_eq!((woken.rests, moved), (false, 0.), "no jump");
        let (_, moved) = step(used, frame);
        assert!((moved - frame).abs() < 1e-9, "{moved}");
    }
}
