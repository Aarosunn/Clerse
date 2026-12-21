//! The one animation layer. It keeps every node's moving state between trees, matched by key path:
//! a node that stays glides to its new place, a new one comes in, one that left fades.
//!
//! All movement is the same critically damped spring. It is linear, so things laid out relative to
//! each other (an edge and the boxes it joins) stay attached on every frame, and a new target
//! mid-flight bends the path without a jump in position or speed.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::node::{Enter, Kind, Node, P};

/// Spring rate (1/s): about 90% there in 300 ms.
pub const RATE: f32 = 13.;
/// Seconds a node that left takes to fade.
const LEAVE: f32 = 0.14;
/// Seconds between things that arrive in the same delta, so a chunk still reads as a flow.
const STAGGER: f32 = 0.014;
const STAGGER_MAX: f32 = 0.22;
const RISE: f32 = 6.;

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
    seen: u64,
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
        self.slots.clear();
        self.size = (root.w, root.h);
        let mut fresh = 0;
        self.visit(root, 0, None, &mut fresh, &[]);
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
                .map(|d| (d, 1.));
            self.ghosts.extend(gone);
        }
    }

    /// `flying`: what this node's older siblings still have to go, and where they are going.
    fn visit(
        &mut self,
        n: &Node,
        parent_id: u64,
        parent: Option<usize>,
        fresh: &mut u32,
        flying: &[Flying],
    ) {
        let id = id_of(parent_id, &n.key);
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
        let round = self.round;
        let l = self.live.entry(id).or_insert_with(|| {
            let drawable = !matches!(n.kind, Kind::Group);
            let wait = (*fresh as f32 * STAGGER).min(STAGGER_MAX);
            if drawable {
                *fresh += 1;
            }
            let (mut y, mut w, mut h) = (stands(n), n.w, n.h);
            match n.enter {
                Enter::Rise => y += RISE,
                Enter::GrowX => w = 0.,
                Enter::GrowUp => h = 0.,
                Enter::Fade | Enter::Pop | Enter::Draw | Enter::Trace | Enter::Tip => {}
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
            Live {
                x: sx,
                y: if stands_still { Spring::rest(y) } else { sy },
                w: Spring::rest(w),
                h: Spring::rest(h),
                // A group is only a place: what is in it comes in on its own.
                show: Spring::rest(if drawable { 0. } else { 1. }),
                value: Spring::rest(0.),
                pts: if matches!(n.enter, Enter::Draw | Enter::Trace) {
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
                seen: 0,
            }
        });
        l.seen = round;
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
        let at = self.slots.len();
        self.slots.push(Slot {
            id,
            parent,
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
        for c in &n.children {
            self.visit(c, id, Some(at), fresh, &flying);
        }
    }

    /// Advance; `true` while anything still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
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
            for s in [&mut l.x, &mut l.y, &mut l.w, &mut l.h, &mut l.value] {
                moving |= s.step(dt);
            }
            moving |= l.show.step(dt * l.pace);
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
                (
                    p.x,
                    p.y,
                    p.alpha,
                    if self.slots[i].clip {
                        inside(p.clip, p)
                    } else {
                        p.clip
                    },
                    p.v,
                )
            });
            let show = l.show.at.clamp(0., 1.);
            let (mut x, mut y, mut w, mut h) = (px + l.x.at, py + l.y.at, l.w.at, l.h.at);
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
            let drawn = if s.enter == Enter::Draw {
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
                alpha: pa * show,
                show: drawn,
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
