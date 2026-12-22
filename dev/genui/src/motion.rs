//! The one animation layer. It keeps every node's moving state between trees, matched by key path:
//! a node that stays glides to its new place, a new one comes in, one that left fades.
//!
//! All movement is the same critically damped spring. It is linear, so things laid out relative to
//! each other (an edge and the boxes it joins) stay attached on every frame, and a new target
//! mid-flight bends the path without a jump in position or speed.
//!
//! A figure with a `play` is the exception: it is laid out once, and its parts come in at their
//! cues, in place. One figure is drawn at a time.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::build::HOLD;
use crate::node::{Cue, Enter, Kind, Node, P};
use crate::score::{EASE, TEMPO};

/// Spring rate (1/s): about 90% there in 300 ms.
pub const RATE: f32 = 13.;
/// Seconds a node that left takes to fade.
const LEAVE: f32 = 0.14;
/// Seconds between things that arrive in the same delta, so a chunk still reads as a flow.
const STAGGER: f32 = 0.014;
const STAGGER_MAX: f32 = 0.22;
const RISE: f32 = 6.;
/// Seconds from the last word of a drawn figure to its first stroke.
const LEAD: f32 = 0.06;
/// Seconds a drawing starts before the one ahead of it ends: one comes to rest while the other
/// comes up to speed.
const OVERLAP: f32 = EASE;
/// Seconds from now all that waits should be drawn in; what does not fit is drawn faster, up to a
/// limit.
const PATIENCE: f32 = 3.2 * TEMPO;

#[derive(Debug, Clone, Copy, Default)]
pub struct Spring {
    pub at: f32,
    v: f32,
    pub to: f32,
}

impl Spring {
    pub fn rest(at: f32) -> Self {
        Self { at, v: 0., to: at }
    }
    /// Exact for any `dt`, so a slow frame can't overshoot.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.at == self.to && self.v == 0. {
            return false;
        }
        let d = self.at - self.to;
        let k = self.v + RATE * d;
        let e = (-RATE * dt).exp();
        self.at = self.to + (d + k * dt) * e;
        self.v = (self.v - RATE * k * dt) * e;
        let small = (self.to.abs() * 1e-5).max(0.004);
        if (self.at - self.to).abs() < small && self.v.abs() < small * 20. {
            *self = Self::rest(self.to);
        }
        true
    }
}

struct Live {
    x: Spring,
    y: Spring,
    w: Spring,
    h: Spring,
    /// 0 → 1 as it comes in: opacity, and how much of a line is drawn.
    show: Spring,
    value: Spring,
    pts: Vec<(Spring, Spring)>,
    wait: f32,
    /// How fast `show` runs: a long curve takes a little longer to draw.
    pace: f32,
    /// How fast its width runs: a panel that grows out of a small outline must not cut off its title.
    widen: f32,
    seen: u64,
    /// When the figure that starts here begins, and how long it takes.
    begin: Option<(f32, f32)>,
    /// Its moment in the drawing it is part of.
    beat: Option<(Drawing, Cue)>,
    /// Its place on screen when it does not follow its panel: ink stays where it is put while the
    /// panel under it still settles.
    fixed: Option<(Spring, Spring)>,
}

/// A figure being drawn: when it begins and how long it takes, s.
#[derive(Clone)]
struct Drawing {
    begin: f32,
    secs: f32,
    clock: Arc<[f32]>,
}

/// Where a visited node hangs.
#[derive(Clone, Default)]
struct Under {
    id: u64,
    slot: Option<usize>,
    /// Its place on screen now.
    at: P,
    /// Where that place will be.
    to: P,
    drawing: Option<Drawing>,
    /// Somewhere in a panel.
    panel: bool,
    /// Straight under the node with the `play`.
    first: bool,
    /// A chart's dot that is already there: its line comes out of it. Place and speed.
    dot: Option<(P, P)>,
}

