//! From a parsed reply to a tree of drawable nodes at a given width.
//!
//! Every builder takes whatever part of its arguments has arrived. A name that is not written yet
//! holds its room with a skeleton; a statement nothing can draw shows as its own source.

mod chart;
mod circuit;
mod diagram;
mod structures;
mod table;
mod text;

use clerse_theme::tokens::*;

use crate::lang::{Block, Doc, Value};
use crate::node::{Cue, Enter, Font, Kind, Measure, Node};
use crate::score;

/// Series colours, fixed order (checked for colour blindness and contrast on the panel fill).
pub const SERIES: [u32; 4] = [0xD06A48, 0x4F8FC4, 0x9A9A35, 0xB06FBC];
pub const PANEL: u32 = MENU_CARD;
const PAD: f32 = 16.;
const GAP: f32 = 12.;
/// Key of the outline that stands for what is to come; `motion` lets a panel grow out of it.
pub const HOLD: &str = "hold";
/// Its height where a diagram is on its way: about what a small one takes.
const HOLD_H: f32 = 150.;

pub const TITLE: Font = Font::semi(14.);
pub const BODY: Font = Font::ui(14.);
pub const SMALL: Font = Font::ui(12.5);

/// How a reply comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    /// Every part at once, wherever it has got to.
    Direct,
    /// Outlines first; the kinds of `is_drawn` wait for their whole text and are then drawn in the
    /// order a person would.
    #[default]
    Drawn,
}

/// The one switch: which figures are drawn stroke by stroke.
fn is_drawn(name: &str) -> bool {
    matches!(name, "Tree" | "Logic" | "Circuit" | "Plot")
}

pub struct Cx<'a> {
    pub doc: &'a Doc,
    pub m: &'a dyn Measure,
    pub look: Look,
}

/// The arguments of a call: an optional leading title, then the rest by position.
pub struct Args<'a> {
    all: &'a [Value],
    pub done: bool,
}

impl<'a> Args<'a> {
    pub fn get(&self, i: usize) -> Option<&'a Value> {
        self.all.get(i)
    }
    pub fn str(&self, i: usize) -> &'a str {
        self.get(i).and_then(Value::str).unwrap_or("")
    }
    pub fn list(&self, i: usize) -> &'a [Value] {
        self.get(i).map_or(&[], Value::list)
    }
    /// The title, and the arguments after it (`Bar([..], [..])` leaves the title out).
    pub fn titled(self) -> (&'a str, Args<'a>) {
        match self.all.first() {
            Some(Value::Str { s, .. }) => (
                s,
                Args {
                    all: &self.all[1..],
                    ..self
                },
            ),
            _ => ("", self),
        }
    }
}

/// Finished strings (and bare numbers) of a list: what diagrams are built from, so no half-typed
/// name makes a node of its own.
pub fn strings(v: &[Value]) -> Vec<String> {
    v.iter()
        .filter(|v| v.done() && !matches!(v, Value::Null))
        .map(Value::text)
        .collect()
}

/// A trailing `*` marks the thing to look at.
pub fn marked(s: &str) -> (&str, bool) {
    let t = s.trim();
    t.strip_suffix('*').map_or((t, false), |x| (x.trim(), true))
}

/// The whole reply.
pub fn reply(blocks: &[Block], ended: bool, m: &dyn Measure, w: f32, look: Look) -> Node {
    let mut root = Node::group("reply");
    let mut y = 0.;
    for (i, b) in blocks.iter().enumerate() {
        let n = match b {
            Block::Markdown(t) => Some(text::markdown(m, &format!("md{i}"), t, w)),
            Block::Ui(doc) => ui(&Cx { doc, m, look }, &format!("ui{i}"), w, ended),
        };
        if let Some(n) = n {
            let n = n.at(0., y);
            y += n.h + 16.;
            root.push(n);
        }
    }
    // Until there is UI, one shape says more is coming. The first outlines grow out of it.
    if look == Look::Drawn && !ended && !blocks.iter().any(|b| matches!(b, Block::Ui(_))) {
        root.push(outline("wait", 132., 34.).at(0., y));
        y += 34. + 16.;
    }
    root.size(w, (y - 16.).max(0.))
}

