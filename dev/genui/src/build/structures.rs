//! Data structures. A value written `7*` is highlighted.
//! `Array(title?, [values], ["0: lo", …])`, `LinkedList`, `Stack` (last is the top), `Queue` (first
//! is the front), `Tree(title?, [root, [left …], [right …]])`, `Heap(title?, [values])`,
//! `HashTable(title?, ["0: a, b", "1:", …])`.

use clerse_theme::tokens::*;

use super::diagram::{HOT, disc};
use super::{Args, marked, strings};
use crate::lang::Value;
use crate::node::{Enter, Font, Kind, Measure, Node, P, centered};

const CELL: Font = Font::medium(14.);
const NOTE: Font = Font::ui(12.);
const H: f32 = 42.;
const WIRE: u32 = LINE_ATTACHMENT;

pub fn build(m: &dyn Measure, name: &str, a: &Args, w: f32) -> Option<Node> {
    let values = a.list(0);
    let items = strings(values);
    if name != "Tree" && items.is_empty() {
        return None;
    }
    Some(match name {
        "Array" => array(m, &items, &strings(a.list(1)), w),
        "LinkedList" => linked(m, &items, w),
        "Stack" => stack(m, &items),
        "Queue" => queue(m, &items),
        "HashTable" => table(m, &items),
        "Heap" => heap(m, &items, w),
        _ => tree(m, a.get(0)?)?,
    })
}

fn cell(m: &dyn Measure, key: &str, s: &str, w: f32) -> Node {
    let (s, hot) = marked(s);
    let mut n = Node::rect(key, if hot { HOT } else { PILL }, 7.)
        .stroke(
            if hot {
                ACCENT_OUTLINE
            } else {
                MINIMAP_TILE_IN_VIEW
            },
            1.,
        )
        .size(w, H)
        .enter(Enter::Pop);
    n.push(centered(m, "t", s, CELL, TEXT, w / 2., H / 2.));
    n
}

fn cell_w(m: &dyn Measure, items: &[String], least: f32) -> f32 {
    items
        .iter()
        .map(|s| m.width(marked(s).0, CELL) + 22.)
        .fold(least, f32::max)
}

fn arrow(key: String, pts: Vec<P>) -> Node {
    let mut n = Node::line(key, pts, WIRE, 1.5);
    if let Kind::Line { arrow, radius, .. } = &mut n.kind {
        (*arrow, *radius) = (true, 6.);
    }
    n
}

fn array(m: &dyn Measure, items: &[String], pointers: &[String], w: f32) -> Node {
    let mut g = Node::group("array");
    let cw = cell_w(m, items, 46.);
    let step = cw + 4.;
    let per = ((w / step) as usize).max(8);
    // Pointers of one cell share a line: "lo, mid".
    let mut at: Vec<(usize, String)> = Vec::new();
    for p in pointers {
        let Some((i, name)) = p.split_once([':', '=']) else {
            continue;
        };
        // `2: mid` or `mid: 2`
        let (i, name) = match (i.trim().parse(), name.trim().parse()) {
            (Ok(i), _) => (i, name.trim()),
            (_, Ok(n)) => (n, i.trim()),
            _ => continue,
        };
        match at.iter_mut().find(|x| x.0 == i) {
            Some(x) => x.1 = format!("{}, {name}", x.1),
            None => at.push((i, name.into())),
        }
    }
    let line_h = H + 24. + if at.is_empty() { 0. } else { 40. };
    for (i, s) in items.iter().enumerate() {
        let (x, y) = ((i % per) as f32 * step, (i / per) as f32 * line_h);
        g.push(cell(m, &format!("c{i}"), s, cw).at(x, y));
        g.push(centered(
            m,
            format!("i{i}"),
            &i.to_string(),
            NOTE,
            TEXT_HINT,
            x + cw / 2.,
            y + H + 11.,
        ));
    }
    for (i, name) in at.iter().filter(|x| x.0 < items.len()) {
        let (x, y) = ((i % per) as f32 * step + cw / 2., (i / per) as f32 * line_h);
        g.push(arrow(
            format!("p{name}"),
            vec![(x, y + H + 42.), (x, y + H + 22.)],
        ));
        g.push(centered(
            m,
            format!("pn{name}"),
            name,
            Font::medium(12.5),
            ACCENT_TEXT,
            x,
            y + H + 52.,
        ));
    }
    let n = items.len();
    g.size(
        n.min(per) as f32 * step - 4.,
        n.div_ceil(per) as f32 * line_h,
    )
}