/// 0..1 of a cue at a time.
fn progress((d, c): &(Drawing, Cue), now: f32) -> f32 {
    let u = ((now - d.begin) / d.secs).clamp(0., 1.);
    if u >= 1. {
        return 1.;
    }
    let clock = &d.clock;
    let at = u * (clock.len() - 1) as f32;
    let i = at as usize;
    let t = clock[i] + (clock[i + 1] - clock[i]) * at.fract();
    ((t - c.at) / c.dur.max(1e-4)).clamp(0., 1.)
}

pub fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

struct Flying {
    to: P,
    off: P,
    v: P,
}

/// What the `y` spring holds: the edge a node stands on, so a growing bar never leaves its axis.
fn stands(n: &Node) -> f32 {
    if n.enter == Enter::GrowUp {
        n.y + n.h
    } else {
        n.y
    }
}

fn id_of(parent: u64, key: &str) -> u64 {
    let mut h = DefaultHasher::new();
    (parent, key).hash(&mut h);
    h.finish()
}

struct Slot {
    id: u64,
    parent: Option<usize>,
    kind: Kind,
    enter: Enter,
    clip: bool,
}

/// A node as it is on this frame, in absolute px.
#[derive(Debug, Clone)]
pub struct Drawn {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub alpha: f32,
    /// 0..1: how much of a line is drawn.
    pub show: f32,
    /// Part of a drawing: it comes in where it stays.
    pub placed: bool,
    /// Speed, px a second.
    pub v: P,
    pub kind: Kind,
    /// x, y, w, h it must stay inside.
    pub clip: Option<[f32; 4]>,
}

#[derive(Default)]
pub struct Motion {
    live: HashMap<u64, Live>,
    slots: Vec<Slot>,
    ghosts: Vec<(Drawn, f32)>,
    round: u64,
    now: f32,
    /// When the last drawing ends.
    busy: f32,
    /// Outlines that leave with this tree: what comes in their place starts from them.
    holds: Vec<(Drawn, bool)>,
    /// The tree's target size.
    pub size: P,
    /// No animation at all (`CLERSE_NO_MOTION`).
    pub still: bool,
}

impl Motion {
    /// Aim at a new tree.
    pub fn aim(&mut self, root: &Node) {
        self.round += 1;
        // Only what is in the tree: a ghost taken for a node that left would double on every delta.
        let mut before = self.frame();
        before.truncate(self.slots.len());
        let mut ids = HashSet::new();
        collect(root, 0, &mut ids);
        self.holds = before
            .iter()
            .filter(|d| matches!(d.kind, Kind::Outline) && !ids.contains(&d.id))
            .map(|d| (d.clone(), false))
            .collect();
        self.slots.clear();
        self.size = (root.w, root.h);
        let mut fresh = 0;
        self.visit(root, Under::default(), &mut fresh, &[]);
        let round = self.round;
        self.live.retain(|_, l| l.seen == round);
        // Back before it had faded: it goes on from there, instead of a second copy coming in.
        let live = &mut self.live;
        self.ghosts.retain(|(d, left)| {
            let Some(l) = live.get_mut(&d.id) else {
                return true;
            };
            if l.show.at < d.alpha * left {
                l.show.at = d.alpha * left;
                l.wait = 0.;
            }
            false
        });
        if !self.still {
            let live = &self.live;
            let gone = before
                .into_iter()
                .filter(|d| d.alpha > 0.02 && !live.contains_key(&d.id))
                .filter(|d| !self.holds.iter().any(|h| h.1 && h.0.id == d.id))
                .map(|d| (d, 1.));
            self.ghosts.extend(gone);
        }
    }

