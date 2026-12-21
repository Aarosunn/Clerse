//! Boxes and wires: `Flow`, `Graph` and `Logic`, all placed by `layered`.
//!
//! Flow and graph lines read `a[Label] -> b[Label]: note`; a node is named where it first appears.
//! A line counts once its string is closed, so the picture grows one whole edge at a time.

use std::collections::HashMap;

use clerse_theme::tokens::*;

use super::{PANEL, marked, strings, text::paragraph};
use crate::lang::Value;
use crate::layered::{Edge, Layout, Options, layout};
use crate::motion::{along, length};
use crate::node::{Enter, Font, Kind, Measure, Node, P, centered};

const WIRE: u32 = LINE_ATTACHMENT;
const BOX: u32 = PILL;
pub const HOT: u32 = FOCUS_PILL;

#[derive(Default)]
struct Net {
    /// (id, label, highlighted)
    nodes: Vec<(String, String, bool)>,
    /// (from, to, label, arrow at end, arrow at start)
    edges: Vec<(usize, usize, String, bool, bool)>,
}

impl Net {
    fn node(&mut self, s: &str) -> Option<usize> {
        let (s, hot) = marked(s);
        let (id, label) = match s.find(['[', '(', '{']) {
            Some(i) if s.ends_with([']', ')', '}']) && i > 0 => {
                // One pair of brackets, or mermaid's doubled ones.
                let mut l = &s[i + 1..s.len() - 1];
                if l.len() > 2 && l.starts_with(['[', '(', '{']) && l.ends_with([']', ')', '}']) {
                    l = &l[1..l.len() - 1];
                }
                (
                    s[..i].trim(),
                    l.trim_matches(|c: char| c == '"' || c.is_whitespace()),
                )
            }
            _ => (s, ""),
        };
        let (label, hot2) = marked(label);
        if id.is_empty() {
            return None;
        }
        let i = self
            .nodes
            .iter()
            .position(|n| n.0 == id)
            .unwrap_or_else(|| {
                self.nodes.push((id.into(), id.into(), false));
                self.nodes.len() - 1
            });
        if !label.is_empty() {
            self.nodes[i].1 = label.into();
        }
        self.nodes[i].2 |= hot | hot2;
        Some(i)
    }

    fn line(&mut self, s: &str) {
        let (mut rest, mut prev) = (s, None::<(usize, bool, bool, String)>);
        loop {
            let cut = arrow(rest);
            let (mut part, next) = match cut {
                Some((a, b, ..)) => (&rest[..a], Some(&rest[b..])),
                None => (rest, None),
            };
            let mut note = String::new();
            // `-->|note| b`
            if let Some((l, r)) = part
                .trim_start()
                .strip_prefix('|')
                .and_then(|p| p.split_once('|'))
            {
                (note, part) = (l.trim().into(), r);
            }
            if let Some(i) = outside(part, |s| s.starts_with(':')) {
                (note, part) = (part[i + 1..].trim().into(), &part[..i]);
            }
            let Some(n) = self.node(part) else { return };
            if let Some((from, fwd, back, kept)) = prev.take() {
                let note = if note.is_empty() { kept } else { note };
                self.edges.push((from, n, note, fwd, back));
            }
            match (cut, next) {
                (Some((_, _, fwd, back)), Some(r)) => {
                    prev = Some((n, fwd, back, String::new()));
                    rest = r;
                }
                _ => return,
            }
        }
    }
}

/// First place outside brackets where `hit` holds.
fn outside(s: &str, hit: impl Fn(&str) -> bool) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth -= 1,
            _ if depth == 0 && hit(&s[i..]) => return Some(i),
            _ => {}
        }
    }
    None
}