fn linked(m: &dyn Measure, items: &[String], w: f32) -> Node {
    let mut g = Node::group("list");
    let cw = cell_w(m, items, 46.) + 20.;
    let step = cw + 30.;
    let per = (((w - 40.) / step) as usize).max(4);
    g.push(Node::text("head", "head", NOTE, TEXT_HINT).at(0., 0.));
    let top = 22.;
    let at = |i: usize| ((i % per) as f32 * step, top + (i / per) as f32 * (H + 30.));
    for (i, s) in items.iter().enumerate() {
        let (x, y) = at(i);
        let (s, hot) = marked(s);
        let mut c = cell(m, &format!("c{i}"), "", cw).at(x, y);
        if let Kind::Rect { fill, stroke, .. } = &mut c.kind
            && hot
        {
            (*fill, *stroke) = (Some(HOT), Some((ACCENT_OUTLINE, 1.)));
        }
        c.push(centered(m, "v", s, CELL, TEXT, (cw - 20.) / 2., H / 2.));
        c.push(Node::line(
            "cut",
            vec![(cw - 20., 1.), (cw - 20., H - 1.)],
            MINIMAP_TILE_IN_VIEW,
            1.,
        ));
        c.push(
            Node::rect("ptr", WIRE, 3.)
                .at(cw - 13., H / 2. - 3.)
                .size(6., 6.),
        );
        g.push(c);
        // The end stays beside the last node, whatever the line holds.
        let last = i + 1 == items.len();
        let (nx, ny) = if last { (x + step, y) } else { at(i + 1) };
        let from = (x + cw - 10., y + H / 2.);
        let pts = if ny == y {
            vec![from, (nx - 1., from.1)]
        } else {
            vec![
                from,
                (x + cw + 14., from.1),
                (x + cw + 14., y + H + 15.),
                (nx + cw / 2., y + H + 15.),
                (nx + cw / 2., ny - 1.),
            ]
        };
        g.push(arrow(format!("a{i}"), pts));
    }
    let n = items.len();
    let (x, y) = at(n - 1);
    g.push(centered(
        m,
        "nil",
        "null",
        Font::mono(12.5),
        TEXT_HINT,
        x + step + 18.,
        y + H / 2.,
    ));
    g.size(n.min(per) as f32 * step + 40., y + H)
}

fn stack(m: &dyn Measure, items: &[String]) -> Node {
    let mut g = Node::group("stack");
    let cw = cell_w(m, items, 120.);
    let n = items.len();
    let y = |i: usize| (n - 1 - i) as f32 * (H + 4.);
    for (i, s) in items.iter().enumerate() {
        g.push(cell(m, &format!("c{i}"), s, cw).at(56., y(i)));
    }
    g.push(centered(
        m,
        "top",
        "top",
        Font::medium(12.5),
        ACCENT_TEXT,
        14.,
        H / 2.,
    ));
    g.push(arrow("ta".into(), vec![(30., H / 2.), (53., H / 2.)]));
    let h = n as f32 * (H + 4.);
    g.push(Node::line(
        "floor",
        vec![(50., h + 1.), (62. + cw, h + 1.)],
        TEXT_FAINT,
        2.,
    ));
    // As much room on the right, so the cells stand in the middle.
    g.size(cw + 112., h + 3.)
}

fn queue(m: &dyn Measure, items: &[String]) -> Node {
    let mut g = Node::group("queue");
    let cw = cell_w(m, items, 46.);
    let step = cw + 4.;
    let w = items.len() as f32 * step - 4.;
    for (i, s) in items.iter().enumerate() {
        g.push(cell(m, &format!("c{i}"), s, cw).at(44. + i as f32 * step, 0.));
    }
    let y = H / 2.;
    g.push(arrow("out".into(), vec![(38., y), (8., y)]));
    g.push(arrow("in".into(), vec![(w + 80., y), (w + 50., y)]));
    g.push(centered(
        m,
        "f",
        "front",
        NOTE,
        TEXT_HINT,
        44. + cw / 2.,
        H + 13.,
    ));
    if items.len() > 1 {
        g.push(centered(
            m,
            "b",
            "back",
            NOTE,
            TEXT_HINT,
            44. + w - cw / 2.,
            H + 13.,
        ));
    }
    g.size(w + 88., H + 24.)
}

fn table(m: &dyn Measure, items: &[String]) -> Node {
    let mut g = Node::group("hash");
    let rows: Vec<(String, Vec<String>)> = items
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (k, v) = s
                .split_once(':')
                .map_or((i.to_string(), s.as_str()), |x| (x.0.trim().into(), x.1));
            let v = v
                .split([',', '>'])
                .map(|x| x.trim().trim_end_matches('-').trim().to_string());
            (
                k,
                v.filter(|x| !x.is_empty() && x != "null" && x != "empty")
                    .collect(),
            )
        })
        .collect();
    let keys: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let kw = cell_w(m, &keys, 44.);
    let mut widest = kw;
    for (i, (k, vs)) in rows.iter().enumerate() {
        let y = i as f32 * (H + 6.);
        let mut c = cell(m, &format!("k{i}"), k, kw).at(0., y);
        if let Kind::Rect { fill, .. } = &mut c.kind {
            *fill = Some(WINDOW);
        }
        g.push(c);
        let mut x = kw;
        for (j, v) in vs.iter().enumerate() {
            let vw = m.width(marked(v).0, CELL) + 24.;
            g.push(arrow(
                format!("a{i}-{j}"),
                vec![(x, y + H / 2.), (x + 25., y + H / 2.)],
            ));
            g.push(cell(m, &format!("v{i}-{j}"), v, vw).at(x + 26., y));
            x += 26. + vw;
        }
        widest = widest.max(x);
    }
    g.size(widest, rows.len() as f32 * (H + 6.) - 6.)
}

