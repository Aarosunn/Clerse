//! The order a finished diagram is drawn in: from where a person would start, a line grows, the
//! part it leads to appears when the line gets there, then its label.
//!
//! Ink spreads by touch and at one speed: every line and part is timed from the moment something
//! drawn before reaches it. Only positions are read, so a builder need not know about it. That
//! gives the order; how much ink it lays down at once still goes up and down. So the clock is bent
//! last ([`Play::clock`]): time runs slower where a lot is drawn at once, and the ink of the whole
//! figure flows evenly.

use std::sync::Arc;

use clerse_theme::tokens::TEXT;

use crate::build::PANEL;
use crate::motion::{along, cut, length, smooth};
use crate::node::{Cue, Kind, Node, P, Play};

/// How slowly everything is drawn: 2 is twice as long. The one number to tune.
pub const TEMPO: f32 = 1.;
/// Seconds a drawing takes: the first however small, the second more for every 1000 px of ink, and
/// never above the third.
const SECONDS: (f32, f32, f32) = (1.3, 0.65, 3.);
/// Seconds the ink takes to come up to speed, and to come to rest.
pub const EASE: f32 = 0.35 * TEMPO;
/// Closer than this touches.
const NEAR: f32 = 3.;

/// Gives every part of `fig` its cue and returns how it is played.
pub fn cues(fig: &mut Node, name: &str) -> Play {
    if name == "Plot" {
        plot(fig);
        return play(fig);
    }
    let mut g = fig;
    while g.children.len() == 1 && matches!(g.kind, Kind::Group) {
        g = &mut g.children[0];
    }
    if name == "Logic" {
        gates(g);
    } else {
        let items: Vec<Item> = g.children.iter().map(Item::new).collect();
        let spans = if name == "Circuit" {
            spread(&items)
        } else {
            follow(&items)
        };
        g.children = std::mem::take(&mut g.children)
            .into_iter()
            .zip(&spans)
            .flat_map(|(n, s)| set(n, s))
            .collect();
    }
    let total = last(g).max(1.);
    squeeze(g, total);
    play(g)
}

/// How much a colour stands out from the panel: 1 for text.
fn weight(c: u32) -> f32 {
    let light = |c: u32| ((c >> 16 & 255) + (c >> 8 & 255) + (c & 255)) as f32;
    ((light(c) - light(PANEL)).abs() / (light(TEXT) - light(PANEL))).min(1.)
}

/// (first moment, how long, px of ink, whether it is a stroke) of everything in `n`.
fn inks(n: &Node, out: &mut Vec<(f32, f32, f32, bool)>) {
    if let Some(c) = n.cue.filter(|c| !c.out) {
        let around = 2. * (n.w + n.h);
        let (px, stroke) = match &n.kind {
            Kind::Line { pts, color, .. } => (length(pts) * weight(*color), true),
            Kind::Rect {
                stroke: Some((c, _)),
                ..
            }
            | Kind::Rect { fill: Some(c), .. } => (around * weight(*c), false),
            Kind::Text { color, .. } => (n.w * 0.5 * weight(*color), false),
            _ => (0., false),
        };
        out.push((c.at, c.dur.max(1e-4), px, stroke));
    }
    n.children.iter().for_each(|c| inks(c, out));
}

/// Bends the clock so the figure's ink comes at one rate, up to speed and to rest softly.
fn play(g: &Node) -> Play {
    const N: usize = 240;
    let mut all = Vec::new();
    inks(g, &mut all);
    let total: f32 = all.iter().map(|i| i.2).sum::<f32>().max(1.);
    let there = |t: f32| -> f32 {
        all.iter()
            .map(|(at, dur, px, stroke)| {
                let p = ((t - at) / dur).clamp(0., 1.);
                px * if *stroke { p } else { smooth(p) }
            })
            .sum::<f32>()
            / total
    };
    // Ink at every moment; a little for time itself, so a moment without ink still passes.
    let ink: Vec<f32> = (0..=N)
        .map(|i| {
            let t = i as f32 / N as f32;
            0.92 * there(t) + 0.08 * t
        })
        .collect();
    let secs = TEMPO * (SECONDS.0 + SECONDS.1 * total / 1000.).min(SECONDS.2);
    let ease = (EASE / secs).min(0.5);
    let clock: Vec<f32> = (0..=N)
        .map(|i| {
            let want = ramp(i as f32 / N as f32, ease);
            let k = ink.partition_point(|x| *x < want).clamp(1, N);
            let (a, b) = (ink[k - 1], ink[k]);
            let f = ((want - a) / (b - a).max(1e-6)).clamp(0., 1.);
            (k as f32 - 1. + f) / N as f32
        })
        .collect();
    Play {
        secs,
        clock: Arc::from(clock),
    }
}