/// (start, end, points forward, points back) of the first connector.
fn arrow(s: &str) -> Option<(usize, usize, bool, bool)> {
    const FORMS: [(&str, bool, bool); 13] = [
        ("<-->", true, true),
        ("<->", true, true),
        ("↔", true, true),
        ("-.->", true, false),
        ("--->", true, false),
        ("-->", true, false),
        ("==>", true, false),
        ("->", true, false),
        ("→", true, false),
        ("<-", false, true),
        ("---", false, false),
        ("--", false, false),
        (" - ", false, false),
    ];
    let at = outside(s, |r| FORMS.iter().any(|f| r.starts_with(f.0)))?;
    let f = FORMS.iter().find(|f| s[at..].starts_with(f.0))?;
    Some((at, at + f.0.len(), f.1, f.2))
}

fn net(lines: &[Value]) -> Option<Net> {
    let mut n = Net::default();
    for l in strings(lines) {
        l.split(['\n', ';']).for_each(|l| n.line(l));
    }
    (!n.nodes.is_empty()).then_some(n)
}

fn flip(p: P) -> P {
    (p.1, p.0)
}

/// Leave room for the parts of a drawing that sit outside its boxes.
fn margin(g: Node, m: f32) -> Node {
    let (w, h) = (g.w + 2. * m, g.h + 2. * m);
    let mut o = Node::group("m");
    o.push(g.at(m, m));
    o.size(w, h)
}

pub fn flow(m: &dyn Measure, lines: &[Value]) -> Option<Node> {
    const NAME: Font = Font::medium(13.5);
    const NOTE: Font = Font::ui(12.);
    let net = net(lines)?;
    let labels: Vec<Node> = net
        .nodes
        .iter()
        .map(|(_, l, _)| paragraph(m, "t", l, 180., NAME, TEXT))
        .collect();
    let sizes: Vec<P> = labels
        .iter()
        .map(|t| (t.h + 18., (t.w + 28.).max(64.)))
        .collect();
    let edges: Vec<Edge> = net
        .edges
        .iter()
        .map(|e| Edge {
            from: e.0,
            to: e.1,
            label: (!e.2.is_empty()).then(|| (18., m.width(&e.2, NOTE) + 12.)),
            pin: None,
        })
        .collect();
    let l = layout(
        &sizes,
        &edges,
        &Options {
            gap: 28.,
            channel: 18.,
            ties: true,
        },
    );
    let mut g = Node::group("flow");
    wires(&mut g, &net, &l);
    for (i, e) in net.edges.iter().enumerate() {
        if let Some((y, x)) = l.labels[i] {
            let w = m.width(&e.2, NOTE) + 10.;
            let mut b = Node::rect(edge_key(&net, i, "n"), PANEL, 4.)
                .at(x - w / 2., y - 9.)
                .size(w, 18.);
            b.push(centered(m, "t", &e.2, NOTE, TEXT_SECONDARY, w / 2., 9.));
            g.push(b);
        }
    }
    for (i, t) in labels.into_iter().enumerate() {
        let (y, x) = l.nodes[i];
        let (h, w) = sizes[i];
        let hot = net.nodes[i].2;
        let mut b = Node::rect(
            format!("n:{}", net.nodes[i].0),
            if hot { HOT } else { BOX },
            9.,
        )
        .stroke(if hot { ACCENT_OUTLINE } else { WINDOW_HAIRLINE }, 1.)
        .at(x - w / 2., y - h / 2.)
        .size(w, h)
        .enter(Enter::Pop);
        let (tw, th) = (t.w, t.h);
        b.push(t.at((w - tw) / 2., (h - th) / 2.));
        g.push(b);
    }
    Some(margin(g.size(l.size.1, l.size.0), 2.))
}

/// Same two ends twice: numbered, so each keeps its own key.
fn edge_key(net: &Net, i: usize, kind: &str) -> String {
    let e = &net.edges[i];
    let nth = net.edges[..i]
        .iter()
        .filter(|x| (x.0, x.1) == (e.0, e.1))
        .count();
    format!("{kind}:{}>{}#{nth}", net.nodes[e.0].0, net.nodes[e.1].0)
}