fn ui(cx: &Cx, key: &str, w: f32, ended: bool) -> Option<Node> {
    if cx.doc.get("root").is_some() {
        let n = named(cx, "root", w, false, 0)?;
        let mut g = Node::group(key).size(n.w, n.h);
        g.push(n);
        return Some(g);
    }
    // No root (yet): what nothing else refers to, in the order it was written.
    let mut used = Vec::new();
    cx.doc.stmts.iter().for_each(|s| refs(&s.value, &mut used));
    let tops: Vec<Node> = cx
        .doc
        .stmts
        .iter()
        .filter(|s| !used.contains(&s.name.as_str()))
        .filter_map(|s| named(cx, &s.name, w, false, 0))
        .collect();
    if tops.is_empty() && !ended && !cx.doc.done {
        if cx.look == Look::Drawn {
            let mut g = Node::group(key).size(w, 72.);
            g.push(hold(cx, "", w));
            return Some(g);
        }
        return Some(skeleton(key, w));
    }
    (!tops.is_empty()).then(|| column(key, tops, w, GAP))
}

fn refs<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::Ref(n) => out.push(n),
        Value::List { items, .. } => items.iter().for_each(|v| refs(v, out)),
        Value::Call { args, .. } => args.iter().for_each(|v| refs(v, out)),
        _ => {}
    }
}

fn skeleton(key: &str, w: f32) -> Node {
    Node::new(key, Kind::Skeleton).size(w, 72.)
}

fn outline(key: &str, w: f32, h: f32) -> Node {
    Node::new(key, Kind::Outline).size(w, h)
}

/// The place of a statement that can't be drawn yet.
fn hold(cx: &Cx, name: &str, w: f32) -> Node {
    match cx.look {
        // Always the same key, so a name being typed stays one outline.
        Look::Drawn => outline(HOLD, w, 72.),
        Look::Direct => skeleton(&format!("{name}~"), w),
    }
}

pub fn column(key: &str, items: Vec<Node>, w: f32, gap: f32) -> Node {
    let mut g = Node::group(key);
    let mut y = 0.;
    for n in items {
        let n = n.at(0., y);
        y += n.h + gap;
        g.push(n);
    }
    g.size(w, (y - gap).max(0.))
}

/// Draw the statement called `name`.
fn named(cx: &Cx, name: &str, w: f32, inside: bool, depth: usize) -> Option<Node> {
    if depth > 12 {
        return None; // refers to itself
    }
    match cx.doc.get(name) {
        Some(s) => match value(cx, name, &s.value, w, inside, depth) {
            Some(n) => Some(n),
            // Nothing draws it, and that is not because a part of it is still to come.
            None if s.done && (cx.doc.done || whole(cx, &s.value, &mut 1500)) => {
                Some(text::source(cx.m, name, &s.src, w))
            }
            None => Some(hold(cx, name, w)),
        },
        None if cx.doc.done => None,
        None => Some(hold(cx, name, w)),
    }
}

