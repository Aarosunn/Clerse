//! The order a finished diagram is drawn in: from where a person would start, a line grows, the
//! part it leads to appears when the line gets there, then its label.
//!
//! Ink spreads by touch: every line and part is timed from the moment something drawn before
//! reaches it. Only positions are read, so a builder need not know about it. All times are given as
//! [`Cue`]s, in fractions of the whole; `motion` plays them.

use crate::motion::length;
use crate::node::{Cue, Kind, Node, P};

/// Seconds the shortest and the longest drawing take.
pub const SECONDS: (f32, f32) = (1., 1.4);
/// Effort drawn in a second, where that falls between the two. 1 of effort is about 1.5 px.
const SPEED: f32 = 520.;
/// Closer than this touches.
const NEAR: f32 = 3.;

/// Gives every part of `fig` its cue and returns how many seconds the drawing takes.
pub fn cues(fig: &mut Node, name: &str) -> f32 {
    if name == "Plot" {
        plot(fig);
        return 0.7;
    }
    let mut g = fig;
    while g.children.len() == 1 && matches!(g.kind, Kind::Group) {
        g = &mut g.children[0];
    }
    let items: Vec<Item> = g.children.iter().map(Item::new).collect();
    let spans = if name == "Circuit" {
        spread(&items)
    } else {
        follow(&items)
    };
    for (n, s) in g.children.iter_mut().zip(&spans) {
        set(n, s);
    }
    let total = last(g).max(1.);
    squeeze(g, total);
    (total / SPEED).clamp(SECONDS.0, SECONDS.1)
}

/// Axes, then the curve, then what it says about them.
fn plot(g: &mut Node) {
    for part in &mut g.children {
        let area = part.key == "area";
        for (i, n) in part.children.iter_mut().enumerate() {
            let (at, dur) = match n.key.as_bytes().first() {
                _ if !area => (0.55 + 0.03 * i.min(5) as f32, 0.3),
                Some(b'g') => (0.03 * i as f32, 0.3),
                Some(b's') => (0.3, 0.7),
                _ => (0.12 + 0.015 * i.min(20) as f32, 0.25),
            };
            all(n, at, dur);
        }
    }
}

fn all(n: &mut Node, at: f32, dur: f32) {
    n.cue = Some(Cue {
        at,
        dur,
        out: false,
    });
    n.children.iter_mut().for_each(|c| all(c, at, dur));
}

/// When something is drawn, and from which side.
#[derive(Clone, Copy, Default)]
struct Span {
    at: f32,
    dur: f32,
    from: P,
}

/// A child of the figure as the pen sees it.
struct Item {
    /// Every polyline in it, absolute.
    lines: Vec<Vec<P>>,
    /// left, top, right, bottom, without its labels.
    area: [f32; 4],
    is_line: bool,
    /// Only words.
    words: bool,
    /// A joint: it lands when a line passes over it, and nothing leaves from it.
    dot: bool,
    arrow: bool,
}

fn dist(a: P, b: P) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Distance of `p` to a polyline, and how far along it that is (0..1).
fn beside(p: P, l: &[P]) -> (f32, f32) {
    let total = length(l).max(0.01);
    let (mut best, mut done) = ((f32::MAX, 0.), 0.);
    for w in l.windows(2) {
        let (d, len) = ((w[1].0 - w[0].0, w[1].1 - w[0].1), dist(w[0], w[1]));
        let t = if len < 0.01 {
            0.
        } else {
            (((p.0 - w[0].0) * d.0 + (p.1 - w[0].1) * d.1) / (len * len)).clamp(0., 1.)
        };
        let far = dist(p, (w[0].0 + d.0 * t, w[0].1 + d.1 * t));
        if far < best.0 {
            best = (far, (done + len * t) / total);
        }
        done += len;
    }
    best
}