    /// `flying`: what this node's older siblings still have to go, and where they are going.
    fn visit(&mut self, n: &Node, up: Under, fresh: &mut u32, flying: &[Flying]) {
        let id = id_of(up.id, &n.key);
        // Drawn in place: it does not come along with its neighbours.
        let placed = up.drawing.is_some() || n.play.is_some();
        let flying = if placed { &[] } else { flying };
        let from = self.start(n, id, &up);
        let pts: &[P] = match &n.kind {
            Kind::Line { pts, .. } | Kind::Poly { pts, .. } => pts,
            _ => &[],
        };
        let value = if let Kind::Num { value, .. } = n.kind {
            value as f32
        } else {
            0.
        };
        let still = self.still;
        let (round, now, busy) = (self.round, self.now, &mut self.busy);
        let l = self.live.entry(id).or_insert_with(|| {
            let drawable = !matches!(n.kind, Kind::Group);
            let wait = if placed || from.is_some() {
                0.
            } else {
                (*fresh as f32 * STAGGER).min(STAGGER_MAX)
            };
            if drawable && !placed {
                *fresh += 1;
            }
            let (mut y, mut w, mut h) = (stands(n), n.w, n.h);
            match n.enter {
                Enter::Rise if !placed => y += RISE,
                Enter::GrowX => w = 0.,
                Enter::GrowUp => h = 0.,
                Enter::Rise
                | Enter::Fade
                | Enter::Pop
                | Enter::Draw
                | Enter::Trace
                | Enter::Tip => {}
            }
            // It joins in flight: as far from its place, and as fast, as the sibling nearest to
            // it, so what is drawn together moves together.
            let near = |x: f32, y: f32| {
                let d = |f: &Flying| (f.to.0 - x).powi(2) + (f.to.1 - y).powi(2);
                flying.iter().min_by(|a, b| d(a).total_cmp(&d(b)))
            };
            let join = |at: P, from: P| match near(from.0, from.1) {
                Some(f) => (
                    Spring {
                        at: at.0 + f.off.0,
                        v: f.v.0,
                        to: at.0,
                    },
                    Spring {
                        at: at.1 + f.off.1,
                        v: f.v.1,
                        to: at.1,
                    },
                ),
                None => (Spring::rest(at.0), Spring::rest(at.1)),
            };
            // What grows up stands on an axis: it never leaves it for a gridline on the move.
            let stands_still = n.enter == Enter::GrowUp;
            // A line's points each follow what they touch; the line's own place then stays put.
            let (sx, sy) = if pts.is_empty() {
                join((n.x, y), (n.x + n.w / 2., n.y + n.h / 2.))
            } else {
                (Spring::rest(n.x), Spring::rest(y))
            };
            let mut l = Live {
                x: sx,
                y: if stands_still { Spring::rest(y) } else { sy },
                w: Spring::rest(w),
                h: Spring::rest(h),
                // A group is only a place: what is in it comes in on its own.
                show: Spring::rest(if drawable { 0. } else { 1. }),
                value: Spring::rest(0.),
                pts: if let Some((c, v)) = up.dot {
                    let from = |at: f32, v: f32, to: f32| Spring { at, v, to };
                    pts.iter()
                        .map(|p| (from(c.0 - n.x, v.0, p.0), from(c.1 - n.y, v.1, p.1)))
                        .collect()
                } else if matches!(n.enter, Enter::Draw | Enter::Trace) {
                    pts.iter()
                        .map(|p| join(*p, (n.x + p.0, n.y + p.1)))
                        .collect()
                } else {
                    // A shape, not a connection: it keeps its form.
                    let from = pts.first().map_or((0., 0.), |p| (n.x + p.0, n.y + p.1));
                    pts.iter().map(|p| join(*p, from)).collect()
                },
                wait: if drawable { wait } else { 0. },
                pace: if n.enter == Enter::Trace { 0.7 } else { 1. },
                widen: 1.,
                seen: 0,
                begin: None,
                beat: None,
                fixed: None,
            };
            if let Some([x, y, w, h, show]) = from {
                (l.x, l.y) = (Spring::rest(x), Spring::rest(y));
                (l.w, l.h) = (Spring::rest(w), Spring::rest(h));
                l.show = Spring::rest(show);
                l.widen = if w < n.w * 0.5 { 2.5 } else { 1. };
            }
            l
        });
        l.seen = round;
        let drawing = match &n.play {
            Some(play) => {
                let (begin, secs) = *l.begin.get_or_insert_with(|| {
                    let begin = (now + LEAD).max(*busy - OVERLAP);
                    // With several waiting, the later ones hurry.
                    let left = (PATIENCE - (begin - now)).max(play.secs * 0.6);
                    let secs = play.secs.min(left);
                    *busy = begin + secs;
                    (begin, secs)
                });
                Some(Drawing {
                    begin,
                    secs,
                    clock: play.clock.clone(),
                })
            }
            None => up.drawing.clone(),
        };
        l.beat = drawing.clone().zip(n.cue);
        (l.x.to, l.y.to, l.w.to, l.h.to) = (n.x, stands(n), n.w, n.h);
        (l.show.to, l.value.to) = (1., value);
        retarget(&mut l.pts, pts);
        if n.snap {
            l.x = Spring::rest(n.x);
            if (l.y.at - n.y).abs() > RISE {
                l.y = Spring::rest(n.y);
            }
        }
        if still {
            l.wait = 0.;
            for s in [
                &mut l.x,
                &mut l.y,
                &mut l.w,
                &mut l.h,
                &mut l.show,
                &mut l.value,
            ] {
                *s = Spring::rest(s.to);
            }
            for p in &mut l.pts {
                *p = (Spring::rest(p.0.to), Spring::rest(p.1.to));
            }
        }
        let to = (up.to.0 + l.x.to, up.to.1 + l.y.to);
        if up.first && !matches!(n.kind, Kind::Outline) {
            let f = l
                .fixed
                .get_or_insert_with(|| (Spring::rest(to.0), Spring::rest(to.1)));
            (f.0.to, f.1.to) = to;
            if still {
                *f = (Spring::rest(to.0), Spring::rest(to.1));
            }
        }
        let mut below = Under {
            id,
            slot: Some(self.slots.len()),
            at: (up.at.0 + l.x.at, up.at.1 + l.y.at),
            to,
            drawing,
            panel: up.panel || n.clip,
            first: n.play.is_some(),
            dot: None,
        };
        self.slots.push(Slot {
            id,
            parent: up.slot,
            kind: n.kind.clone(),
            enter: n.enter,
            clip: n.clip,
        });
        let mut flying: Vec<Flying> = Vec::new();
        if !still
            && n.children
                .iter()
                .any(|c| !self.live.contains_key(&id_of(id, &c.key)))
        {
            for c in &n.children {
                let Some(l) = self.live.get(&id_of(id, &c.key)) else {
                    continue;
                };
                if c.snap {
                    continue;
                }
                match &c.kind {
                    Kind::Line { pts, .. } | Kind::Poly { pts, .. } if pts.len() == l.pts.len() => {
                        flying.extend(pts.iter().zip(&l.pts).map(|(p, s)| Flying {
                            to: (c.x + p.0, c.y + p.1),
                            off: (s.0.at - p.0, s.1.at - p.1),
                            v: (s.0.v, s.1.v),
                        }));
                    }
                    Kind::Line { .. } | Kind::Poly { .. } => {}
                    _ => flying.push(Flying {
                        to: (c.x + c.w / 2., c.y + c.h / 2.),
                        off: (l.x.at - c.x, l.y.at - stands(c)),
                        v: (l.x.v, l.y.v),
                    }),
                }
            }
        }
        for (i, c) in n.children.iter().enumerate() {
            below.dot = n
                .children
                .get(i + 1)
                .filter(|d| c.enter == Enter::Trace && d.enter == Enter::Tip)
                .and_then(|d| Some((d, self.live.get(&id_of(id, &d.key))?)))
                .map(|(d, l)| {
                    let at = (l.x.at + d.w / 2., l.y.at + d.h / 2.);
                    (at, (l.x.v, l.y.v))
                });
            self.visit(c, below.clone(), fresh, &flying);
        }
    }