/// `inside`: already in a panel, so figures don't draw another. `None`: can't be drawn (yet).
fn value(cx: &Cx, key: &str, v: &Value, w: f32, inside: bool, depth: usize) -> Option<Node> {
    let (name, args) = match v {
        Value::Ref(n) => return named(cx, n, w, inside, depth + 1),
        Value::Str { s, .. } => return Some(text::paragraph(cx.m, key, s, w, BODY, TEXT_PROSE)),
        Value::List { items, .. } => {
            return Some(column(key, children(cx, items, w, inside, depth), w, GAP));
        }
        Value::Call { name, args, done } => (
            name.as_str(),
            Args {
                all: args,
                done: *done,
            },
        ),
        _ => return None,
    };
    let mut room = 1500;
    let ready = cx.doc.done || args.done && args.all.iter().all(|v| whole(cx, v, &mut room));
    // A figure's parts may have been given names of their own (`load = Down([..])`).
    let inline;
    let args = if is_box(name, &args) {
        args
    } else {
        let mut room = 1500;
        inline = args
            .all
            .iter()
            .map(|v| inlined(cx, v, &mut Vec::new(), &mut room))
            .collect::<Vec<_>>();
        Args {
            all: &inline,
            done: args.done,
        }
    };
    let figure = |title: &str, body: Option<Node>| Some(panel(cx.m, key, title, body, w, inside));
    let fw = if inside { w } else { w - 2. * PAD };
    match name {
        "Col" | "Column" | "Stack"
            if cx.look == Look::Drawn
                && !cx.doc.done
                && args.list(0).is_empty()
                && (name != "Stack" || is_layout(&args)) =>
        {
            None
        }
        "Col" | "Column" | "Stack" if name != "Stack" || is_layout(&args) => {
            let items = children(cx, args.list(0), w, inside, depth);
            Some(column(key, items, w, GAP))
        }
        // How many fit side by side depends on how many there are and of what kind: wait for the
        // last name and the first item.
        "Row" if !args.get(0).is_some_and(Value::done) || !known(cx, args.list(0)) => None,
        "Row" => Some(row(cx, key, args.list(0), w, inside, depth)),
        "Card" => {
            let (title, a) = args.titled();
            let items = match a.get(0) {
                Some(Value::List { items, .. }) => children(cx, items, fw, true, depth),
                Some(v) => value(cx, "0", v, fw, true, depth).into_iter().collect(),
                None => Vec::new(),
            };
            let body = (!items.is_empty()).then(|| column("body", items, fw, GAP));
            figure(title, body)
        }
        "Text" | "Markdown" => Some(text::markdown(cx.m, key, args.str(0), w)),
        "Stat" => Some(stat(cx.m, key, &args, w, inside)),
        "Steps" => {
            let (title, a) = args.titled();
            figure(title, Some(steps(cx, a.list(0), fw)))
        }
        "Option" => Some(option(cx.m, key, &args, w)),
        "Table" => {
            let (title, a) = args.titled();
            figure(title, table::build(cx.m, &a, fw))
        }
        "Bar" | "Line" => {
            let (title, a) = args.titled();
            figure(title, chart::build(cx.m, &a, fw, name == "Line"))
        }
        "Plot" => {
            let (title, a) = args.titled();
            figure(title, stage(cx, name, ready, chart::plot(cx.m, &a, fw), fw))
        }
        "Flow" | "Graph" | "Logic" => {
            let (title, a) = args.titled();
            let body = match name {
                "Flow" => diagram::flow(cx.m, a.list(0)),
                "Graph" => diagram::graph(cx.m, a.list(0)),
                _ => diagram::logic(cx.m, a.list(0)),
            };
            figure(title, stage(cx, name, ready, body, fw))
        }
        "Tree" | "Heap" | "Array" | "LinkedList" | "Stack" | "Queue" | "HashTable" => {
            let (title, a) = args.titled();
            figure(
                title,
                stage(cx, name, ready, structures::build(cx.m, name, &a, fw), fw),
            )
        }
        "Circuit" => {
            let (title, a) = args.titled();
            figure(
                title,
                stage(cx, name, ready, circuit::build(cx.m, a.list(0)), fw),
            )
        }
        _ => None,
    }
}

/// Holds components, which it draws by name.
fn is_box(name: &str, a: &Args) -> bool {
    matches!(name, "Col" | "Column" | "Row" | "Card") || name == "Stack" && is_layout(a)
}

/// The value with every name that is a statement replaced by what it stands for. `open`: the names
/// being replaced, so one that holds itself ends; `room`: how much there may be in all.
fn inlined<'a>(cx: &'a Cx, v: &'a Value, open: &mut Vec<&'a str>, room: &mut usize) -> Value {
    if *room == 0 {
        return Value::Null;
    }
    *room -= 1;
    match v {
        Value::Ref(n) if open.contains(&n.as_str()) => Value::Null,
        Value::Ref(n) => {
            let Some(s) = cx.doc.get(n) else {
                return v.clone();
            };
            open.push(n);
            let v = inlined(cx, &s.value, open, room);
            open.pop();
            v
        }
        Value::List { items, done } => Value::List {
            items: items.iter().map(|v| inlined(cx, v, open, room)).collect(),
            done: *done,
        },
        Value::Call { name, args, done } => Value::Call {
            name: name.clone(),
            args: args.iter().map(|v| inlined(cx, v, open, room)).collect(),
            done: *done,
        },
        v => v.clone(),
    }
}

/// `Stack` is a data structure here, but a model may mean a column: then it holds components.
fn is_layout(a: &Args) -> bool {
    a.list(0)
        .iter()
        .any(|v| matches!(v, Value::Ref(_) | Value::Call { .. }))
}

fn known(cx: &Cx, items: &[Value]) -> bool {
    cx.doc.done
        || !matches!(items.first(), Some(Value::Ref(r))
            if cx.doc.get(r).is_none_or(|s| matches!(s.value, Value::Ref(_))))
}

fn children(cx: &Cx, items: &[Value], w: f32, inside: bool, depth: usize) -> Vec<Node> {
    items
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            value(cx, &format!("{i}"), v, w, inside, depth + 1).map(|n| wrap(i, n))
        })
        .collect()
}

