//! `Circuit(title?, [part, …])`: a ladder, read left to right. A bare part lies on the top wire,
//! `Down([…])` hangs its parts from the top wire to the bottom one. `Par([…])` puts parts side by
//! side anywhere. That covers what a class draws (dividers, filters, loops, one-transistor stages)
//! with a layout that needs no guessing; a free netlist does not fit in it.

use clerse_theme::tokens::*;

use crate::lang::Value;
use crate::node::{Enter, Font, Kind, Measure, Node, P};

const INK: u32 = TEXT_PROSE;
const WIRE: u32 = LINE_ATTACHMENT;
const NAME: Font = Font::medium(13.);
const VAL: Font = Font::ui(12.);
const LEN: f32 = 72.;
const W: f32 = 1.6;

struct Pen<'a> {
    m: &'a dyn Measure,
    g: Node,
    /// Named points a base or gate can be wired to.
    taps: Vec<(String, P, usize)>,
    /// The column or top-wire part being drawn.
    col: usize,
    /// Free of the columns before this one: where a wire to a base goes down.
    gap: f32,
    /// This column hangs from nothing: no lead above its first point.
    loose: bool,
}

/// A part, or parts in series / parallel, with how much room it takes along and to either side of
/// its axis (left/right when it hangs, above/below when it lies).
struct Block<'a> {
    what: What<'a>,
    len: f32,
    lo: f32,
    hi: f32,
}

