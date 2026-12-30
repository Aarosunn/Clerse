mod chart;
mod circuit;
mod diagram;
mod events;
mod structures;
mod table;
mod text;
mod walk;

use std::cell::{Cell, RefCell};

use clerse_theme::tokens::*;

use crate::lang::{Block, Doc, Value};
use crate::node::{Cue, Enter, Font, Kind, Measure, Node};
use crate::score;
pub use walk::Turned;

pub const SERIES: [u32; 4] = [0xD06A48, 0x4F8FC4, 0x9A9A35, 0xB06FBC];
pub const PANEL: Grey = FIGURE_PANEL;
const WIRE: u32 = 0x8F8883;
const PAD: f32 = 16.;
const GAP: f32 = 12.;
pub const HOLD: &str = "hold";
const HOLD_H: f32 = 150.;
const MOST_COST_OF_A_BLOCK: usize = 60_000;

pub const TITLE: Font = Font::semi(14.);
pub const BODY: Font = Font::ui(14.);
pub const SMALL: Font = Font::ui(12.5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    Direct,
    #[default]
    Drawn,
}

pub const KINDS: [&str; 27] = [
    "Col",
    "Column",
    "Stack",
    "Row",
    "Card",
    "Text",
    "Markdown",
    "Stat",
    "Steps",
    "Option",
    "Table",
    "Bar",
    "Line",
    "Plot",
    "Flow",
    "Graph",
    "Logic",
    "Sequence",
    "Timeline",
    "Tree",
    "Heap",
    "Array",
    "LinkedList",
    "Queue",
    "HashTable",
    "Circuit",
    "Walkthrough",
];

fn is_drawn(name: &str) -> bool {
    matches!(name, "Tree" | "Logic" | "Circuit" | "Plot")
}

pub fn is_kind(name: &str) -> bool {
    KINDS.contains(&name)
}

pub struct Cx<'a> {
    pub doc: &'a Doc,
    pub m: &'a dyn Measure,
    pub look: Look,
    room: Room,
    open: RefCell<Vec<&'a str>>,
    ended: bool,
    turned: Turned<'a>,
    walks: &'a Cell<usize>,
}

pub struct Room(Cell<usize>);

impl Default for Room {
    fn default() -> Self {
        Room(Cell::new(MOST_COST_OF_A_BLOCK))
    }
}

impl Room {
    pub fn spend(&self, cost: usize) -> bool {
        self.0.set(self.0.get().saturating_sub(cost));
        self.0.get() > 0
    }
}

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

pub fn strings(v: &[Value]) -> Vec<String> {
    v.iter()
        .filter(|v| v.done() && !matches!(v, Value::Null))
        .map(Value::text)
        .collect()
}

pub fn marked(s: &str) -> (&str, bool) {
    let t = s.trim();
    let one = t
        .strip_suffix('*')
        .filter(|x| !x.is_empty() && (!x.ends_with('*') || closes_bold(x)));
    one.map_or((t, false), |x| (x.trim(), true))
}

fn closes_bold(s: &str) -> bool {
    let Some(prefix) = s.strip_suffix("**").filter(|p| !p.ends_with('*')) else {
        return false;
    };
    let mut parts = prefix.split('`');
    let mut bold = false;
    while let Some(prose) = parts.next() {
        bold ^= !prose.match_indices("**").count().is_multiple_of(2);
        if parts.next().is_none() {
            return bold;
        }
    }
    false
}

pub fn reply(
    blocks: &[Block],
    ended: bool,
    m: &dyn Measure,
    w: f32,
    look: Look,
    turned: Turned,
) -> Node {
    let walks = Cell::new(0);
    let mut root = Node::group("reply");
    let mut y = 0.;
    for (i, b) in blocks.iter().enumerate() {
        let n = match b {
            Block::Markdown(t) => Some(text::markdown(m, &format!("md{i}"), t, w)),
            Block::Ui(doc) => {
                let cx = Cx {
                    doc,
                    m,
                    look,
                    room: Room::default(),
                    open: RefCell::default(),
                    ended,
                    turned,
                    walks: &walks,
                };
                ui(&cx, &format!("ui{i}"), w).filter(|_| cx.room.spend(0))
            }
        };
        if let Some(n) = n {
            let n = n.at(0., y);
            y += n.h + 16.;
            root.push(n);
        }
    }
    if look == Look::Drawn && !ended && !blocks.iter().any(|b| matches!(b, Block::Ui(_))) {
        root.push(outline("wait", 132., 34.).at(0., y));
        y += 34. + 16.;
    }
    root.size(w, (y - 16.).max(0.))
}