    /// Where a new node starts when it comes in for an outline that leaves: a panel takes over the
    /// one that held its place, the parts of a row split it between them. x, y, w, h, opacity.
    fn start(&mut self, n: &Node, id: u64, up: &Under) -> Option<[f32; 5]> {
        if self.holds.is_empty() || self.still || self.live.contains_key(&id) {
            return None;
        }
        let far = |i: &usize| (self.holds[*i].0.y - up.at.1 - n.y).abs();
        let near = (0..self.holds.len()).min_by(|a, b| far(a).total_cmp(&far(b)));
        let i = if matches!(n.kind, Kind::Outline) {
            // In a panel that took the outline over there is nothing to grow out of.
            near.filter(|_| !up.panel)
        } else if n.clip {
            let own = id_of(up.id, HOLD);
            // Its own, or that of the row it is one of.
            let own = self.holds.iter().position(|h| h.0.id == own);
            own.or(near.filter(|i| far(i) < 12.))
        } else {
            None
        }?;
        let near = far(&i) < 12.;
        let (d, taken) = &mut self.holds[i];
        let again = std::mem::replace(taken, true);
        let full = self.live.get(&d.id).map_or(d.w, |l| l.w.to).max(1.);
        if near && n.w < full * 0.9 {
            // One of a row: its share of the outline as wide as that is by now.
            let k = d.w / full;
            let x = d.x + (up.at.0 + n.x - d.x) * k;
            return Some([x - up.at.0, d.y - up.at.1, n.w * k, d.h, d.alpha]);
        }
        let show = if again { d.alpha * 0.5 } else { d.alpha };
        Some([d.x - up.at.0, d.y - up.at.1, d.w, d.h, show])
    }