fn heap(m: &dyn Measure, items: &[String], w: f32) -> Node {
    // The tree, and the array it lives in.
    fn nest(items: &[String], i: usize) -> Value {
        let mut v = vec![Value::Str {
            s: items[i].clone(),
            done: true,
        }];
        for c in [2 * i + 1, 2 * i + 2] {
            if c < items.len() {
                v.push(nest(items, c));
            }
        }
        Value::List {
            items: v,
            done: true,
        }
    }
    let t = tree(m, &nest(items, 0)).expect("has a root");
    let a = array(m, items, &[], w);
    let w = t.w.max(a.w);
    let (tx, th, ax, ah) = ((w - t.w) / 2., t.h, (w - a.w) / 2., a.h);
    let mut g = Node::group("heap");
    g.push(t.at(tx, 0.));
    g.push(a.at(ax, th + 24.));
    g.size(w, th + 24. + ah)
}

struct Spot {
    label: String,
    key: String,
    at: P,
    parent: Option<usize>,
}

/// `[label, child, child, …]`; `null` leaves a side empty, a bare value is a leaf.
fn tree(m: &dyn Measure, v: &Value) -> Option<Node> {
    /// Places `v`'s subtree from `x` on; returns (its spot, the next free x).
    fn put(
        m: &dyn Measure,
        v: &Value,
        key: &str,
        depth: usize,
        x: f32,
        out: &mut Vec<Spot>,
    ) -> Option<(usize, f32)> {
        const STEP: f32 = 50.;
        let (label, kids) = match v {
            Value::List { items, .. } => (items.first()?, &items[1..]),
            // Node("8", left, right)
            Value::Call { args, .. } => (args.first()?, &args[1..]),
            v => (v, &[][..]),
        };
        // [root, [child, child]]: some write the children as one list.
        let kids = match kids {
            [Value::List { items, .. }]
                if items
                    .iter()
                    .all(|k| matches!(k, Value::List { .. } | Value::Call { .. })) =>
            {
                items
            }
            k => k,
        };
        if !label.done() || matches!(label, Value::Null | Value::List { .. }) || depth > 20 {
            return None;
        }
        let me = out.len();
        let w = m.width(marked(&label.text()).0, CELL) + 20.;
        out.push(Spot {
            label: label.text(),
            key: key.into(),
            at: (0., depth as f32 * 68. + 19.),
            parent: None,
        });
        let (mut next, mut xs) = (x, Vec::new());
        // With two sides, an empty one keeps its room, so a lone child still leans its way.
        let lean = kids.len() == 2 && kids.iter().any(|k| matches!(k, Value::Null));
        for (i, k) in kids.iter().enumerate() {
            match put(m, k, &format!("{key}.{i}"), depth + 1, next, out) {
                Some((c, n)) => {
                    out[c].parent = Some(me);
                    xs.push(out[c].at.0);
                    next = n;
                }
                None if lean => {
                    xs.push(next + STEP / 4.);
                    next += STEP / 2.;
                }
                None => {}
            }
        }
        let need = STEP.max(w + 12.);
        if xs.is_empty() {
            out[me].at.0 = x + need / 2.;
            return Some((me, x + need));
        }
        out[me].at.0 = (xs[0] + xs[xs.len() - 1]) / 2.;
        Some((me, next.max(out[me].at.0 + need / 2.)))
    }
    let mut spots = Vec::new();
    put(m, v, "n", 0, 0., &mut spots)?;
    let half = |s: &Spot| (m.width(marked(&s.label).0, CELL) + 18.).max(38.) / 2.;
    let left = spots
        .iter()
        .map(|s| s.at.0 - half(s))
        .fold(f32::MAX, f32::min);
    spots.iter_mut().for_each(|s| s.at.0 -= left);
    let mut g = Node::group("tree");
    for s in &spots {
        let Some(p) = s.parent.map(|p| &spots[p]) else {
            continue;
        };
        let d = (s.at.0 - p.at.0).hypot(s.at.1 - p.at.1);
        let u = ((s.at.0 - p.at.0) / d * 19., (s.at.1 - p.at.1) / d * 19.);
        let hot = marked(&s.label).1 && marked(&p.label).1;
        let pts = vec![(p.at.0 + u.0, p.at.1 + u.1), (s.at.0 - u.0, s.at.1 - u.1)];
        g.push(Node::line(
            format!("e{}", s.key),
            pts,
            if hot { ACCENT_OUTLINE } else { WIRE },
            if hot { 2. } else { 1.5 },
        ));
    }
    for s in &spots {
        let (label, hot) = marked(&s.label);
        g.push(disc(m, &s.key, label, hot, half(s) * 2., s.at));
    }
    let w = spots.iter().map(|s| s.at.0 + half(s)).fold(0., f32::max);
    let h = spots.iter().map(|s| s.at.1).fold(0., f32::max) + 20.;
    Some(g.size(w, h))
}