fn ui(cx: &Cx, key: &str, w: f32) -> Option<Node> {
    if cx.doc.get("root").is_some() {
        let n = named(cx, "root", w, false, 0)?;
        let mut g = Node::group(key).size(n.w, n.h);
        g.push(n);
        return Some(g);
    }
    let mut used = Vec::new();
    cx.doc.stmts.iter().for_each(|s| refs(&s.value, &mut used));
    let tops: Vec<Node> = cx
        .doc
        .stmts
        .iter()
        .filter(|s| !used.contains(&s.name.as_str()))
        .filter_map(|s| named(cx, &s.name, w, false, 0))
        .collect();
    if tops.is_empty() && !cx.ended && !cx.doc.done {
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

fn hold(cx: &Cx, name: &str, w: f32) -> Node {
    match cx.look {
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

fn named(cx: &Cx, name: &str, w: f32, inside: bool, depth: usize) -> Option<Node> {
    if depth > 12 {
        return None;
    }
    match cx.doc.get(name) {
        Some(s) if cx.open.borrow().contains(&s.name.as_str()) || !cx.room.spend(s.src.len()) => {
            None
        }
        Some(s) => {
            cx.open.borrow_mut().push(&s.name);
            let built = value(cx, name, &s.value, w, inside, depth);
            cx.open.borrow_mut().pop();
            match built {
                Some(n) => Some(n),
                None if s.done && (cx.doc.done || whole(cx, &s.value, &mut 1500)) => {
                    Some(text::source(cx.m, name, &s.src, w))
                }
                None => Some(hold(cx, name, w)),
            }
        }
        None if cx.doc.done => None,
        None => Some(hold(cx, name, w)),
    }
}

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
    let inline;
    let args = if is_box(name, &args) {
        args
    } else {
        inline = args
            .all
            .iter()
            .map(|v| inlined(cx, v, &mut Vec::new()))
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
            figure(
                title,
                stage(cx, name, ready, || chart::plot(cx.m, &a, fw), fw),
            )
        }
        "Flow" | "Graph" | "Logic" | "Sequence" => {
            let (title, a) = args.titled();
            let body = || match name {
                "Flow" => diagram::flow(cx, a.list(0)),
                "Graph" => diagram::graph(cx, a.list(0)),
                "Sequence" => events::sequence(cx, a.list(0), fw),
                _ => diagram::logic(cx, a.list(0)),
            };
            figure(title, stage(cx, name, ready, body, fw))
        }
        "Timeline" => {
            let (title, a) = args.titled();
            figure(title, events::timeline(cx.m, a.list(0), fw))
        }
        "Tree" | "Heap" | "Array" | "LinkedList" | "Stack" | "Queue" | "HashTable" => {
            let (title, a) = args.titled();
            figure(
                title,
                stage(
                    cx,
                    name,
                    ready,
                    || structures::build(cx.m, name, &a, fw),
                    fw,
                ),
            )
        }
        "Walkthrough" => {
            let (title, a) = args.titled();
            figure(title, walk::build(cx, &a, ready, fw, depth))
        }
        "Circuit" => {
            let (title, a) = args.titled();
            let body = || {
                let parts = circuit::parts(a.list(0));
                let room = cx.room.spend(parts * parts);
                room.then(|| circuit::build(cx.m, a.list(0)))?
            };
            figure(title, stage(cx, name, ready, body, fw))
        }
        _ => None,
    }
}

fn is_box(name: &str, a: &Args) -> bool {
    matches!(name, "Col" | "Column" | "Row" | "Card") || name == "Stack" && is_layout(a)
}

fn inlined<'a>(cx: &'a Cx, v: &'a Value, open: &mut Vec<&'a str>) -> Value {
    match v {
        Value::Ref(n) if open.contains(&n.as_str()) => Value::Null,
        Value::Ref(n) => {
            let Some(s) = cx.doc.get(n) else {
                return v.clone();
            };
            if !cx.room.spend(s.src.len()) {
                return Value::Null;
            }
            open.push(n);
            let v = inlined(cx, &s.value, open);
            open.pop();
            v
        }
        Value::List { items, done } => Value::List {
            items: items.iter().map(|v| inlined(cx, v, open)).collect(),
            done: *done,
        },
        Value::Call { name, args, done } => Value::Call {
            name: name.clone(),
            args: args.iter().map(|v| inlined(cx, v, open)).collect(),
            done: *done,
        },
        v => v.clone(),
    }
}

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

fn wrap(i: usize, n: Node) -> Node {
    let mut g = Node::group(format!("#{i}")).size(n.w, n.h);
    g.push(n);
    g
}

const MIN_COL: f32 = 150.;

fn row(cx: &Cx, key: &str, items: &[Value], w: f32, inside: bool, depth: usize) -> Node {
    let n = items.len().max(1);
    let small = |v: &Value| {
        let v = match v {
            Value::Ref(r) => cx.doc.get(r).map(|s| &s.value),
            v => Some(v),
        };
        !matches!(v, Some(Value::Call { name, .. }) if name != "Stat")
    };
    let min = if items.iter().all(small) {
        MIN_COL
    } else {
        215.
    };
    let per = (((w + GAP) / (min + GAP)).floor() as usize).clamp(1, n);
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
        .stroke(CHAT_LINE, 1.)
        .enter(Enter::Rise);
    n.clip = true;
    n
}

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

fn stage(
    cx: &Cx,
    name: &str,
    ready: bool,
    body: impl FnOnce() -> Option<Node>,
    w: f32,
) -> Option<Node> {
    let plain = |n| if name == "Plot" { n } else { fit(n, w) };
    if cx.look == Look::Direct || !is_drawn(name) {
        return body().map(plain);
    }
    let mut g = Node::group("stage");
    if !ready {
        g.push(outline(HOLD, w, HOLD_H));
        return Some(g.size(w, HOLD_H));
    }
    let mut n = body()?;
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
        Some(Value::Num(v)) => {
            n.push(number("value", *v, "", font, TEXT).at(pad, y));
            y += 34.;
        }
        Some(v) => {
            let t = v.text();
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

pub fn around(unit: &str) -> (String, String) {
    match unit.trim() {
        "" => Default::default(),
        u @ ("$" | "€" | "£" | "¥") => (u.into(), String::new()),
        u @ ("%" | "x" | "×" | "°") => (String::new(), u.into()),
        u => (String::new(), format!(" {u}")),
    }
}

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
            color: color.into(),
            center: false,
        },
    );
    n.h = (font.size * 1.4).round();
    n
}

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
        let status = a.get(1).filter(|v| v.done()).map_or_default(Value::text);
        let (done, active, blocked) = match status.to_lowercase().as_str() {
            "done" | "complete" | "completed" => (true, false, false),
            "active" | "doing" | "current" | "in progress" | "in_progress" => (false, true, false),
            "blocked" | "failed" => (false, false, true),
            _ => (false, false, false),
        };
        let mut s = Node::group(format!("s{i}"));
        let cy = 10.;
        let ring = if active {
            Grey::from(ACCENT_OUTLINE)
        } else if blocked {
            Grey::from(DANGER)
        } else {
            QUOTE_LINE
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
        let title = a.get(0).map_or_default(Value::text);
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
            CHAT_LINE,
            1.5,
        ));
    }
    g.size(w, (y - 14.).max(0.))
}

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
        let mut p = Node::rect("tag", FIGURE_MARKED, 10.)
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

#[cfg(test)]
mod tests {
    use super::marked;

    #[test]
    fn marked_accepts_one_star_after_plain_text_or_closing_bold() {
        for (input, expected) in [
            ("start*", ("start", true)),
            ("**start**", ("**start**", false)),
            ("start***", ("start***", false)),
            ("**start****", ("**start****", false)),
            ("**start** end***", ("**start** end***", false)),
            ("`**start***", ("`**start***", false)),
            ("**start `end***", ("**start `end***", false)),
            ("", ("", false)),
            ("*", ("*", false)),
            (" * ", ("*", false)),
            ("**start***", ("**start**", true)),
            ("  1969: **début***  ", ("1969: **début**", true)),
            ("**start** then **end***", ("**start** then **end**", true)),
            ("`**` **start***", ("`**` **start**", true)),
        ] {
            assert_eq!(marked(input), expected, "{input:?}");
        }
    }
}