    /// Advance; `true` while anything still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        self.now += dt;
        let mut moving = self.now < self.busy;
        for l in self.live.values_mut() {
            if l.wait > 0. {
                l.wait -= dt;
                moving = true;
                // Its place keeps up with its neighbours; only its coming in waits.
                for s in [&mut l.x, &mut l.y]
                    .into_iter()
                    .chain(l.pts.iter_mut().flat_map(|p| [&mut p.0, &mut p.1]))
                {
                    s.step(dt);
                }
                continue;
            }
            for s in [&mut l.x, &mut l.y, &mut l.h, &mut l.value] {
                moving |= s.step(dt);
            }
            moving |= l.w.step(dt * l.widen);
            moving |= l.show.step(dt * l.pace);
            for s in l.fixed.iter_mut().flat_map(|f| [&mut f.0, &mut f.1]) {
                moving |= s.step(dt);
            }
            for p in &mut l.pts {
                moving |= p.0.step(dt) | p.1.step(dt);
            }
        }
        self.ghosts.retain_mut(|(d, left)| {
            *left -= dt / LEAVE;
            // It coasts to a stop while it fades.
            let (dx, dy) = (d.v.0 * dt * left.max(0.), d.v.1 * dt * left.max(0.));
            (d.x, d.y) = (d.x + dx, d.y + dy);
            if let Kind::Line { pts, .. } | Kind::Poly { pts, .. } = &mut d.kind {
                pts.iter_mut().for_each(|p| *p = (p.0 + dx, p.1 + dy));
            }
            *left > 0.
        });
        moving || !self.ghosts.is_empty()
    }

    /// Everything as it is now, in paint order.
    pub fn frame(&self) -> Vec<Drawn> {
        let mut out: Vec<Drawn> = Vec::with_capacity(self.slots.len() + self.ghosts.len());
        for s in &self.slots {
            let l = &self.live[&s.id];
            let (px, py, pa, pclip, pv) = s.parent.map_or((0., 0., 1., None, (0., 0.)), |i| {
                let p = &out[i];
                // What is written in a box that grows in does not shift with its corner.
                let in_box = p.placed && matches!(p.kind, Kind::Rect { .. });
                let shift = if in_box {
                    let l = &self.live[&p.id];
                    ((l.w.at - p.w) / 2., (l.h.at - p.h) / 2.)
                } else {
                    (0., 0.)
                };
                (
                    p.x - shift.0,
                    p.y - shift.1,
                    p.alpha,
                    if self.slots[i].clip {
                        inside(p.clip, p)
                    } else {
                        p.clip
                    },
                    p.v,
                )
            });
            let beat = l.beat.as_ref().map(|b| (progress(b, self.now), b.1.out));
            let come = match beat {
                Some((t, true)) => l.show.at.clamp(0., 1.) * (1. - t),
                Some((t, false)) => smooth(t),
                None => l.show.at.clamp(0., 1.),
            };
            let show = if self.still && beat.is_some() {
                f32::from(!l.beat.as_ref().is_some_and(|b| b.1.out))
            } else {
                come
            };
            let (mut x, mut y, mut w, mut h) = (px + l.x.at, py + l.y.at, l.w.at, l.h.at);
            if let Some(f) = &l.fixed {
                (x, y) = (f.0.at, f.1.at);
            }
            if s.enter == Enter::GrowUp {
                y -= h;
            }
            if s.enter == Enter::Tip
                && let Some(Drawn {
                    kind: Kind::Line { pts, .. },
                    show,
                    ..
                }) = out.last()
            {
                let tip = along(pts, length(pts) * show);
                (x, y) = (tip.0 - w / 2., tip.1 - h / 2.);
            }
            if matches!(s.enter, Enter::Pop | Enter::Tip) {
                let k = 0.9 + 0.1 * show;
                (x, y) = (x + w * (1. - k) / 2., y + h * (1. - k) / 2.);
                (w, h) = (w * k, h * k);
            }
            let mut kind = s.kind.clone();
            match &mut kind {
                Kind::Line { pts, .. } | Kind::Poly { pts, .. } => {
                    *pts = l
                        .pts
                        .iter()
                        .map(|p| (px + l.x.at + p.0.at, py + l.y.at + p.1.at))
                        .collect();
                }
                Kind::Num { value, .. } if l.value.at != l.value.to => *value = l.value.at as f64,
                _ => {}
            }
            // Most of the way early, then easing in: a wire is there before its boxes have faded in.
            let stroke = matches!(kind, Kind::Line { .. });
            let drawn = if let Some((t, _)) = beat.filter(|_| stroke && !self.still) {
                t
            } else if s.enter == Enter::Draw {
                1. - (1. - show).powi(2)
            } else if s.enter == Enter::Trace {
                show
            } else {
                1.
            };
            out.push(Drawn {
                id: s.id,
                x,
                y,
                w,
                h,
                // Ink is there at once; only how far it has got changes.
                alpha: if beat.is_some() && stroke {
                    pa * f32::from(drawn > 0.)
                } else {
                    pa * show
                },
                show: drawn,
                placed: l.beat.is_some(),
                v: (pv.0 + l.x.v, pv.1 + l.y.v),
                kind,
                clip: pclip,
            });
        }
        out.extend(self.ghosts.iter().map(|(d, left)| Drawn {
            alpha: d.alpha * left,
            ..d.clone()
        }));
        out
    }
}