/// A place in a list keeps its key while a skeleton turns into the real thing.
fn wrap(i: usize, n: Node) -> Node {
    let mut g = Node::group(format!("#{i}")).size(n.w, n.h);
    g.push(n);
    g
}

/// Narrow enough to sit in a row of its own kind.
const MIN_COL: f32 = 150.;

fn row(cx: &Cx, key: &str, items: &[Value], w: f32, inside: bool, depth: usize) -> Node {
    let n = items.len().max(1);
    let small = |v: &Value| {
        let v = match v {
            Value::Ref(r) => cx.doc.get(r).map(|s| &s.value),
            v => Some(v),
        };
        // Not written yet, or only part of its name: like the ones before it.
        !matches!(v, Some(Value::Call { name, .. }) if name != "Stat")
    };
    let min = if items.iter().all(small) {
        MIN_COL
    } else {
        215.
    };
    let per = (((w + GAP) / (min + GAP)).floor() as usize).clamp(1, n);
    // Four that don't fit in one line make 2 + 2, not 3 + 1.
    let per = if per < n && n.is_multiple_of(2) && !n.is_multiple_of(per) {
        n / 2
    } else {
        per
    };
    let cw = (w - GAP * (per - 1) as f32) / per as f32;
    let mut g = Node::group(key);
    let (mut y, mut i) = (0., 0);
    for line in items.chunks(per) {
        let mut nodes = children(cx, line, cw, inside, depth);
        let tall = nodes.iter().map(|n| n.h).fold(0., f32::max);
        for (c, mut n) in nodes.drain(..).enumerate() {
            n.key = format!("#{}", i + c);
            // Panels of one row end together.
            stretch(&mut n, tall);
            g.push(n.at(c as f32 * (cw + GAP), y));
        }
        i += line.len();
        y += tall + GAP;
    }
    g.size(w, (y - GAP).max(0.))
}

fn stretch(n: &mut Node, h: f32) {
    n.h = h;
    if matches!(n.kind, Kind::Group) && n.children.len() == 1 && n.key.starts_with('#') {
        stretch(&mut n.children[0], h);
    } else if n.children.iter().any(|c| c.key == "ring") {
        n.children
            .iter_mut()
            .filter(|c| c.key == "ring")
            .for_each(|c| c.h = h);
    }
}

fn panel_box(key: &str) -> Node {
    let mut n = Node::rect(key, PANEL, 12.)
        .stroke(WINDOW_HAIRLINE, 1.)
        .enter(Enter::Rise);
    n.clip = true;
    n
}

/// A titled figure, in a panel of its own unless it is `inside` one.
fn panel(
    m: &dyn Measure,
    key: &str,
    title: &str,
    body: Option<Node>,
    w: f32,
    inside: bool,
) -> Node {
    let pad = if inside { 0. } else { PAD };
    let mut n = if inside {
        Node::group(key)
    } else {
        panel_box(key)
    };
    let mut y = pad;
    if !title.is_empty() {
        let t = text::paragraph(m, "title", title, w - 2. * pad, TITLE, TEXT).at(pad, y);
        y += t.h + 12.;
        n.push(t);
    }
    match body {
        Some(b) => {
            let b = b.at(pad, y);
            y += b.h;
            n.push(b);
        }
        None => y = (y - 12.).max(pad + 20.),
    }
    n.size(w, y + pad)
}

/// A figure in its place. One that is drawn by hand stays an outline until all of its text is
/// there, so it is laid out once; the outline then takes its size and makes way.
fn stage(cx: &Cx, name: &str, ready: bool, body: Option<Node>, w: f32) -> Option<Node> {
    let plain = |n| if name == "Plot" { n } else { fit(n, w) };
    if cx.look == Look::Direct || !is_drawn(name) {
        return body.map(plain);
    }
    let mut g = Node::group("stage");
    if !ready {
        g.push(outline(HOLD, w, HOLD_H));
        return Some(g.size(w, HOLD_H));
    }
    let mut n = body?;
    g.play = Some(score::cues(&mut n, name));
    let n = plain(n);
    let mut o = outline(HOLD, w, n.h);
    o.cue = Some(Cue {
        at: 0.,
        dur: 0.18,
        out: true,
    });
    let h = n.h;
    g.push(o);
    g.push(n);
    Some(g.size(w, h))
}