impl Item {
    fn new(n: &Node) -> Self {
        let mut i = Self {
            lines: Vec::new(),
            area: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            is_line: matches!(n.kind, Kind::Line { .. }),
            words: false,
            dot: matches!(n.kind, Kind::Rect { .. }) && n.w < 7.5 && n.children.is_empty(),
            arrow: matches!(
                n.kind,
                Kind::Line { arrow: true, .. }
                    | Kind::Line {
                        arrow_back: true,
                        ..
                    }
            ),
        };
        i.add(n, (0., 0.));
        if i.area[0] > i.area[2] {
            i.words = matches!(n.kind, Kind::Text { .. });
            i.area = [n.x, n.y, n.x + n.w, n.y + n.h];
        }
        i
    }
    fn add(&mut self, n: &Node, at: P) {
        let at = (at.0 + n.x, at.1 + n.y);
        let mut cover = |p: P| {
            let a = &mut self.area;
            *a = [a[0].min(p.0), a[1].min(p.1), a[2].max(p.0), a[3].max(p.1)];
        };
        match &n.kind {
            Kind::Line { pts, .. } | Kind::Poly { pts, .. } => {
                let pts: Vec<P> = pts.iter().map(|p| (p.0 + at.0, p.1 + at.1)).collect();
                pts.iter().for_each(|p| cover(*p));
                if matches!(n.kind, Kind::Line { .. }) {
                    self.lines.push(pts);
                }
            }
            Kind::Rect { .. } => {
                cover(at);
                cover((at.0 + n.w, at.1 + n.h));
            }
            _ => {}
        }
        n.children.iter().for_each(|c| self.add(c, at));
    }
    fn middle(&self) -> P {
        let a = &self.area;
        ((a[0] + a[2]) / 2., (a[1] + a[3]) / 2.)
    }
    /// Both ends of its line.
    fn ends(&self) -> [P; 2] {
        let l = &self.lines[0];
        [l[0], l[l.len() - 1]]
    }
    /// Inside its area, or as good as.
    fn holds(&self, p: P) -> bool {
        let a = &self.area;
        p.0 > a[0] - NEAR && p.0 < a[2] + NEAR && p.1 > a[1] - NEAR && p.1 < a[3] + NEAR
    }
    fn touches(&self, p: P) -> bool {
        if self.lines.is_empty() {
            self.holds(p)
        } else {
            self.lines.iter().any(|l| beside(p, l).0 < NEAR)
        }
    }
    fn effort(&self) -> f32 {
        if self.is_line {
            14. + 0.7 * length(&self.lines[0])
        } else if self.dot {
            30.
        } else {
            let a = &self.area;
            40. + 0.25 * ((a[2] - a[0]) + (a[3] - a[1]))
        }
    }
}

/// Wires that say where they go: a tree's edges, a gate's inputs. A part waits for all of them.
fn follow(items: &[Item]) -> Vec<Span> {
    let mut out: Vec<Span> = items
        .iter()
        .map(|i| Span {
            dur: i.effort(),
            from: i.middle(),
            ..Span::default()
        })
        .collect();
    let part = |p: P| {
        (0..items.len()).find(|i| !items[*i].is_line && !items[*i].dot && items[*i].holds(p))
    };
    // (wire, from, to)
    let wires: Vec<(usize, Option<usize>, Option<usize>)> = (0..items.len())
        .filter(|i| items[*i].is_line)
        .map(|i| {
            let [a, b] = items[i].ends();
            (i, part(a), part(b))
        })
        .collect();
    let mut left: Vec<usize> = (0..items.len())
        .filter(|i| !items[*i].is_line && !items[*i].dot)
        .collect();
    let mut drawn = vec![false; items.len()];
    let mut sources = 0;
    while !left.is_empty() {
        let into = |p: usize| {
            wires
                .iter()
                .filter(move |w| w.2 == Some(p) && w.1 != Some(p))
        };
        let known = |w: &(usize, Option<usize>, Option<usize>)| w.1.is_none_or(|f| drawn[f]);
        // One whose wires are all there; in a loop, one that at least something leads to.
        let next = left
            .iter()
            .position(|p| into(*p).all(known))
            .or_else(|| left.iter().position(|p| into(*p).any(known)))
            .unwrap_or(0);
        let p = left.remove(next);
        let reached: Vec<(f32, P)> = into(p)
            .filter(|w| known(w))
            .map(|w| (out[w.0].at + out[w.0].dur, items[w.0].ends()[1]))
            .collect();
        if reached.is_empty() {
            // Where it all begins: one after another.
            out[p].at = 24. * sources as f32;
            sources += 1;
            let a = &items[p].area;
            out[p].from = (a[0], (a[1] + a[3]) / 2.);
        } else {
            for r in &reached {
                if r.0 > out[p].at {
                    (out[p].at, out[p].from) = *r;
                }
            }
            if items[p].lines.len() > 1 {
                let a = &items[p].area;
                out[p].from = (a[0], (a[1] + a[3]) / 2.);
            }
        }
        drawn[p] = true;
        for (k, w) in wires.iter().filter(|w| w.1 == Some(p)).enumerate() {
            out[w.0].at = out[p].at + out[p].dur * 0.55 + 16. * k as f32;
            out[w.0].from = items[w.0].ends()[0];
        }
    }
    dots(items, &mut out);
    out
}