enum What<'a> {
    Part(&'a str, String, String),
    Series(Vec<Block<'a>>),
    Par(Vec<Block<'a>>),
    /// A signal in (from the left) or out (to the right) of a hanging column, through a part.
    Side(String, Option<Box<Block<'a>>>, bool),
}

fn block<'a>(m: &dyn Measure, v: &'a Value, hang: bool, depth: usize) -> Option<Block<'a>> {
    if depth > 8 {
        return None;
    }
    let (name, args): (&str, &[Value]) = match v {
        Value::Call { name, args, .. } => (name, args),
        Value::List { items, .. } => return series(m, items, hang, depth),
        _ => return None,
    };
    match name {
        "Series" | "Down" => series(
            m,
            args.first()
                .filter(|a| matches!(a, Value::List { .. }))
                .map_or(args, Value::list),
            hang,
            depth,
        ),
        "Par" | "Parallel" => {
            let items = args
                .first()
                .filter(|a| matches!(a, Value::List { .. }))
                .map_or(args, Value::list);
            let bs: Vec<Block> = items
                .iter()
                .filter_map(|v| block(m, v, hang, depth + 1))
                .collect();
            if bs.is_empty() {
                return None;
            }
            let wide: f32 =
                bs.iter().map(|b| b.lo + b.hi).sum::<f32>() + 10. * (bs.len() - 1) as f32;
            let len = bs.iter().map(|b| b.len).fold(0., f32::max) + 24.;
            // The outer branches stand as far from the axis on both sides.
            let (first, last) = (bs[0].lo, bs[bs.len() - 1].hi);
            let half = (wide - first - last) / 2.;
            Some(Block {
                what: What::Par(bs),
                len,
                lo: half + first,
                hi: half + last,
            })
        }
        "In" | "Out" if hang => {
            if args.iter().any(|a| !a.done()) {
                return None;
            }
            let label = args.first().map(Value::text).unwrap_or_default();
            let part = args
                .get(1)
                .and_then(|v| block(m, v, false, depth + 1))
                .map(Box::new);
            let reach = part.as_ref().map_or(26., |p| p.len) + 14. + m.width(&label, NAME);
            let len = if part.is_some() { 72. } else { 26. };
            let left = name == "In";
            let (lo, hi) = if left { (reach, 12.) } else { (12., reach) };
            Some(Block {
                what: What::Side(label, part, left),
                len,
                lo,
                hi,
            })
        }
        part => {
            // A name still being typed would push its neighbours about.
            if args.iter().any(|a| !a.done()) {
                return None;
            }
            let a = args.first().map(Value::text).unwrap_or_default();
            let b = args.get(1).map(Value::text).unwrap_or_default();
            let tw = m.width(&a, NAME).max(m.width(&b, VAL));
            let (mut len, mut lo, mut hi) = if hang {
                (LEN, 18., 24. + tw)
            } else {
                (LEN.max(tw + 16.), 34., 32.)
            };
            match kind(part) {
                Sym::Tap => {
                    len = if hang { 22. } else { 34. };
                    if hang {
                        (lo, hi) = (12., 18. + m.width(&a, NAME))
                    } else {
                        (lo, hi) = (30., 6.)
                    }
                }
                Sym::Npn | Sym::Mos => {
                    (lo, hi) = (40. + m.width(&b, NAME), 18. + m.width(&a, NAME))
                }
                Sym::Wire => len = 24.,
                Sym::Box if !hang => len = m.width(part, NAME) + 50.,
                Sym::Box => lo = m.width(part, NAME) / 2. + 14.,
                _ => {}
            }
            Some(Block {
                what: What::Part(part, a, b),
                len,
                lo,
                hi,
            })
        }
    }
}

fn series<'a>(m: &dyn Measure, items: &'a [Value], hang: bool, depth: usize) -> Option<Block<'a>> {
    let bs: Vec<Block> = items
        .iter()
        .filter_map(|v| block(m, v, hang, depth + 1))
        .collect();
    if bs.is_empty() {
        return None;
    }
    let len = bs.iter().map(|b| b.len).sum();
    let lo = bs.iter().map(|b| b.lo).fold(0., f32::max);
    let hi = bs.iter().map(|b| b.hi).fold(0., f32::max);
    Some(Block {
        what: What::Series(bs),
        len,
        lo,
        hi,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Sym {
    Dc,
    Ac,
    Current,
    Battery,
    Res,
    Cap,
    Ind,
    Diode,
    Led,
    Lamp,
    Switch,
    Npn,
    Mos,
    Tap,
    Wire,
    Box,
}

fn kind(name: &str) -> Sym {
    match name {
        "V" | "Vdc" | "VDC" | "Vin" | "Vcc" => Sym::Dc,
        "Vac" | "VAC" | "AC" => Sym::Ac,
        "I" | "Idc" => Sym::Current,
        "Battery" | "Bat" => Sym::Battery,
        "R" | "Resistor" => Sym::Res,
        "C" | "Capacitor" => Sym::Cap,
        "L" | "Inductor" => Sym::Ind,
        "D" | "Diode" | "DUp" => Sym::Diode,
        "LED" | "Led" => Sym::Led,
        "Lamp" | "Bulb" => Sym::Lamp,
        "SW" | "Switch" => Sym::Switch,
        "NPN" | "BJT" => Sym::Npn,
        "NMOS" | "MOSFET" => Sym::Mos,
        "Tap" | "In" | "Out" | "Node" => Sym::Tap,
        "Wire" => Sym::Wire,
        _ => Sym::Box,
    }
}

impl Pen<'_> {
    fn wire(&mut self, key: String, pts: Vec<P>) {
        let mut n = Node::line(key, pts, WIRE, W);
        if let Kind::Line { radius, .. } = &mut n.kind {
            *radius = 3.;
        }
        self.g.push(n);
    }

    fn joint(&mut self, key: &str, c: P) {
        self.g.push(
            Node::rect(format!("{key}d"), INK, 3.5)
                .at(c.0 - 3.5, c.1 - 3.5)
                .size(7., 7.)
                .enter(Enter::Pop),
        );
    }

    fn draw(&mut self, b: &Block, key: &str, at: P, hang: bool) {
        // (along, across) → page. Across grows to the right of a hanging part, below a lying one.
        let p = |a: f32, c: f32| {
            if hang {
                (at.0 + c, at.1 + a)
            } else {
                (at.0 + a, at.1 + c)
            }
        };
        match &b.what {
            What::Series(bs) => {
                let mut a = 0.;
                for (i, s) in bs.iter().enumerate() {
                    self.draw(s, &format!("{key}.{i}"), p(a, 0.), hang);
                    a += s.len;
                }
            }
            What::Par(bs) => {
                let mut c = -(b.lo - bs[0].lo);
                for (i, s) in bs.iter().enumerate() {
                    if i > 0 {
                        c += bs[i - 1].hi + 10. + s.lo;
                    }
                    let gap = (b.len - s.len) / 2.;
                    self.wire(
                        format!("{key}.{i}par<"),
                        vec![p(0., 0.), p(12., 0.), p(12., c), p(gap, c)],
                    );
                    self.wire(
                        format!("{key}.{i}par>"),
                        vec![
                            p(b.len - gap, c),
                            p(b.len - 12., c),
                            p(b.len - 12., 0.),
                            p(b.len, 0.),
                        ],
                    );
                    self.draw(s, &format!("{key}.{i}"), p(gap, c), hang);
                }
            }
            What::Side(label, part, left) => {
                let c = p(b.len / 2., 0.);
                let from = if std::mem::take(&mut self.loose) {
                    c
                } else {
                    p(0., 0.)
                };
                self.wire(format!("{key}thru"), vec![from, p(b.len, 0.)]);
                self.joint(key, c);
                self.taps.push((label.clone(), c, self.col));
                let long = part.as_ref().map_or(26., |p| p.len);
                match part {
                    Some(q) => self.draw(
                        q,
                        &format!("{key}.in"),
                        (if *left { c.0 - long } else { c.0 }, c.1),
                        false,
                    ),
                    None => self.wire(
                        format!("{key}lead"),
                        vec![c, (if *left { c.0 - long } else { c.0 + long }, c.1)],
                    ),
                }
                let w = self.m.width(label, NAME);
                let (end, x) = if *left {
                    (c.0 - long, c.0 - long - 12. - w)
                } else {
                    (c.0 + long, c.0 + long + 12.)
                };
                self.g.push(
                    Node::rect(format!("{key}end"), super::PANEL, 3.5)
                        .stroke(INK, 1.5)
                        .at(end - 3.5, c.1 - 3.5)
                        .size(7., 7.)
                        .enter(Enter::Pop),
                );
                self.g.push(
                    Node::text(format!("{key}n"), label.clone(), NAME, ACCENT_TEXT)
                        .at(x, c.1 - 9.)
                        .size(w, 18.),
                );
            }
            What::Part(name, a, v) => self.part(key, name, a, v, b.len, at, hang),
        }
    }

    /// A part is one group (symbol, leads, labels), so it moves as one thing.
    #[allow(clippy::too_many_arguments)]
    fn part(&mut self, key: &str, name: &str, a: &str, v: &str, len: f32, at: P, hang: bool) {
        let outer = std::mem::replace(&mut self.g, Node::group(format!("{key}part")));
        self.symbol(key, name, a, v, len, at, hang);
        let mut g = std::mem::replace(&mut self.g, outer);
        let half = if hang { (0., len / 2.) } else { (len / 2., 0.) };
        let c = (at.0 + half.0, at.1 + half.1);
        // A base wire runs to another column: it is not part of the symbol.
        let (far, near): (Vec<Node>, Vec<Node>) =
            g.children.into_iter().partition(|n| n.key.ends_with("far"));
        g.children = near;
        for n in &mut g.children {
            match &mut n.kind {
                Kind::Line { pts, .. } | Kind::Poly { pts, .. } => {
                    pts.iter_mut().for_each(|p| *p = (p.0 - c.0, p.1 - c.1));
                }
                _ => (n.x, n.y) = (n.x - c.0, n.y - c.1),
            }
        }
        self.g.children.extend(far);
        self.g.push(g.at(c.0, c.1));
    }

    #[allow(clippy::too_many_arguments)]
    fn symbol(&mut self, key: &str, name: &str, a: &str, v: &str, len: f32, at: P, hang: bool) {
        let sym = kind(name);
        // Local (along, across) from the part's middle.
        let mid = len / 2.;
        let p = move |a: f32, c: f32| {
            if hang {
                (at.0 + c, at.1 + mid + a)
            } else {
                (at.0 + mid + a, at.1 + c)
            }
        };
        let mut n = 0;
        let mut stroke = |s: &mut Self, pts: Vec<P>, color: u32| {
            s.g.push(Node::line(format!("{key}s{n}"), pts, color, W).enter(Enter::Fade));
            n += 1;
        };
        let line = |pts: &[P]| pts.iter().map(|q| p(q.0, q.1)).collect::<Vec<P>>();
        // Half the body: the leads run from it to the ends.
        let body = match sym {
            Sym::Res | Sym::Ind => 18.,
            Sym::Cap => 4.,
            Sym::Battery => 4.,
            Sym::Diode | Sym::Led => 8.,
            Sym::Switch => 14.,
            Sym::Dc | Sym::Ac | Sym::Current | Sym::Lamp => 16.,
            Sym::Npn | Sym::Mos => 16.,
            Sym::Tap | Sym::Wire => 0.,
            Sym::Box if hang => 15.,
            Sym::Box => mid - 8.,
        };
        if !std::mem::take(&mut self.loose) {
            self.wire(format!("{key}<"), line(&[(-mid, 0.), (-body, 0.)]));
        }
        self.wire(format!("{key}>"), line(&[(body, 0.), (mid, 0.)]));
        let ring = |s: &mut Self, r: f32| {
            let c = p(0., 0.);
            s.g.push(
                Node::rect(format!("{key}o"), PILL, r)
                    .stroke(INK, W)
                    .at(c.0 - r, c.1 - r)
                    .size(2. * r, 2. * r)
                    .enter(Enter::Pop),
            );
        };
        // Marks inside a round part stay upright however it lies.
        let c = p(0., 0.);
        let up = move |x: f32, y: f32| (c.0 + x, c.1 + y);
        match sym {
            Sym::Res => {
                let mut z = vec![(-18., 0.)];
                z.extend((0..6).map(|i| (-15. + 6. * i as f32, if i % 2 == 0 { -7. } else { 7. })));
                z.push((18., 0.));
                stroke(self, line(&z), INK);
            }
            Sym::Ind => {
                let z: Vec<P> = (0..=48)
                    .map(|i| {
                        let t = i as f32 / 48. * 4.;
                        let a = std::f32::consts::PI * t.fract();
                        let k = t.floor().min(3.);
                        if i == 48 {
                            (18., 0.)
                        } else {
                            (-18. + 9. * k + 4.5 * (1. - a.cos()), -8. * a.sin())
                        }
                    })
                    .collect();
                stroke(self, line(&z), INK);
            }
            Sym::Cap => {
                stroke(self, line(&[(-4., -13.), (-4., 13.)]), INK);
                stroke(self, line(&[(4., -13.), (4., 13.)]), INK);
            }
            Sym::Battery => {
                stroke(self, line(&[(-4., -14.), (-4., 14.)]), INK);
                stroke(self, line(&[(4., -7.), (4., 7.)]), INK);
            }
            Sym::Diode | Sym::Led => {
                // Conducts along the wire, or against it: a flyback diode, a Zener.
                let k = if name == "DUp" { -1. } else { 1. };
                let pts = line(&[(-8. * k, -9.), (-8. * k, 9.), (8. * k, 0.)]);
                self.g.push(Node::new(
                    format!("{key}f"),
                    Kind::Poly {
                        pts: pts.clone(),
                        color: if sym == Sym::Led {
                            SECTION_DOT_WAITING
                        } else {
                            INK
                        },
                        alpha: 1.,
                    },
                ));
                stroke(self, line(&[(8. * k, -9.), (8. * k, 9.)]), INK);
                if sym == Sym::Led {
                    for d in [0., 7.] {
                        let mut n = Node::line(
                            format!("{key}ray{d}"),
                            line(&[(-3. + d, -12.), (3. + d, -21.)]),
                            SECTION_DOT_WAITING,
                            1.3,
                        );
                        if let Kind::Line { arrow, .. } = &mut n.kind {
                            *arrow = true;
                        }
                        self.g.push(n);
                    }
                }
            }
            Sym::Switch => {
                stroke(self, line(&[(-14., 0.), (11., -12.)]), INK);
                for x in [-14., 14.] {
                    let q = p(x, 0.);
                    self.g.push(
                        Node::rect(format!("{key}t{x}"), INK, 2.5)
                            .at(q.0 - 2.5, q.1 - 2.5)
                            .size(5., 5.)
                            .enter(Enter::Pop),
                    );
                }
            }
            Sym::Dc => {
                ring(self, 16.);
                // + towards the top wire when it hangs, on the left when it lies.
                let (pl, mi) = (p(-7.5, 0.), p(7.5, 0.));
                stroke(self, vec![(pl.0 - 3.5, pl.1), (pl.0 + 3.5, pl.1)], INK);
                stroke(self, vec![(pl.0, pl.1 - 3.5), (pl.0, pl.1 + 3.5)], INK);
                stroke(self, vec![(mi.0 - 3.5, mi.1), (mi.0 + 3.5, mi.1)], INK);
            }
            Sym::Ac => {
                ring(self, 16.);
                let z = (0..=20).map(|i| {
                    let t = i as f32 / 20.;
                    up(-9. + 18. * t, -5.5 * (std::f32::consts::TAU * t).sin())
                });
                stroke(self, z.collect(), INK);
            }
            Sym::Current => {
                ring(self, 16.);
                // Pushes towards the top wire.
                let mut n = Node::line(format!("{key}i"), line(&[(9., 0.), (-9., 0.)]), INK, W);
                if let Kind::Line { arrow, .. } = &mut n.kind {
                    *arrow = true;
                }
                self.g.push(n);
            }
            Sym::Lamp => {
                ring(self, 16.);
                let d = 16. * std::f32::consts::FRAC_1_SQRT_2;
                stroke(self, vec![up(-d, -d), up(d, d)], INK);
                stroke(self, vec![up(-d, d), up(d, -d)], INK);
            }
            Sym::Npn | Sym::Mos => {
                // Always drawn upright: collector (drain) up, base (gate) to the left.
                stroke(self, vec![up(-12., -11.), up(-12., 11.)], INK);
                if sym == Sym::Npn {
                    stroke(self, vec![up(-12., -5.), up(0., -16.)], INK);
                    let mut e =
                        Node::line(format!("{key}e"), vec![up(-12., 5.), up(0., 16.)], INK, W);
                    if let Kind::Line { arrow, .. } = &mut e.kind {
                        *arrow = true;
                    }
                    self.g.push(e);
                } else {
                    stroke(self, vec![up(-17., -9.), up(-17., 9.)], INK);
                    stroke(self, vec![up(-12., -9.), up(0., -9.), up(0., -16.)], INK);
                    stroke(self, vec![up(-12., 9.), up(0., 9.), up(0., 16.)], INK);
                }
                let base = up(if sym == Sym::Npn { -12. } else { -17. }, 0.);
                match self
                    .taps
                    .iter()
                    .find(|t| t.0 == v && t.2 + 1 == self.col)
                    .map(|t| t.1)
                {
                    Some(t) => {
                        // Down beside its own column: further on it would run into what hangs there.
                        let x = self.gap.min(base.0 - 12.);
                        self.wire(format!("{key}far"), vec![t, (x, t.1), (x, base.1), base]);
                    }
                    None => {
                        self.wire(format!("{key}b"), vec![(base.0 - 18., base.1), base]);
                        let w = self.m.width(v, NAME);
                        self.g.push(
                            Node::text(format!("{key}bn"), v, NAME, TEXT)
                                .at(base.0 - 24. - w, base.1 - 9.)
                                .size(w, 18.),
                        );
                    }
                }
                let w = self.m.width(a, NAME);
                self.g.push(
                    Node::text(format!("{key}n"), a, NAME, TEXT)
                        .at(c.0 + 9., c.1 - 9.)
                        .size(w, 18.),
                );
                return;
            }
            Sym::Tap => {
                self.taps.push((a.into(), c, self.col));
                self.joint(key, c);
                let w = self.m.width(a, NAME);
                let q = if hang {
                    (c.0 + 9., c.1 - 19.)
                } else {
                    (c.0 - w / 2., c.1 - 26.)
                };
                self.g.push(
                    Node::text(format!("{key}n"), a, NAME, ACCENT_TEXT)
                        .at(q.0, q.1)
                        .size(w, 18.),
                );
                return;
            }
            Sym::Wire => return,
            Sym::Box => {
                let (hw, hh) = if hang {
                    (self.m.width(name, NAME) / 2. + 10., 15.)
                } else {
                    (body, 16.)
                };
                self.g.push(
                    Node::rect(format!("{key}o"), PILL, 4.)
                        .stroke(INK, W)
                        .at(c.0 - hw, c.1 - hh)
                        .size(2. * hw, 2. * hh)
                        .enter(Enter::Pop),
                );
                let w = self.m.width(name, NAME);
                self.g.push(
                    Node::text(format!("{key}k"), name, NAME, TEXT)
                        .at(c.0 - w / 2., c.1 - 9.)
                        .size(w, 18.),
                );
            }
        }
        let (aw, vw) = (self.m.width(a, NAME), self.m.width(v, VAL));
        let (q, r) = if hang {
            let x = c.0 + 22.;
            if v.is_empty() {
                ((x, c.1 - 9.), (x, 0.))
            } else {
                ((x, c.1 - 17.), (x, c.1))
            }
        } else {
            (
                (
                    c.0 - aw / 2.,
                    c.1 - 18. - if sym == Sym::Led { 24. } else { 16. },
                ),
                (c.0 - vw / 2., c.1 + 15.),
            )
        };
        self.g.push(
            Node::text(format!("{key}n"), a, NAME, TEXT)
                .at(q.0, q.1)
                .size(aw, 18.),
        );
        if !v.is_empty() {
            self.g.push(
                Node::text(format!("{key}v"), v, VAL, TEXT_SECONDARY)
                    .at(r.0, r.1)
                    .size(vw, 17.),
            );
        }
    }
}

/// Names of the points that drive a transistor.
fn controls<'a>(b: &'a Block, out: &mut Vec<&'a str>) {
    match &b.what {
        What::Series(bs) | What::Par(bs) => bs.iter().for_each(|b| controls(b, out)),
        What::Part(p, _, by) if matches!(kind(p), Sym::Npn | Sym::Mos) => out.push(by),
        _ => {}
    }
}