/// Written to its end, and so is every statement it names. `room`: how much is looked at, so names
/// that go in circles end.
fn whole(cx: &Cx, v: &Value, room: &mut usize) -> bool {
    if *room == 0 {
        return true;
    }
    *room -= 1;
    match v {
        Value::Ref(n) => cx
            .doc
            .get(n)
            .is_some_and(|s| s.done && whole(cx, &s.value, room)),
        Value::List { items, done } => *done && items.iter().all(|v| whole(cx, v, room)),
        Value::Call { args, done, .. } => *done && args.iter().all(|v| whole(cx, v, room)),
        v => v.done(),
    }
}

/// Shrink a diagram that is wider than its room, and centre it.
fn fit(mut n: Node, w: f32) -> Node {
    if n.w > w {
        let s = w / n.w;
        n.scale(s);
    }
    let h = n.h;
    let x = (w - n.w) / 2.;
    n.x = x;
    let mut g = Node::group("fit").size(w, h);
    g.push(n);
    g
}

/// `Stat(label, value, note?)`
fn stat(m: &dyn Measure, key: &str, a: &Args, w: f32, inside: bool) -> Node {
    let pad = if inside { 0. } else { 14. };
    let mut n = if inside {
        Node::group(key)
    } else {
        panel_box(key)
    };
    let iw = w - 2. * pad;
    let label = text::paragraph(m, "label", a.str(0), iw, SMALL, TEXT_SECONDARY).at(pad, pad);
    let mut y = pad + label.h.max(18.) + 2.;
    n.push(label);
    let font = Font::semi(24.);
    match a.get(1) {
        // A bare number counts up; anything with a unit in it is text.
        Some(Value::Num(v)) => {
            n.push(number("value", *v, "", font, TEXT).at(pad, y));
            y += 34.;
        }
        Some(v) => {
            let t = v.text();
            // Too long for the big size: a phrase, not a figure.
            let font = if m.width(&t, font) > iw {
                Font::semi(15.)
            } else {
                font
            };
            let t = text::paragraph(m, "value", &t, iw, font, TEXT).at(pad, y);
            y += t.h.max(34.);
            n.push(t);
        }
        None => y += 34.,
    }
    if let Some(note) = a.get(2) {
        let t = text::paragraph(m, "note", &note.text(), iw, SMALL, TEXT_HINT).at(pad, y);
        y += t.h;
        n.push(t);
    }
    n.size(w, y + pad)
}

/// What stands before and after a number: `$42`, `42%`, `42 ms`.
pub fn around(unit: &str) -> (String, String) {
    match unit.trim() {
        "" => Default::default(),
        u @ ("$" | "€" | "£" | "¥") => (u.into(), String::new()),
        u @ ("%" | "x" | "×" | "°") => (String::new(), u.into()),
        u => (String::new(), format!(" {u}")),
    }
}

/// A number that counts up to `v`.
pub fn number(key: &str, v: f64, unit: &str, font: Font, color: u32) -> Node {
    let shown = crate::lang::num(v);
    let decimals = shown.split_once('.').map_or(0, |x| x.1.len());
    let mut n = Node::new(
        key,
        Kind::Num {
            value: v,
            decimals,
            unit: around(unit),
            font,
            color,
            center: false,
        },
    );
    n.h = (font.size * 1.4).round();
    n
}