/// A joint lands as the first line passes it.
fn dots(items: &[Item], out: &mut [Span]) {
    for d in (0..items.len()).filter(|i| items[*i].dot) {
        let c = items[d].middle();
        let passes = (0..items.len())
            .filter(|i| items[*i].is_line)
            .filter_map(|i| {
                let (far, t) = beside(c, &items[i].lines[0]);
                let t = if flipped(&items[i], &out[i]) {
                    1. - t
                } else {
                    t
                };
                (far < NEAR + 1.).then_some(out[i].at + out[i].dur * t)
            })
            .min_by(f32::total_cmp);
        if let Some(t) = passes {
            out[d].at = t;
        }
    }
}

fn flipped(i: &Item, s: &Span) -> bool {
    let [a, b] = i.ends();
    !i.arrow && dist(s.from, b) + 0.5 < dist(s.from, a)
}

/// Wires without a direction: round the circuit from its source, out at the top and back below.
fn spread(items: &[Item]) -> Vec<Span> {
    let mut out: Vec<Option<Span>> = vec![None; items.len()];
    let solid = |i: usize| !items[i].is_line && !items[i].dot && !items[i].words;
    // (time, item, where it is reached)
    let mut open: Vec<(f32, usize, P)> = Vec::new();
    // Where the first part begins; the wire that comes back to it waits for its turn.
    let mut sealed: Option<(usize, P)> = None;
    let mut begun = false;
    let mut clock = 0f32;
    loop {
        // Nothing came back round to where it began (a single column): go on from there.
        if open.is_empty()
            && clock > 0.
            && let Some((_, p)) = sealed.take()
        {
            let from = (0..items.len()).filter(|i| out[*i].is_none() && items[*i].touches(p));
            open.extend(from.map(|i| (clock, i, p)));
        }
        if open.is_empty() && clock > 0. {
            // A stroke of its own beside what is there: the bars of a ground sign.
            let gap = |i: usize, j: usize| beside(items[i].middle(), &items[j].lines[0]).0;
            let line = |i: &usize| items[*i].is_line;
            let next = (0..items.len())
                .filter(|i| out[*i].is_none() && line(i))
                .flat_map(|i| (0..items.len()).filter(line).map(move |j| (i, j)))
                .filter_map(|(i, j)| Some((i, out[j]?, gap(i, j))))
                .filter(|x| x.2 < 8.)
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((i, s, _)) = next {
                open.push((s.at + s.dur, i, items[i].ends()[0]));
            }
        }
        if open.is_empty() {
            let rest = || (0..items.len()).filter(|i| out[*i].is_none() && !items[*i].words);
            let left = rest().map(|i| items[i].area[0]).fold(f32::MAX, f32::min);
            // The leftmost part, the lowest of those: a source stands there and points up.
            let Some(i) = rest()
                .filter(|i| solid(*i))
                .filter(|i| items[*i].area[0] < left + 24.)
                .max_by(|a, b| items[*a].area[3].total_cmp(&items[*b].area[3]))
                .or_else(|| rest().min_by(|a, b| items[*a].area[0].total_cmp(&items[*b].area[0])))
            else {
                break;
            };
            let a = &items[i].area;
            let from = if a[3] - a[1] > a[2] - a[0] {
                // On its axis: where its lowest line ends.
                let low = items[i].lines.iter().flatten().copied();
                low.max_by(|p, q| p.1.total_cmp(&q.1))
                    .unwrap_or(((a[0] + a[2]) / 2., a[3]))
            } else {
                (a[0], (a[1] + a[3]) / 2.)
            };
            if !std::mem::replace(&mut begun, true) {
                sealed = Some((i, from));
            }
            open.push((clock, i, from));
        }
        let first = (0..open.len())
            .min_by(|a, b| open[*a].0.total_cmp(&open[*b].0))
            .expect("not empty");
        let (at, i, from) = open.swap_remove(first);
        if out[i].is_some() {
            continue;
        }
        let me = &items[i];
        let s = Span {
            at,
            dur: me.effort(),
            from,
        };
        out[i] = Some(s);
        clock = clock.max(at + s.dur);
        if me.dot {
            continue;
        }
        let back = me.is_line && flipped(me, &s);
        let reach = extent(me, from);
        // When the ink in it gets to `p`.
        let when = |p: P| {
            let t = if me.is_line {
                let t = beside(p, &me.lines[0]).1;
                if back { 1. - t } else { t }
            } else {
                (dist(p, from) / reach).min(1.)
            };
            at + s.dur * t
        };
        for (j, it) in items.iter().enumerate() {
            if out[j].is_some() || it.words || it.dot && !me.is_line {
                continue;
            }
            let theirs = it.lines.iter().flat_map(|l| [l[0], l[l.len() - 1]]);
            let mine = me.lines.iter().flat_map(|l| [l[0], l[l.len() - 1]]);
            let meet = if it.dot {
                Some(it.middle()).filter(|c| me.touches(*c))
            } else {
                theirs
                    .filter(|p| me.touches(*p))
                    .chain(mine.filter(|p| it.touches(*p)))
                    .filter(|p| sealed.is_none_or(|(k, q)| k != i || dist(*p, q) > NEAR))
                    .min_by(|a, b| when(*a).total_cmp(&when(*b)))
            };
            if let Some(p) = meet {
                open.push((when(p), j, p));
            }
        }
    }
    let mut out: Vec<Span> = out
        .into_iter()
        .zip(items)
        .map(|(s, i)| {
            s.unwrap_or(Span {
                dur: 40.,
                from: i.middle(),
                at: -1.,
            })
        })
        .collect();
    // Loose words come after what they stand beside.
    for w in (0..items.len()).filter(|i| items[*i].words) {
        let c = items[w].middle();
        let near = |i: usize| {
            let a = &items[i].area;
            dist(c, (c.0.clamp(a[0], a[2]), c.1.clamp(a[1], a[3])))
        };
        let by = (0..items.len())
            .filter(|i| !items[*i].words)
            .min_by(|a, b| near(*a).total_cmp(&near(*b)));
        out[w].at = by.map_or(0., |i| out[i].at + out[i].dur * 0.8);
    }
    out
}