fn collect(n: &Node, parent: u64, out: &mut HashSet<u64>) {
    let id = id_of(parent, &n.key);
    out.insert(id);
    n.children.iter().for_each(|c| collect(c, id, out));
}

fn inside(clip: Option<[f32; 4]>, p: &Drawn) -> Option<[f32; 4]> {
    let c = clip.unwrap_or([-1e6, -1e6, 2e6, 2e6]);
    let (x, y) = (c[0].max(p.x), c[1].max(p.y));
    let (r, b) = ((c[0] + c[2]).min(p.x + p.w), (c[1] + c[3]).min(p.y + p.h));
    Some([x, y, (r - x).max(0.), (b - y).max(0.)])
}

/// Aim a line's points. When their number changed, the line as drawn now is cut into the new
/// number of points first, so it bends into its new shape instead of being swapped.
fn retarget(live: &mut Vec<(Spring, Spring)>, to: &[P]) {
    if live.len() != to.len() {
        if to.len() > live.len() && !live.is_empty() && prefix(live, to) {
            // It only got longer (a chart's next point): the new part leaves from its end, as fast
            // as the end is moving, so a dot that rides on the tip stays on it.
            let last = live[live.len() - 1];
            live.resize(to.len(), last);
        } else {
            let now: Vec<P> = live.iter().map(|p| (p.0.at, p.1.at)).collect();
            let start = if now.is_empty() {
                to.to_vec()
            } else {
                resample(&now, to.len())
            };
            *live = start
                .iter()
                .map(|p| (Spring::rest(p.0), Spring::rest(p.1)))
                .collect();
        }
    }
    for (l, t) in live.iter_mut().zip(to) {
        (l.0.to, l.1.to) = *t;
    }
}