fn wires(g: &mut Node, net: &Net, l: &Layout) {
    for (i, e) in net.edges.iter().enumerate() {
        let pts: Vec<P> = l.edges[i].iter().map(|p| flip(*p)).collect();
        if pts.len() < 2 {
            continue;
        }
        let mut n = Node::line(edge_key(net, i, "e"), pts, WIRE, 1.5);
        if let Kind::Line {
            arrow,
            arrow_back,
            radius,
            ..
        } = &mut n.kind
        {
            (*arrow, *arrow_back, *radius) = (e.3, e.4, 8.);
        }
        g.push(n);
    }
}

/// Round nodes, straight edges: `A - B: 4`, `A -> C`. Highlight with `A*`.
pub fn graph(m: &dyn Measure, lines: &[Value]) -> Option<Node> {
    const NAME: Font = Font::medium(13.5);
    const NOTE: Font = Font::medium(12.);
    let net = net(lines)?;
    let widths: Vec<f32> = net
        .nodes
        .iter()
        .map(|n| (m.width(&n.1, NAME) + 18.).max(38.))
        .collect();
    let sizes: Vec<P> = widths.iter().map(|w| (*w, 38.)).collect();
    let edges: Vec<Edge> = net
        .edges
        .iter()
        .map(|e| Edge {
            from: e.0,
            to: e.1,
            label: None,
            pin: None,
        })
        .collect();
    let l = layout(
        &sizes,
        &edges,
        &Options {
            gap: 34.,
            channel: 30.,
            ties: true,
        },
    );
    let mut g = Node::group("graph");
    let mut notes = Vec::new();
    for (i, e) in net.edges.iter().enumerate() {
        if e.0 == e.1 {
            continue;
        }
        let twins = net.edges[..i].iter().any(|x| (x.0, x.1) == (e.1, e.0));
        let mut pts = vec![l.nodes[e.0]];
        pts.extend(&l.vias[i]);
        pts.push(l.nodes[e.1]);
        // The way back beside the way there, not on top of it.
        if twins && pts.len() == 2 {
            let (a, b) = (pts[0], pts[1]);
            let d = (b.0 - a.0).hypot(b.1 - a.1).max(1.);
            let mid = (
                (a.0 + b.0) / 2. - (b.1 - a.1) / d * 22.,
                (a.1 + b.1) / 2. + (b.0 - a.0) / d * 22.,
            );
            pts.insert(1, mid);
        }
        let hot = net.nodes[e.0].2 && net.nodes[e.1].2;
        let k = pts.len();
        let total = length(&pts);
        let from = along(&pts, edge_of(widths[e.0], pts[0], pts[1]));
        let back: Vec<P> = pts.iter().rev().copied().collect();
        let to = along(
            &back,
            edge_of(widths[e.1], pts[k - 1], pts[k - 2]) + if e.3 { 2. } else { 0. },
        );
        let at = along(&pts, total * if k > 2 { 0.42 } else { 0.5 });
        (pts[0], pts[k - 1]) = (from, to);
        let mut n = Node::line(
            edge_key(&net, i, "e"),
            pts,
            if hot { ACCENT_OUTLINE } else { WIRE },
            if hot { 2. } else { 1.5 },
        );
        if let Kind::Line {
            arrow,
            arrow_back,
            radius,
            ..
        } = &mut n.kind
        {
            (*arrow, *arrow_back, *radius) = (e.3, e.4, 24.);
        }
        g.push(n);
        if !e.2.is_empty() {
            let w = m.width(&e.2, NOTE) + 10.;
            let mut b = Node::rect(edge_key(&net, i, "n"), PANEL, 5.)
                .at(at.0 - w / 2., at.1 - 9.)
                .size(w, 18.);
            b.push(centered(m, "t", &e.2, NOTE, TEXT_PROSE, w / 2., 9.));
            notes.push(b);
        }
    }
    g.children.extend(notes);
    for (i, (id, label, hot)) in net.nodes.iter().enumerate() {
        g.push(disc(
            m,
            &format!("n:{id}"),
            label,
            *hot,
            widths[i],
            l.nodes[i],
        ));
    }
    Some(margin(g.size(l.size.0, l.size.1), 2.))
}