/// 0..1 with a speed that rises softly over `ease`, holds, and falls the same way.
fn ramp(u: f32, ease: f32) -> f32 {
    // The integral of `smooth`.
    let part = |x: f32| ease * (x.powi(3) - x.powi(4) / 2.);
    let all = 1. - ease;
    let up = |u: f32| {
        if u < ease {
            part(u / ease)
        } else {
            u - ease / 2.
        }
    };
    if u > 1. - ease {
        1. - up(1. - u) / all
    } else {
        up(u) / all
    }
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
    /// Those of them with an arrow head: they only grow one way.
    heads: Vec<bool>,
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
            heads: Vec::new(),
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
                if let Kind::Line {
                    arrow, arrow_back, ..
                } = n.kind
                {
                    self.lines.push(pts);
                    self.heads.push(arrow || arrow_back);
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
        let a = &self.area;
        if self.is_line {
            length(&self.lines[0]).max(6.)
        } else if self.dot {
            24.
        } else {
            20. + (a[2] - a[0]).max(a[3] - a[1])
        }
    }
}

/// Wires that say where they go: a tree's edges. A part waits for the wire that leads to it.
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
    out
}

/// How far along a line it is reached, and the longer way from there to an end, both 0..1.
fn reached(i: &Item, from: P) -> (f32, f32) {
    let t = if i.arrow {
        0.
    } else {
        beside(from, &i.lines[0]).1
    };
    (t, t.max(1. - t).max(0.01))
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
                open.push((s.at + s.dur, i, items[i].middle()));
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
        let way = me.is_line.then(|| reached(me, from));
        let reach = extent(me, from);
        let inner = if me.is_line {
            Vec::new()
        } else {
            growths(me, from)
        };
        // When the ink in it gets to `p`.
        let when = |p: P| {
            let t = if let Some((t, long)) = way {
                (beside(p, &me.lines[0]).1 - t).abs() / long
            } else {
                me.lines
                    .iter()
                    .zip(&inner)
                    .filter(|(l, _)| beside(p, l).0 < NEAR)
                    .map(|(_, g)| g.at + dist(p, g.from) / reach)
                    .min_by(f32::total_cmp)
                    .unwrap_or((dist(p, from) / reach).min(1.))
            };
            at + s.dur * t
        };
        for (j, it) in items.iter().enumerate() {
            if out[j].is_some() || it.words {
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

fn cue(at: f32, dur: f32) -> Option<Cue> {
    Some(Cue {
        at,
        dur,
        out: false,
    })
}

/// A line that grows from where it was reached: both ways when that is not one of its ends. The
/// longer way takes `dur`. `t`: how far along it was reached.
fn grow(n: Node, t: f32, at: f32, dur: f32) -> Vec<Node> {
    let Kind::Line {
        pts,
        arrow,
        arrow_back,
        ..
    } = &n.kind
    else {
        return vec![n];
    };
    let l = length(pts);
    let (a, b) = (l * t, l * (1. - t));
    let mut ways = vec![(b, cut(pts, a, l)), (a, cut(pts, 0., a))];
    ways[1].1.reverse();
    if *arrow || *arrow_back || a < 2. {
        ways = vec![(l, pts.clone())];
    } else if b < 2. {
        ways = vec![(l, pts.iter().rev().copied().collect())];
    }
    let long = a.max(b).max(0.01);
    let one = ways.len() == 1;
    ways.into_iter()
        .enumerate()
        .map(|(i, (len, way))| {
            let mut c = n.clone();
            c.key = format!("{}{}", n.key, ["", "~"][i]);
            c.cue = cue(at, if one { dur } else { dur * len / long });
            if let Kind::Line { pts, .. } = &mut c.kind {
                *pts = way;
            }
            c
        })
        .collect()
}

/// Cues for one child of the figure: itself, or everything in it from where it was reached.
fn set(mut n: Node, s: &Span) -> Vec<Node> {
    match &n.kind {
        Kind::Line { pts, .. } => {
            let t = beside((s.from.0 - n.x, s.from.1 - n.y), pts).1;
            return grow(n, t, s.at, s.dur);
        }
        Kind::Group => symbol(&mut n, s),
        // A box and what is written in it.
        _ => {
            n.cue = cue(s.at, s.dur);
            for c in &mut n.children {
                all(c, s.at + s.dur * 0.45, s.dur * 0.75);
            }
        }
    }
    vec![n]
}

/// How a stroke of a symbol grows, in fractions of the symbol's time: from how far along it, where
/// that is, when, and how long.
#[derive(Clone, Copy)]
struct Growth {
    t: f32,
    from: P,
    at: f32,
    dur: f32,
}

/// Every stroke of a symbol out of one that is there, or else as close to where the ink came from
/// as it gets.
fn growths(i: &Item, from: P) -> Vec<Growth> {
    let reach = extent(i, from);
    let nearest = |l: &[P]| along(l, length(l) * beside(from, l).1);
    let far = |p: P| (dist(p, from) / reach).min(1.);
    let mut out: Vec<Option<Growth>> = vec![None; i.lines.len()];
    while let Some((k, meet)) = (0..i.lines.len())
        .filter(|k| out[*k].is_none())
        .map(|k| {
            let l = &i.lines[k];
            let ends = [l[0], l[l.len() - 1]];
            let meet = i
                .lines
                .iter()
                .zip(&out)
                .filter_map(|(o, g)| Some((o, (*g)?)))
                .flat_map(|(o, g)| {
                    let mine = ends.into_iter().filter(|p| beside(*p, o).0 < 1.);
                    let theirs = [o[0], o[o.len() - 1]];
                    let theirs = theirs.into_iter().filter(|p| beside(*p, l).0 < 1.);
                    mine.chain(theirs)
                        .map(|p| (g.at + dist(p, g.from) / reach, p))
                        .collect::<Vec<_>>()
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            // Over a gap the ink goes straight on: to a capacitor's other plate, and past the
            // open end of a switch to the side it hangs from.
            let p = nearest(l);
            let astray = (p.0 - from.0).abs().min((p.1 - from.1).abs()) > 2.;
            let rank = match meet {
                Some(m) => m.0,
                None => far(p) + if astray { 20. } else { 10. },
            };
            (rank, k, meet)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, k, meet)| (k, meet))
    {
        let l = &i.lines[k];
        let (at, p) = meet.unwrap_or_else(|| (far(nearest(l)), nearest(l)));
        let wide = l.iter().map(|q| dist(*q, p)).fold(0., f32::max) / reach;
        out[k] = Some(Growth {
            t: if i.heads[k] { 0. } else { beside(p, l).1 },
            from: p,
            at,
            dur: wide.max(0.02),
        });
    }
    out.into_iter().flatten().collect()
}

/// A symbol is drawn along: its strokes, each with its fill, then its name.
fn symbol(g: &mut Node, s: &Span) {
    let item = Item::new(g);
    let reach = extent(&item, s.from);
    let mut lines = growths(&item, s.from).into_iter();
    let (from, only) = ((s.from.0 - g.x, s.from.1 - g.y), g.children.len() == 1);
    g.children = std::mem::take(&mut g.children)
        .into_iter()
        .flat_map(|mut n| {
            let (at, till) = match &n.kind {
                Kind::Line { .. } => {
                    let Some(l) = lines.next() else {
                        return vec![n];
                    };
                    return grow(n, l.t, s.at + s.dur * l.at, s.dur * l.dur);
                }
                Kind::Rect { .. } => {
                    let c = dist((n.x + n.w / 2., n.y + n.h / 2.), from) - n.w.min(n.h) / 2.;
                    let c = (c / reach).clamp(0., 1.);
                    (c, c + 0.4)
                }
                Kind::Text { .. } if only => (0., 1.),
                Kind::Text { .. } => (0.75, 1.5),
                _ => (0.45, 1.),
            };
            all(&mut n, s.at + s.dur * at, s.dur * (till - at));
            vec![n]
        })
        .collect();
}

/// A wire between two gates as it is drawn.
struct Wire {
    item: usize,
    from: Option<usize>,
    to: Option<usize>,
    /// All of it, and what of it another wire from the same place has drawn already, px.
    pts: Vec<P>,
    len: f32,
    cut: f32,
    at: f32,
    till: f32,
}

impl Wire {
    /// When its ink is `d` px along.
    fn when(&self, d: f32) -> f32 {
        let part = (d - self.cut) / (self.len - self.cut).max(0.01);
        self.at + (self.till - self.at) * part.clamp(0., 1.)
    }
}

/// Logic runs from left to right, column by column. A column begins when the ink that travels
/// longest to it is there; the other wires take their time, so they arrive together with it.
fn gates(g: &mut Node) {
    let items: Vec<Item> = g.children.iter().map(Item::new).collect();
    let is_part = |i: usize| !items[i].is_line && !items[i].dot;
    let part = |p: P| (0..items.len()).find(|i| is_part(*i) && items[*i].holds(p));
    let mut wires: Vec<Wire> = (0..items.len())
        .filter(|i| items[*i].is_line)
        .map(|i| {
            let [a, b] = items[i].ends();
            Wire {
                item: i,
                from: part(a),
                to: part(b),
                pts: items[i].lines[0].clone(),
                len: length(&items[i].lines[0]).max(1.),
                cut: 0.,
                at: 0.,
                till: 0.,
            }
        })
        .collect();
    let mid = |i: usize| items[i].middle().0;
    let ahead = |w: &Wire| match (w.from, w.to) {
        (Some(a), Some(b)) => mid(a) + 1. < mid(b),
        _ => true,
    };
    let mut left: Vec<usize> = (0..items.len()).filter(|i| is_part(*i)).collect();
    left.sort_by(|a, b| mid(*a).total_cmp(&mid(*b)));
    let mut out: Vec<f32> = vec![0.; items.len()];
    let mut before = 0f32;
    while !left.is_empty() {
        let x = mid(left[0]);
        let n = left.partition_point(|i| mid(*i) < x + 14.);
        let column: Vec<usize> = left.drain(..n).collect();
        let into = |w: &&Wire| w.to.is_some_and(|t| column.contains(&t)) && ahead(w);
        let start = wires
            .iter()
            .filter(into)
            .map(|w| w.from.map_or(0., |f| out[f]) + w.len)
            .fold(before, f32::max);
        before = start;
        let mut sources = 0;
        for p in column {
            let at: Vec<P> = wires
                .iter()
                .filter(|w| w.to == Some(p) && ahead(w))
                .map(|w| w.pts[w.pts.len() - 1])
                .collect();
            let start = if at.is_empty() {
                // Where it all begins: from the top down.
                sources += 1;
                start + 10. * (sources - 1) as f32
            } else {
                start
            };
            out[p] = gate(&mut g.children[p], start, &at);
            for w in wires.iter_mut().filter(|w| w.to == Some(p)) {
                w.till = start;
            }
        }
    }
    for w in &mut wires {
        w.at = w.from.map_or(0., |f| out[f]);
        if !ahead(w) || w.to.is_none() {
            w.till = w.at + w.len;
        }
    }
    // Those that leave from one place share their first stretch: the most hurried draws it, the
    // others come out of it where they part.
    let mut order: Vec<usize> = (0..wires.len()).collect();
    let hurry = |w: &Wire| (w.till - w.at) / w.len;
    order.sort_by(|a, b| hurry(&wires[*a]).total_cmp(&hurry(&wires[*b])));
    for (k, i) in order.iter().enumerate() {
        let mut best = (0., 0.);
        for j in &order[..k] {
            let (a, b) = (&wires[*i], &wires[*j]);
            if a.from != b.from || dist(a.pts[0], b.pts[0]) > 1. {
                continue;
            }
            let s = shared(&a.pts, &b.pts);
            if s > best.0 + 0.5 {
                best = (s, b.when(s));
            }
        }
        if best.0 > 0. {
            (wires[*i].cut, wires[*i].at) = best;
        }
    }
    for w in &wires {
        let n = &mut g.children[w.item];
        n.cue = cue(w.at, w.till - w.at);
        let (x, y) = (n.x, n.y);
        if let Kind::Line { pts, .. } = &mut n.kind {
            *pts = cut(&w.pts, w.cut, w.len)
                .iter()
                .map(|p| (p.0 - x, p.1 - y))
                .collect();
        }
        // A pin whose wire comes back from the right waits for it.
        if let Some(p) = w.to.filter(|_| !ahead(w)) {
            let g = &mut g.children[p];
            let end = w.pts[w.pts.len() - 1];
            for c in &mut g.children {
                let here = (g.x + c.x, g.y + c.y);
                if let Kind::Line { pts, .. } = &c.kind
                    && pts.len() == 2
                    && dist((here.0 + pts[0].0, here.1 + pts[0].1), end) < NEAR
                {
                    c.cue = cue(w.till, length(pts).max(4.));
                }
            }
        }
    }
    for d in (0..items.len()).filter(|i| items[*i].dot) {
        let c = items[d].middle();
        let at = wires
            .iter()
            .filter_map(|w| {
                let (far, t) = beside(c, &w.pts);
                (far < NEAR + 1. && t * w.len > w.cut - 1.).then(|| w.when(t * w.len))
            })
            .fold(f32::MAX, f32::min);
        g.children[d].cue = cue(if at == f32::MAX { before } else { at }, 24.);
    }
}

/// How far two routes from one place are the same, px.
fn shared(a: &[P], b: &[P]) -> f32 {
    let most = length(a).min(length(b));
    let mut d = 0.;
    while d < most && dist(along(a, d), along(b, d)) < 0.8 {
        d += 1.;
    }
    (d - 1.).max(0.)
}

/// A gate or a name whose wires end at `ends` (absolute) at `start`: the pins go on into it, its
/// outline runs from them both ways round to its tip. Returns when the ink is at its far side.
fn gate(g: &mut Node, start: f32, ends: &[P]) -> f32 {
    let ends: Vec<P> = if ends.is_empty() {
        vec![(0., g.h / 2.)]
    } else {
        ends.iter().map(|e| (e.0 - g.x, e.1 - g.y)).collect()
    };
    let lines = |n: &Node| match &n.kind {
        Kind::Line { pts, .. } => Some(
            pts.iter()
                .map(|p| (p.0 + n.x, p.1 + n.y))
                .collect::<Vec<P>>(),
        ),
        _ => None,
    };
    if !g.children.iter().any(|c| lines(c).is_some()) {
        // Only a name, or a box with one.
        let boxed = g.children.len() > 1;
        for (i, c) in g.children.iter_mut().enumerate() {
            all(c, start + 25. * i as f32, 50.);
        }
        return start + if boxed { 50. } else { 30. };
    }
    // The way each wire goes on inside.
    let ways: Vec<Vec<P>> = ends
        .iter()
        .map(|e| {
            let pin = g.children.iter().filter_map(&lines);
            pin.filter(|l| l.len() == 2)
                .find(|l| dist(l[0], *e) < NEAR)
                .unwrap_or_else(|| vec![*e, *e])
        })
        .collect();
    let mut tip = start;
    let mut done: Vec<Node> = Vec::new();
    let children = std::mem::take(&mut g.children);
    for mut c in children {
        let Some(l) = lines(&c) else {
            done.push(c);
            continue;
        };
        if l.len() == 2 {
            c.cue = cue(start, length(&l).max(4.));
            done.push(c);
            continue;
        }
        // Where the pins meet this stroke: (px along it, when).
        let total = length(&l);
        let mut met: Vec<(f32, f32)> = ways
            .iter()
            .map(|w| {
                let way = length(w);
                let (_, t, d) = (0..=way.ceil() as usize)
                    .map(|i| {
                        let d = (i as f32).min(way);
                        let (far, t) = beside(along(w, d), &l);
                        (far, t, d)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .expect("one at least");
                (t * total, start + d)
            })
            .collect();
        met.sort_by(|a, b| a.0.total_cmp(&b.0));
        let closed = dist(l[0], l[l.len() - 1]) < 0.5;
        // From one meeting point to the next, half from each side.
        let mut runs: Vec<(f32, f32, f32)> = Vec::new();
        for (i, (s, at)) in met.iter().enumerate() {
            let (n, last) = (met.len(), i + 1 == met.len());
            let next = match (last, closed) {
                (false, _) => (met[i + 1].0 - s) / 2.,
                (true, true) => (met[0].0 + total - s) / 2.,
                (true, false) => total - s,
            };
            let prev = match (i == 0, closed) {
                (false, _) => (s - met[i - 1].0) / 2.,
                (true, true) => (s + total - met[n - 1].0) / 2.,
                (true, false) => *s,
            };
            runs.push((*s, next, *at));
            runs.push((*s, -prev, *at));
        }
        for (k, (s, by, at)) in runs.into_iter().filter(|r| r.1.abs() > 0.5).enumerate() {
            let twice: Vec<P> = if closed {
                l.iter().chain(&l[1..]).chain(&l[1..]).copied().collect()
            } else {
                l.clone()
            };
            let s = if closed { s + total } else { s };
            let mut way = cut(&twice, s.min(s + by), s.max(s + by));
            if by < 0. {
                way.reverse();
            }
            let mut n = c.clone();
            n.key = format!("{}~{k}", c.key);
            n.cue = cue(at, by.abs());
            if closed {
                tip = tip.max(at + by.abs());
            }
            if let Kind::Line { pts, .. } = &mut n.kind {
                *pts = way.iter().map(|p| (p.0 - c.x, p.1 - c.y)).collect();
            }
            done.push(n);
        }
    }
    let took = tip - start;
    for c in &mut done {
        match c.kind {
            Kind::Line { .. } => {}
            Kind::Rect { .. } => c.cue = cue(tip, 20.),
            Kind::Text { .. } => c.cue = cue(start + took * 0.55, took * 0.6),
            _ => c.cue = cue(start + took * 0.45, took * 0.55),
        }
    }
    let bubble = done.iter().any(|c| matches!(c.kind, Kind::Rect { .. }));
    g.children = done;
    tip + if bubble { 10. } else { 0. }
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