/// Same x for the points both have.
fn prefix(live: &[(Spring, Spring)], to: &[P]) -> bool {
    live.iter().zip(to).all(|(l, t)| (l.0.to - t.0).abs() < 0.5)
}

pub fn length(pts: &[P]) -> f32 {
    pts.windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum()
}

fn resample(pts: &[P], n: usize) -> Vec<P> {
    let total = length(pts);
    (0..n)
        .map(|i| along(pts, total * i as f32 / (n.max(2) - 1) as f32))
        .collect()
}

/// The point `d` px along a polyline.
pub fn along(pts: &[P], mut d: f32) -> P {
    for w in pts.windows(2) {
        let l = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        if d <= l && l > 0. {
            let t = d / l;
            return (
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            );
        }
        d -= l;
    }
    pts.last().copied().unwrap_or_default()
}

/// The part of a polyline between two distances.
pub fn cut(pts: &[P], from: f32, till: f32) -> Vec<P> {
    let mut out = vec![along(pts, from)];
    let mut d = 0.;
    for w in pts.windows(2) {
        d += length(w);
        if d > from && d < till {
            out.push(w[1]);
        }
    }
    out.push(along(pts, till));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_target_mid_flight_keeps_position_and_speed() {
        let mut s = Spring::rest(0.);
        s.to = 100.;
        for _ in 0..6 {
            s.step(1. / 60.);
        }
        let (at, v) = (s.at, s.v);
        s.to = -50.;
        s.step(1e-4);
        assert!((s.at - at).abs() < 0.1 && (s.v - v).abs() < v.abs() * 0.2 + 5.);
        for _ in 0..200 {
            s.step(1. / 60.);
        }
        assert_eq!(s.at, -50.);
    }

    #[test]
    fn what_leaves_fades_once_however_often_the_target_changes() {
        let tree = |n: u32| {
            let mut r = Node::group("r");
            r.push(Node::rect(format!("only in {n}"), 0, 0.).size(10., 10.));
            r
        };
        let mut m = Motion::default();
        for n in 0..200 {
            m.aim(&tree(n));
            m.step(0.02);
            m.step(0.02);
            assert!(m.frame().len() < 12);
        }
    }

    #[test]
    fn an_edge_stays_attached_to_the_box_it_leaves() {
        let tree = |y: f32| {
            let mut r = Node::group("r");
            r.push(Node::rect("box", 0, 0.).at(10., y).size(40., 20.));
            r.push(Node::line("e", vec![(30., y + 20.), (30., 300.)], 0, 1.));
            r
        };
        let mut m = Motion::default();
        m.aim(&tree(0.));
        for _ in 0..60 {
            m.step(1. / 60.);
        }
        m.aim(&tree(120.));
        for _ in 0..60 {
            m.step(1. / 60.);
            let f = m.frame();
            let Kind::Line { pts, .. } = &f[2].kind else {
                panic!()
            };
            assert!((pts[0].1 - (f[1].y + f[1].h)).abs() < 0.05);
        }
    }
}