/// How far from `from` its lines and area go.
fn extent(i: &Item, from: P) -> f32 {
    let a = &i.area;
    [(a[0], a[1]), (a[2], a[1]), (a[0], a[3]), (a[2], a[3])]
        .into_iter()
        .map(|c| dist(c, from))
        .fold(1., f32::max)
}

/// Cues for one child of the figure: itself, or everything in it from where it was reached.
fn set(n: &mut Node, s: &Span) {
    let cue = |at: f32, dur: f32| {
        Some(Cue {
            at,
            dur,
            out: false,
        })
    };
    match &mut n.kind {
        Kind::Line {
            pts,
            arrow: false,
            arrow_back: false,
            ..
        } => {
            let to = |p: P| dist((p.0 + n.x, p.1 + n.y), s.from);
            if to(pts[pts.len() - 1]) + 0.5 < to(pts[0]) {
                pts.reverse();
            }
            n.cue = cue(s.at, s.dur);
        }
        Kind::Group => {
            let reach = extent(&Item::new(n), s.from);
            let only = n.children.len() == 1;
            for c in &mut n.children {
                inside(c, s, (n.x, n.y), reach, only);
            }
        }
        // A box and what is written in it.
        _ => {
            n.cue = cue(s.at, s.dur);
            for c in &mut n.children {
                all(c, s.at + s.dur * 0.45, s.dur * 0.75);
            }
        }
    }
}

/// A symbol is drawn along: each stroke when the ink gets to it, then its fill, then its name.
fn inside(n: &mut Node, s: &Span, at: P, reach: f32, only: bool) {
    let at = (at.0 + n.x, at.1 + n.y);
    let (from, till) = match &mut n.kind {
        Kind::Line {
            pts,
            arrow,
            arrow_back,
            ..
        } => {
            let to = |p: P| dist((p.0 + at.0, p.1 + at.1), s.from) / reach;
            let (a, b) = (to(pts[0]), to(pts[pts.len() - 1]));
            if b + 0.01 < a && !*arrow && !*arrow_back {
                pts.reverse();
            }
            let near = pts.iter().map(|p| to(*p)).fold(1., f32::min);
            let far = pts.iter().map(|p| to(*p)).fold(0., f32::max);
            (near, far.max(near + 0.3))
        }
        Kind::Rect { .. } => {
            let c = dist((at.0 + n.w / 2., at.1 + n.h / 2.), s.from) - n.w.min(n.h) / 2.;
            let c = (c / reach).clamp(0., 1.);
            (c, c + 0.4)
        }
        Kind::Text { .. } if only => (0., 1.),
        Kind::Text { .. } => (0.75, 1.5),
        _ => (0.45, 1.),
    };
    all(n, s.at + s.dur * from, s.dur * (till - from));
}

/// The end of the last cue.
fn last(n: &Node) -> f32 {
    n.children
        .iter()
        .map(last)
        .fold(n.cue.map_or(0., |c| c.at + c.dur), f32::max)
}

fn squeeze(n: &mut Node, total: f32) {
    if let Some(c) = &mut n.cue {
        (c.at, c.dur) = (c.at / total, c.dur / total);
    }
    n.children.iter_mut().for_each(|c| squeeze(c, total));
}