/// How far from its centre a pill of width `w` ends, towards `to`.
fn edge_of(w: f32, from: P, to: P) -> f32 {
    let (dx, dy) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
    let d = dx.hypot(dy).max(0.01);
    19. + (w / 2. - 19.) * dx / d
}

/// A round node, a pill when its label is long.
pub fn disc(m: &dyn Measure, key: &str, label: &str, hot: bool, w: f32, at: P) -> Node {
    let mut n = Node::rect(key, if hot { HOT } else { BOX }, 19.)
        .stroke(
            if hot {
                ACCENT_OUTLINE
            } else {
                MINIMAP_TILE_IN_VIEW
            },
            1.5,
        )
        .at(at.0 - w / 2., at.1 - 19.)
        .size(w, 38.)
        .enter(Enter::Pop);
    n.push(centered(
        m,
        "t",
        label,
        Font::medium(13.5),
        TEXT,
        w / 2.,
        19.,
    ));
    n
}

// ---- logic gates

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Name(String),
    Gate(String, Vec<Expr>),
}

/// `XOR(A, B)`, `NOT(A AND B)`, `A & !B`: calls and infix, as either gets written.
struct Logic {
    c: Vec<char>,
    i: usize,
    depth: usize,
}

impl Logic {
    fn ws(&mut self) {
        while self.c.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn word(&mut self) -> String {
        self.ws();
        let s = self.i;
        while self
            .c
            .get(self.i)
            .is_some_and(|c| c.is_alphanumeric() || "_'".contains(*c))
        {
            self.i += 1;
        }
        self.c[s..self.i].iter().collect()
    }
    fn infix(&mut self) -> Option<(&'static str, u8)> {
        let at = self.i;
        let w = self.word();
        let op = match w.to_uppercase().as_str() {
            "OR" => ("OR", 1),
            "NOR" => ("NOR", 1),
            "XOR" => ("XOR", 2),
            "XNOR" => ("XNOR", 2),
            "AND" => ("AND", 3),
            "NAND" => ("NAND", 3),
            "" => {
                self.ws();
                let op = match self.c.get(self.i)? {
                    '|' | '+' | '∨' => ("OR", 1),
                    '^' | '⊕' => ("XOR", 2),
                    '&' | '*' | '·' | '∧' => ("AND", 3),
                    _ => return None,
                };
                self.i += 1;
                if matches!(self.c.get(self.i), Some('|' | '&')) {
                    self.i += 1;
                }
                return Some(op);
            }
            _ => {
                self.i = at;
                return None;
            }
        };
        Some(op)
    }
    fn expr(&mut self, least: u8) -> Option<Expr> {
        self.depth += 1;
        if self.depth > 40 {
            return None;
        }
        let mut a = self.atom()?;
        loop {
            let at = self.i;
            match self.infix() {
                Some((op, p)) if p >= least => {
                    let b = self.expr(p + 1)?;
                    a = match a {
                        // a AND b AND c is one gate.
                        Expr::Gate(o, mut v)
                            if o == op && !op.starts_with('N') && op != "XNOR" && v.len() < 4 =>
                        {
                            v.push(b);
                            Expr::Gate(o, v)
                        }
                        a => Expr::Gate(op.into(), vec![a, b]),
                    };
                }
                _ => {
                    self.i = at;
                    self.depth -= 1;
                    return Some(a);
                }
            }
        }
    }
    fn atom(&mut self) -> Option<Expr> {
        self.ws();
        match self.c.get(self.i)? {
            '(' => {
                self.i += 1;
                let e = self.expr(1)?;
                self.ws();
                // Its `)`, unless the text ends first.
                self.i = (self.i + 1).min(self.c.len());
                Some(e)
            }
            '!' | '~' | '¬' => {
                self.i += 1;
                self.depth += 1;
                if self.depth > 40 {
                    return None;
                }
                Some(Expr::Gate("NOT".into(), vec![self.atom()?]))
            }
            _ => {
                let w = self.word();
                if w.is_empty() {
                    return None;
                }
                self.ws();
                if self.c.get(self.i) == Some(&'(') {
                    self.i += 1;
                    let mut args = Vec::new();
                    loop {
                        self.ws();
                        match self.c.get(self.i) {
                            Some(')') => {
                                self.i += 1;
                                break;
                            }
                            Some(',') => self.i += 1,
                            Some(_) => args.push(self.expr(1)?),
                            None => break,
                        }
                    }
                    return Some(Expr::Gate(w.to_uppercase(), args));
                }
                if w.eq_ignore_ascii_case("not") {
                    self.depth += 1;
                    if self.depth > 40 {
                        return None;
                    }
                    return Some(Expr::Gate("NOT".into(), vec![self.atom()?]));
                }
                Some(Expr::Name(w))
            }
        }
    }
}

#[derive(Default)]
struct Board {
    /// (key, what)
    parts: Vec<(String, Part)>,
    /// (from, to, input pin)
    wires: Vec<(usize, usize, usize)>,
}

enum Part {
    Input(String),
    Output(String),
    Gate(String, usize),
}

impl Board {
    fn add(&mut self, e: &Expr, names: &HashMap<String, Expr>, busy: &mut Vec<String>) -> usize {
        match e {
            Expr::Name(n) => {
                if let Some(d) = names
                    .get(n)
                    .filter(|d| !matches!(d, Expr::Name(x) if x == n))
                {
                    let key = format!("g:{n}");
                    if let Some(i) = self.parts.iter().position(|p| p.0 == key) {
                        return i;
                    }
                    if busy.contains(n) || busy.len() > 60 {
                        return self.input(n);
                    }
                    busy.push(n.clone());
                    let at = self.gate(&key, d, names, busy);
                    busy.pop();
                    return at;
                }
                self.input(n)
            }
            Expr::Gate(..) => {
                // The same gate on the same inputs is drawn once.
                let key = format!("x:{e:?}");
                match self.parts.iter().position(|p| p.0 == key) {
                    Some(i) => i,
                    None => self.gate(&key, e, names, busy),
                }
            }
        }
    }
    fn input(&mut self, n: &str) -> usize {
        let key = format!("i:{n}");
        self.parts
            .iter()
            .position(|p| p.0 == key)
            .unwrap_or_else(|| {
                self.parts.push((key, Part::Input(n.into())));
                self.parts.len() - 1
            })
    }
    fn gate(
        &mut self,
        key: &str,
        e: &Expr,
        names: &HashMap<String, Expr>,
        busy: &mut Vec<String>,
    ) -> usize {
        let Expr::Gate(op, args) = e else {
            return self.add(e, names, busy);
        };
        // Its place first, so a loop back to it finds it.
        let at = self.parts.len();
        self.parts
            .push((key.into(), Part::Gate(op.clone(), args.len())));
        for (pin, a) in args.iter().enumerate() {
            let from = self.add(a, names, busy);
            self.wires.push((from, at, pin));
        }
        at
    }
}

const GATE_W: f32 = 56.;

fn gate_h(pins: usize) -> f32 {
    (pins as f32 * 18.).max(38.)
}

fn pin_at(pin: usize, pins: usize) -> f32 {
    (pin as f32 - (pins as f32 - 1.) / 2.) * 18.
}

/// `Logic(title?, ["S = XOR(A, B)", …])`
pub fn logic(m: &dyn Measure, lines: &[Value]) -> Option<Node> {
    const NAME: Font = Font::medium(13.5);
    let mut names: HashMap<String, Expr> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for l in strings(lines) {
        let Some((n, e)) = l.split_once('=') else {
            continue;
        };
        let mut p = Logic {
            c: e.chars().collect(),
            i: 0,
            depth: 0,
        };
        if let Some(e) = p.expr(1) {
            let n = n.trim().to_string();
            order.retain(|o| *o != n);
            order.push(n.clone());
            names.insert(n, e);
        }
    }
    if order.is_empty() {
        return None;
    }
    let mut b = Board::default();
    let mut outs: Vec<(String, usize)> = Vec::new();
    for n in &order {
        let at = b.add(&Expr::Name(n.clone()), &names, &mut Vec::new());
        outs.push((n.clone(), at));
    }
    let used: Vec<bool> = outs
        .iter()
        .map(|(_, at)| b.wires.iter().any(|w| w.0 == *at))
        .collect();
    let all_used = used.iter().all(|u| *u);
    for ((n, at), used) in outs.into_iter().zip(used) {
        if !used || all_used {
            b.parts.push((format!("o:{n}"), Part::Output(n)));
            b.wires.push((at, b.parts.len() - 1, 0));
        }
    }
    // Inputs first, so they stand in the order they were named.
    let rank = |p: &Part| usize::from(!matches!(p, Part::Input(_)));
    let mut perm: Vec<usize> = (0..b.parts.len()).collect();
    perm.sort_by_key(|i| rank(&b.parts[*i].1));
    let mut new = vec![0; perm.len()];
    perm.iter()
        .enumerate()
        .for_each(|(to, from)| new[*from] = to);
    let mut parts: Vec<Option<(String, Part)>> = b.parts.into_iter().map(Some).collect();
    let parts: Vec<(String, Part)> = perm
        .iter()
        .map(|i| parts[*i].take().expect("once each"))
        .collect();
    let wires: Vec<(usize, usize, usize)> =
        b.wires.iter().map(|w| (new[w.0], new[w.1], w.2)).collect();

    let sizes: Vec<P> = parts
        .iter()
        .map(|(_, p)| match p {
            Part::Input(n) | Part::Output(n) => (m.width(n, NAME) + 12., 24.),
            Part::Gate(op, k) => (box_w(m, op), gate_h(*k)),
        })
        .collect();
    let pins = |i: usize| {
        if let Part::Gate(_, k) = &parts[i].1 {
            *k
        } else {
            1
        }
    };
    let place = |wires: &[(usize, usize, usize)]| {
        let edges: Vec<Edge> = wires
            .iter()
            .map(|(from, to, pin)| Edge {
                from: *from,
                to: *to,
                label: None,
                pin: Some(pin_at(*pin, pins(*to))),
            })
            .collect();
        layout(
            &sizes,
            &edges,
            &Options {
                gap: 20.,
                channel: 16.,
                ties: false,
            },
        )
    };
    let mut wires = wires;
    let mut l = place(&wires);
    // Swapping the inputs of these changes nothing but how the wires cross: take them in the order
    // they come in.
    for _ in 0..2 {
        let before = wires.clone();
        for (at, (_, p)) in parts.iter().enumerate() {
            let Part::Gate(op, _) = p else { continue };
            if !matches!(op.as_str(), "AND" | "OR" | "NAND" | "NOR" | "XOR" | "XNOR") {
                continue;
            }
            let mut into: Vec<usize> = (0..wires.len()).filter(|i| wires[*i].1 == at).collect();
            into.sort_by(|a, b| {
                let y = |i: usize| {
                    let from = l.nodes[wires[i].0];
                    // Feedback comes from underneath.
                    if from.0 >= l.nodes[at].0 {
                        f32::MAX
                    } else {
                        l.vias[i].last().map_or(from.1, |v| v.1)
                    }
                };
                y(*a).total_cmp(&y(*b)).then(wires[*a].2.cmp(&wires[*b].2))
            });
            into.iter()
                .enumerate()
                .for_each(|(pin, i)| wires[*i].2 = pin);
        }
        if wires == before {
            break;
        }
        l = place(&wires);
    }
    let mut g = Node::group("logic");
    let mut bottom = l.size.1;
    let mut routes: Vec<Vec<P>> = Vec::new();
    for (i, w) in wires.iter().enumerate() {
        let mut pts = l.edges[i].clone();
        // Feedback: out of the gate's own output, under everything, and in at the pin.
        if w.0 == w.1 || pts.first().zip(pts.last()).is_some_and(|(a, b)| a.0 > b.0) {
            bottom += 14.;
            let a = l.nodes[w.0];
            let out = (a.0 + sizes[w.0].0 / 2., a.1);
            let t = l.nodes[w.1];
            let into = (t.0 - sizes[w.1].0 / 2., t.1 + pin_at(w.2, pins(w.1)));
            pts = vec![
                out,
                (out.0 + 9., out.1),
                (out.0 + 9., bottom),
                (into.0 - 9., bottom),
                (into.0 - 9., into.1),
                into,
            ];
        }
        let mut n = Node::line(
            format!(
                "w:{}>{}.{}",
                parts[w.0].0,
                parts[w.1].0,
                wires[..i]
                    .iter()
                    .filter(|x| (x.0, x.1) == (w.0, w.1))
                    .count()
            ),
            pts.clone(),
            WIRE,
            1.5,
        );
        if let Kind::Line { radius, .. } = &mut n.kind {
            *radius = 5.;
        }
        g.push(n);
        routes.push(pts);
    }
    // A dot where one signal splits.
    let mut dots: Vec<P> = Vec::new();
    for (i, a) in wires.iter().enumerate() {
        for (j, b) in wires.iter().enumerate().take(i) {
            if a.0 == b.0 {
                let p = part_ways(&routes[i], &routes[j]);
                if !dots.iter().any(|d| (d.0 - p.0).hypot(d.1 - p.1) < 3.) {
                    dots.push(p);
                    g.push(
                        Node::rect(format!("j{i}-{j}"), TEXT_PROSE, 3.)
                            .at(p.0 - 3., p.1 - 3.)
                            .size(6., 6.)
                            .enter(Enter::Pop),
                    );
                }
            }
        }
    }
    for (i, (key, p)) in parts.iter().enumerate() {
        let (x, y) = l.nodes[i];
        let (w, h) = sizes[i];
        g.push(match p {
            Part::Input(n) | Part::Output(n) => {
                let mut t = Node::group(key.clone())
                    .at(x - w / 2., y - h / 2.)
                    .size(w, h);
                t.push(centered(m, "t", n, NAME, TEXT, w / 2., h / 2.));
                t
            }
            Part::Gate(op, k) => gate(m, key, op, *k, w, h).at(x - w / 2., y - h / 2.),
        });
    }
    Some(margin(g.size(l.size.0, bottom), 4.))
}

fn box_w(m: &dyn Measure, op: &str) -> f32 {
    match op {
        "AND" | "NAND" | "OR" | "NOR" | "XOR" | "XNOR" => GATE_W,
        "NOT" | "BUF" => 44.,
        op => m.width(op, Font::medium(12.5)) + 26.,
    }
}

/// Where two routes from the same start stop being the same.
fn part_ways(a: &[P], b: &[P]) -> P {
    let most = length(a).min(length(b));
    let mut d = 0.;
    while d < most {
        let (p, q) = (along(a, d), along(b, d));
        if (p.0 - q.0).hypot(p.1 - q.1) > 0.8 {
            break;
        }
        d += 1.;
    }
    along(a, (d - 1.).max(0.))
}

fn gate(m: &dyn Measure, key: &str, op: &str, pins: usize, w: f32, h: f32) -> Node {
    let mut g = Node::group(key).size(w, h);
    let c = h / 2.;
    let inverted = matches!(op, "NAND" | "NOR" | "XNOR" | "NOT");
    let end = if inverted { w - 9. } else { w - 1. };
    let arc = |from: P, ctrl: P, to: P| {
        (0..=12).map(move |i| {
            let t = i as f32 / 12.;
            let u = 1. - t;
            (
                u * u * from.0 + 2. * u * t * ctrl.0 + t * t * to.0,
                u * u * from.1 + 2. * u * t * ctrl.1 + t * t * to.1,
            )
        })
    };
    let round_back = matches!(op, "OR" | "NOR" | "XOR" | "XNOR");
    let mut pts: Vec<P> = Vec::new();
    match op {
        "AND" | "NAND" => {
            let flat = (end - c).max(end * 0.35);
            pts.extend([(0., 0.), (flat, 0.)]);
            pts.extend((1..12).map(|i| {
                let a = std::f32::consts::PI * (i as f32 / 12. - 0.5);
                (flat + (end - flat) * a.cos(), c + c * a.sin())
            }));
            pts.extend([(flat, h), (0., h)]);
        }
        "NOT" | "BUF" => pts.extend([(0., c - 15.), (end, c), (0., c + 15.)]),
        _ if round_back => {
            let x = if op.starts_with('X') { 7. } else { 0. };
            pts.extend(arc((x, 0.), (end * 0.62 + x * 0.4, 0.), (end, c)));
            pts.extend(arc((end, c), (end * 0.62 + x * 0.4, h), (x, h)));
            pts.extend(arc((x, h), (x + 14., c), (x, 0.)));
        }
        _ => {
            g.push(
                Node::rect("box", BOX, 6.)
                    .stroke(TEXT_SECONDARY, 1.5)
                    .size(w, h)
                    .enter(Enter::Pop),
            );
            g.push(centered(m, "t", op, Font::medium(12.5), TEXT, w / 2., c));
            return g;
        }
    }
    if round_back {
        // The pins reach the hollow back.
        for i in 0..pins {
            let y = c + pin_at(i, pins);
            let t = (y / h).clamp(0., 1.);
            let x = 28. * t * (1. - t) + if op.starts_with('X') { 7. } else { 0. };
            g.push(Node::line(
                format!("p{i}"),
                vec![(0., y), (x, y)],
                WIRE,
                1.5,
            ));
        }
    }
    g.push(Node::new(
        "body",
        Kind::Poly {
            pts: pts.clone(),
            color: BOX,
            alpha: 1.,
        },
    ));
    pts.push(pts[0]);
    g.push(Node::line("edge", pts, TEXT_SECONDARY, 1.5).enter(Enter::Fade));
    if op.starts_with('X') {
        g.push(
            Node::line(
                "back",
                arc((0., h), (14., c), (0., 0.)).collect(),
                TEXT_SECONDARY,
                1.5,
            )
            .enter(Enter::Fade),
        );
    }
    if inverted {
        g.push(
            Node::rect("inv", PANEL, 4.)
                .stroke(TEXT_SECONDARY, 1.5)
                .at(end, c - 4.)
                .size(8., 8.)
                .enter(Enter::Pop),
        );
    }
    if op != "NOT" && op != "BUF" {
        let x = if round_back { end * 0.55 } else { end * 0.46 };
        g.push(centered(
            m,
            "t",
            op,
            Font::medium(10.),
            TEXT_SECONDARY,
            x,
            c,
        ));
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_lines_as_models_write_them() {
        let mut n = Net::default();
        for l in [
            "ui[GPUI client] -> d[Daemon (Rust)]: NDJSON: both ways",
            "d <-> db",
            "A --> B --> C",
            "x -->|yes| y",
            "A - B: 4",
            "main-loop -> A",
        ] {
            n.line(l);
        }
        assert_eq!(n.nodes[0].1, "GPUI client");
        assert_eq!(n.nodes[1].1, "Daemon (Rust)");
        assert_eq!(n.edges[0].2, "NDJSON: both ways");
        assert!(n.edges[1].3 && n.edges[1].4);
        assert_eq!(n.edges.len(), 7);
        assert_eq!(n.edges[4].2, "yes");
        assert_eq!(n.edges[5].2, "4");
        assert_eq!(n.nodes.last().unwrap().0, "main-loop");
    }

    #[test]
    fn logic_reads_calls_and_infix() {
        let p = |s: &str| {
            Logic {
                c: s.chars().collect(),
                i: 0,
                depth: 0,
            }
            .expr(1)
            .unwrap()
        };
        assert_eq!(p("XOR(A, B)"), p("A ^ B"));
        assert_eq!(p("OR(AND(A,B), NOT(C))"), p("A AND B OR NOT C"));
        assert!(matches!(p("A & B & C"), Expr::Gate(o, v) if o == "AND" && v.len() == 3));
    }
}