/// A column that begins with a signal coming in starts at that point: joined to the top wire it
/// would tie the signal to the supply. The first column does so only if it drives a transistor.
fn starts_loose(b: &Block, first: bool, controls: &[&str]) -> bool {
    let one = std::slice::from_ref(b);
    let bs = if let What::Series(bs) = &b.what {
        bs
    } else {
        one
    };
    let (mut comes_in, mut drives) = (false, false);
    for b in bs {
        match &b.what {
            What::Side(_, _, true) => comes_in = true,
            What::Part(p, a, _) if kind(p) == Sym::Tap => drives |= controls.contains(&a.as_str()),
            _ => break,
        }
    }
    comes_in && (drives || !first)
}

pub fn build(m: &dyn Measure, items: &[Value]) -> Option<Node> {
    let hangs = |v: &Value| {
        matches!(v, Value::Call { name, .. } if name == "Down") || matches!(v, Value::List { .. })
    };
    let blocks: Vec<(bool, Block)> = items
        .iter()
        .filter_map(|v| block(m, v, hangs(v), 0).map(|b| (hangs(v), b)))
        .collect();
    if blocks.is_empty() {
        return None;
    }
    let mut by = Vec::new();
    blocks.iter().for_each(|b| controls(&b.1, &mut by));
    let loose: Vec<bool> = blocks
        .iter()
        .enumerate()
        .map(|(i, (hang, b))| *hang && starts_loose(b, i == 0, &by))
        .collect();
    let deep = blocks
        .iter()
        .filter(|b| b.0)
        .map(|b| b.1.len)
        .fold(0., f32::max);
    let h = if deep > 0. {
        (deep + 28.).max(130.)
    } else {
        0.
    };
    let top = blocks
        .iter()
        .filter(|b| !b.0)
        .map(|b| b.1.lo)
        .fold(16., f32::max);
    let mut pen = Pen {
        m,
        g: Node::group("circuit"),
        taps: Vec::new(),
        col: 0,
        gap: 0.,
        loose: false,
    };
    let mut x = 0f32;
    // Where the top wire has got to, and the columns that reach the bottom one.
    let mut end: Option<f32> = None;
    let mut feet: Vec<f32> = Vec::new();
    let mut right = 0f32;
    let mut below = 0f32;
    for (i, (hang, b)) in blocks.iter().enumerate() {
        let key = format!("p{i}");
        pen.col = i;
        if *hang {
            pen.gap = x.max(right) + 9.;
            pen.loose = loose[i];
            let axis = x.max(right) + b.lo + if i == 0 { 0. } else { 18. };
            if let Some(e) = end.filter(|_| !loose[i]) {
                pen.wire(format!("{key}t"), vec![(e, top), (axis, top)]);
            }
            let lead = (h - b.len) / 2.;
            if !loose[i] {
                pen.wire(format!("{key}a"), vec![(axis, top), (axis, top + lead)]);
            }
            pen.wire(
                format!("{key}b"),
                vec![(axis, top + h - lead), (axis, top + h)],
            );
            pen.draw(b, &key, (axis, top + lead), true);
            // Three wires meet: a joint.
            if end.is_some() && !loose[i] && loose[i + 1..].contains(&false) {
                pen.g.push(
                    Node::rect(format!("{key}j"), WIRE, 3.)
                        .at(axis - 3., top - 3.)
                        .size(6., 6.)
                        .enter(Enter::Pop),
                );
            }
            feet.push(axis);
            if !loose[i] {
                end = Some(axis);
            }
            x = axis;
            right = axis + b.hi;
        } else {
            // Parts above the wire clear the labels of the column before; those reach right of it.
            let past = if i > 0 && loose[i - 1] { right } else { 0. };
            let start = end.unwrap_or(0.).max(past) + 8.;
            if let Some(e) = end {
                pen.wire(format!("{key}t"), vec![(e, top), (start, top)]);
            }
            pen.draw(b, &key, (start, top), false);
            end = Some(start + b.len);
            x = start + b.len;
            right = right.max(x);
            below = below.max(b.hi);
        }
    }
    // Ends in a part on the top wire: the loop closes through it. An open end is said with a Tap.
    if let (Some((false, b)), Some(e), false) = (blocks.last(), end, feet.is_empty())
        && !matches!(b.what, What::Part(p, ..) if kind(p) == Sym::Tap)
    {
        pen.wire(
            "close".into(),
            vec![(e, top), (e + 14., top), (e + 14., top + h)],
        );
        feet.push(e + 14.);
        right = right.max(e + 14.);
    }
    let mut bottom = top + h;
    if let (Some(a), Some(b)) = (feet.first().copied(), feet.last().copied()) {
        for (i, f) in feet.windows(2).enumerate() {
            pen.wire(format!("g{i}"), vec![(f[0], top + h), (f[1], top + h)]);
        }
        let g = if feet.len() > 1 { (a + b) / 2. } else { a };
        // Ground, under the middle of the bottom wire.
        pen.wire("gnd".into(), vec![(g, top + h), (g, top + h + 14.)]);
        for (i, r) in [11., 7., 3.].iter().enumerate() {
            let y = top + h + 14. + i as f32 * 5.;
            pen.g.push(Node::line(
                format!("gnd{i}"),
                vec![(g - r, y), (g + r, y)],
                WIRE,
                W,
            ));
        }
        bottom += 26.;
    }
    Some(pen.g.size(right.max(x), bottom.max(top + below)))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat;
    impl Measure for Flat {
        fn width(&self, s: &str, f: crate::node::Font) -> f32 {
            s.len() as f32 * f.size * 0.5
        }
    }

    /// Whether column `i` is wired to the top.
    fn on_top(src: &str, i: usize) -> bool {
        let doc = crate::lang::parse(&format!("root = Circuit(\"t\", {src})"), true);
        let Some(Value::Call { args, .. }) = doc.get("root").map(|s| &s.value) else {
            panic!("{src}")
        };
        let Value::List { items, .. } = &args[1] else {
            panic!("{src}")
        };
        let g = build(&Flat, items).unwrap();
        g.children.iter().any(|n| n.key == format!("p{i}a"))
    }

    #[test]
    fn a_driven_gate_is_not_tied_to_the_supply() {
        let gate = r#"Down([In("pin", R("Rg")), Tap("G"), R("Rpd")])"#;
        let load = r#"Down([L("M"), NMOS("Q", "G")])"#;
        let all = format!(r#"[Down([V("V")]), {gate}, {load}]"#);
        assert!(on_top(&all, 0) && !on_top(&all, 1) && on_top(&all, 2));
        assert!(!on_top(&format!("[{gate}, {load}]"), 0));
        // An output, or a point of a divider, does belong to the top wire.
        assert!(on_top(
            r#"[Down([V("V")]), R("R1"), Down([Tap("Vout"), R("R2")])]"#,
            2
        ));
        assert!(on_top(
            r#"[Down([V("V")]), R("R1"), Down([Out("Vout"), C("C1")])]"#,
            2
        ));
    }
}