/// `Steps(title, [Step(title, status, detail?)])`
fn steps(cx: &Cx, items: &[Value], w: f32) -> Node {
    const X: f32 = 30.;
    let mut g = Node::group("steps");
    let mut y = 0.;
    let mut dots: Vec<f32> = Vec::new();
    for (i, v) in items.iter().enumerate() {
        let v = match v {
            Value::Ref(r) => cx.doc.get(r).map_or(v, |s| &s.value),
            v => v,
        };
        let args: &[Value] = match v {
            Value::Call { args, .. } => args,
            Value::List { items, .. } => items,
            v => std::slice::from_ref(v),
        };
        let a = Args {
            all: args,
            done: true,
        };
        if a.get(0).is_none() {
            continue;
        }
        let status = a
            .get(1)
            .filter(|v| v.done())
            .map(Value::text)
            .unwrap_or_default();
        let (done, active, blocked) = match status.to_lowercase().as_str() {
            "done" | "complete" | "completed" => (true, false, false),
            "active" | "doing" | "current" | "in progress" | "in_progress" => (false, true, false),
            "blocked" | "failed" => (false, false, true),
            _ => (false, false, false),
        };
        let mut s = Node::group(format!("s{i}"));
        let cy = 10.;
        let ring = if active {
            ACCENT_OUTLINE
        } else if blocked {
            DANGER
        } else {
            TEXT_FAINT
        };
        s.push(
            Node::rect("dot", PANEL, 9.)
                .stroke(ring, 1.5)
                .at(1., cy - 9.)
                .size(18., 18.)
                .enter(Enter::Pop),
        );
        if done {
            s.push(
                Node::rect("ok", 0x3A4A3D, 9.)
                    .at(1., cy - 9.)
                    .size(18., 18.)
                    .enter(Enter::Pop),
            );
            let tick = vec![(5.8, cy + 0.3), (8.8, cy + 3.3), (14.2, cy - 2.8)];
            s.push(Node::line("tick", tick, SUCCESS, 1.8));
        } else if active {
            s.push(
                Node::rect("on", ACCENT_OUTLINE, 4.)
                    .at(6., cy - 4.)
                    .size(8., 8.)
                    .enter(Enter::Pop),
            );
        } else if blocked {
            s.push(Node::line("bar", vec![(6., cy), (14., cy)], DANGER, 2.));
        }
        let ink = if done { TEXT_SECONDARY } else { TEXT };
        let title = a.get(0).map(Value::text).unwrap_or_default();
        let t = text::paragraph(cx.m, "t", &title, w - X, Font::medium(14.), ink).at(X, 0.);
        let mut h = t.h;
        s.push(t);
        if let Some(d) = a.get(2) {
            let d = text::paragraph(cx.m, "d", &d.text(), w - X, Font::ui(13.), TEXT_SECONDARY)
                .at(X, h + 1.);
            h += d.h + 1.;
            s.push(d);
        }
        dots.push(y + cy);
        g.push(s.at(0., y).size(w, h));
        y += h + 14.;
    }
    for (i, d) in dots.windows(2).enumerate() {
        g.push(Node::line(
            format!("l{i}"),
            vec![(10., d[0] + 12.), (10., d[1] - 12.)],
            WINDOW_HAIRLINE,
            1.5,
        ));
    }
    g.size(w, (y - 14.).max(0.))
}

/// `Option(name, summary, [pros], [cons], recommended?)`
fn option(m: &dyn Measure, key: &str, a: &Args, w: f32) -> Node {
    let mut n = panel_box(key);
    let iw = w - 2. * PAD;
    let mut y = PAD;
    let pick = matches!(a.get(4), Some(Value::Bool(true)));
    let tag = "Recommended";
    let tag_w = m.width(tag, Font::medium(11.5)) + 16.;
    let t = text::paragraph(
        m,
        "t",
        a.str(0),
        (iw - tag_w - 8.).max(80.),
        Font::semi(15.),
        TEXT,
    )
    .at(PAD, y);
    y += t.h + 4.;
    n.push(t);
    if !a.str(1).is_empty() {
        let s = text::paragraph(m, "s", a.str(1), iw, Font::ui(13.), TEXT_SECONDARY).at(PAD, y);
        y += s.h;
        n.push(s);
    }
    y += 10.;
    for (c, plus) in [(2, true), (3, false)] {
        for (i, v) in a.list(c).iter().enumerate() {
            let mut r = Node::group(format!("{c}-{i}"));
            let col = if plus { SUCCESS } else { DANGER };
            r.push(Node::line("h", vec![(1., 10.), (10., 10.)], col, 1.6));
            if plus {
                r.push(Node::line("v", vec![(5.5, 5.5), (5.5, 14.5)], col, 1.6));
            }
            let t = text::paragraph(m, "t", &v.text(), iw - 20., Font::ui(13.5), TEXT_PROSE)
                .at(20., 0.);
            let h = t.h;
            r.push(t);
            n.push(r.at(PAD, y).size(iw, h));
            y += h + 6.;
        }
        if !a.list(c).is_empty() {
            y += 4.;
        }
    }
    let h = y - 10. + PAD;
    if pick {
        let mut ring = Node::rect("ring", 0, 12.)
            .stroke(ACCENT_OUTLINE, 1.5)
            .size(w, h);
        if let Kind::Rect { fill, .. } = &mut ring.kind {
            *fill = None;
        }
        n.push(ring);
        let mut p = Node::rect("tag", FOCUS_PILL, 10.)
            .at(w - PAD - tag_w, PAD)
            .size(tag_w, 20.)
            .enter(Enter::Pop);
        p.push(crate::node::centered(
            m,
            "l",
            tag,
            Font::medium(11.5),
            ACCENT_TEXT,
            tag_w / 2.,
            10.,
        ));
        n.push(p);
    }
    n.size(w, h)
}
