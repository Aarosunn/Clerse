use std::collections::HashMap;

use clerse_theme::tokens::*;

use super::diagram::{Net, actor, arrow, outside};
use super::text::paragraph;
use super::{Cx, PANEL, WIRE, marked, strings};
use crate::lang::Value;
use crate::node::{Enter, Font, Kind, Measure, Node, P};

const NOTE: Font = Font::ui(12.);
const LOOP: P = (26., 16.);
const BESIDE: f32 = 8.;
const AROUND: P = (4., 3.);

struct Widest {
    name: f32,
    note: f32,
    apart: f32,
}

const ROOMY: Widest = Widest {
    name: 150.,
    note: 200.,
    apart: 120.,
};
const TIGHT: Widest = Widest {
    name: 90.,
    note: 90.,
    apart: 72.,
};

struct Message {
    from: usize,
    to: usize,
    key: String,
    note: String,
    hot: bool,
    ends: (bool, bool),
}

impl Message {
    fn is_loop(&self) -> bool {
        self.from == self.to
    }
    fn span(&self) -> std::ops::Range<usize> {
        self.from.min(self.to)..self.from.max(self.to)
    }
    fn label(&self, m: &dyn Measure, w: f32) -> Node {
        let ink = if self.hot {
            ACCENT_TEXT
        } else {
            TEXT_SECONDARY
        };
        paragraph(m, "t", &self.note, w, NOTE, ink)
    }
}

fn read(cx: &Cx, lines: &[Value]) -> Option<(Net, Vec<Message>)> {
    let mut net = Net {
        labels_are_names: true,
        ..Net::default()
    };
    for line in strings(lines) {
        let after = arrow(&line).map_or(0, |a| a.1);
        let colon = outside(&line[after..], |s| s.starts_with(':')).map(|i| after + i);
        let had = net.edges.len();
        net.line(&line[..colon.unwrap_or(line.len())]);
        if let (Some(i), Some(e)) = (colon, net.edges[had..].last_mut()) {
            e.2 = line[i + 1..].trim().into();
        }
        if !cx.room.spend(net.nodes.len()) {
            return None;
        }
    }
    let mut twins: HashMap<(usize, usize), usize> = HashMap::new();
    let message = |e: &(usize, usize, String, bool, bool)| {
        let nth = twins.entry((e.0, e.1)).or_default();
        *nth += 1;
        let (note, hot) = marked(&e.2);
        Message {
            from: e.0,
            to: e.1,
            key: format!("{}>{}#{nth}", net.nodes[e.0].0, net.nodes[e.1].0),
            note: note.into(),
            hot,
            ends: (e.3, e.4),
        }
    };
    let messages = net.edges.iter().map(message).collect();
    (!net.nodes.is_empty()).then_some((net, messages))
}

fn columns(m: &dyn Measure, heads: &[Node], messages: &[Message], widest: &Widest) -> Vec<f32> {
    let mut gaps: Vec<f32> = (heads.windows(2))
        .map(|h| ((h[0].w + h[1].w) / 2. + 16.).max(widest.apart))
        .collect();
    gaps.push(heads.last().map_or(0., |h| h.w / 2.));
    let mut by_span: Vec<&Message> = messages.iter().collect();
    by_span.sort_by_key(|x| x.span().len());
    for x in by_span {
        let w = x.label(m, widest.note).w;
        if x.is_loop() {
            gaps[x.from] = gaps[x.from].max(LOOP.0 + BESIDE + w + 12.);
        } else {
            let between = &mut gaps[x.span()];
            let more = w + 28. - between.iter().sum::<f32>();
            let each = more.max(0.) / between.len() as f32;
            between.iter_mut().for_each(|g| *g += each);
        }
    }
    gaps
}

pub(super) fn sequence(cx: &Cx, lines: &[Value], w: f32) -> Option<Node> {
    let m = cx.m;
    let (net, messages) = read(cx, lines)?;
    let place = |widest: &Widest| {
        let heads: Vec<Node> = (net.nodes.iter())
            .map(|n| actor(m, n, widest.name))
            .collect();
        let gaps = columns(m, &heads, &messages, widest);
        let left = w - heads[0].w / 2. - gaps.iter().sum::<f32>();
        (heads, gaps, left)
    };
    let mut note_w = ROOMY.note;
    let (mut heads, mut gaps, left) = place(&ROOMY);
    if left < 0. {
        let left;
        (heads, gaps, left) = place(&TIGHT);
        note_w = TIGHT.note;
        let between = heads.len() - 1;
        let each = left.max(0.) / between.max(1) as f32;
        gaps[..between].iter_mut().for_each(|g| *g += each);
    }
    let head_h = heads.iter().map(|h| h.h).fold(0., f32::max);
    let mut at = vec![heads[0].w / 2.];
    gaps.iter().for_each(|g| at.push(at[at.len() - 1] + g));

    let (mut arrows, mut labels) = (Vec::new(), Vec::new());
    let mut y = head_h + 14.;
    for x in &messages {
        let (a, b) = (at[x.from], at[x.to]);
        let (label, pts) = if x.is_loop() {
            let label = x.label(m, note_w);
            let tall = label.h.max(LOOP.1);
            let (top, right) = (y + (tall - LOOP.1) / 2., a + LOOP.0);
            let down = (tall - label.h) / 2.;
            let label = label.at(right + BESIDE, y + down);
            y += tall;
            let low = top + LOOP.1;
            (label, vec![(a, top), (right, top), (right, low), (a, low)])
        } else {
            let label = x.label(m, (a - b).abs() - 20.);
            let left = (a + b - label.w) / 2.;
            let label = label.at(left, y);
            y += label.h + 5.;
            (label, vec![(a, y), (b, y)])
        };
        y += 16.;
        let color = if x.hot { ACCENT_OUTLINE } else { WIRE };
        let mut line = Node::line(format!("e:{}", x.key), pts, color, 1.5).level();
        if let Kind::Line {
            arrow,
            arrow_back,
            radius,
            ..
        } = &mut line.kind
        {
            (*arrow, *arrow_back, *radius) = (x.ends.0, x.ends.1, 5.);
        }
        arrows.push(line);
        if !label.children.is_empty() {
            let back = Node::rect(format!("n:{}", x.key), PANEL, 4.).level();
            let mut back = back
                .at(label.x - AROUND.0, label.y - AROUND.1)
                .size(label.w + 2. * AROUND.0, label.h + 2. * AROUND.1);
            back.push(label.at(AROUND.0, AROUND.1));
            labels.push(back);
        }
    }
    let mut g = Node::group("sequence");
    let mut boxes = Vec::new();
    for ((h, x), (id, ..)) in heads.into_iter().zip(&at).zip(&net.nodes) {
        let (left, top) = (x - h.w / 2., (head_h - h.h) / 2.);
        let life = vec![(*x, top + h.h), (*x, y)];
        let key = format!("life:{id}");
        g.push(Node::line(key, life, MINIMAP_TILE_IN_VIEW, 1.));
        boxes.push(h.at(left, top));
    }
    g.children.extend(arrows);
    g.children.extend(labels);
    g.children.extend(boxes);
    Some(g.size(at[at.len() - 1], y))
}

struct Event<'a> {
    when: &'a str,
    what: &'a str,
    hot: bool,
}

fn event(line: &str) -> Option<Event<'_>> {
    let (line, hot) = marked(line);
    let alone = || line.strip_suffix(':').map(|when| (when, ""));
    let (when, what) = line.split_once(": ").or_else(alone).unwrap_or(("", line));
    (!line.is_empty()).then_some(Event { when, what, hot })
}

pub(super) fn timeline(m: &dyn Measure, lines: &[Value], w: f32) -> Option<Node> {
    const WHEN: Font = Font::mono(12.);
    const WHAT: Font = Font::ui(13.5);
    const DOT: f32 = 9.;
    let lines = strings(lines);
    let events: Vec<Event> = lines.iter().filter_map(|l| event(l)).collect();
    let when = |e: &Event| paragraph(m, "when", e.when, w * 0.35, WHEN, TEXT_SECONDARY);
    let whens: Vec<Node> = events.iter().map(when).collect();
    let column = whens.iter().map(|t| t.w).fold(0., f32::max);
    let rail = if column > 0. { column + 14. } else { 0. } + DOT / 2.;
    let left = rail + DOT / 2. + 12.;
    let mut g = Node::group("timeline");
    let mut links = Vec::new();
    let mut twins: HashMap<&str, usize> = HashMap::new();
    let (mut y, mut above) = (0., None);
    for (e, when) in events.iter().zip(whens) {
        let name = if e.when.is_empty() { e.what } else { e.when };
        let nth = twins.entry(name).or_default();
        *nth += 1;
        let key = format!("{name}#{nth}");
        let ink = if e.hot { TEXT } else { TEXT_PROSE };
        let what = paragraph(m, "what", e.what, w - left, WHAT, ink).at(left, 0.);
        let h = when.h.max(what.h);
        let dot = if e.hot { ACCENT_OUTLINE } else { WIRE };
        let dot = Node::rect("dot", dot, DOT / 2.)
            .at(rail - DOT / 2., 10. - DOT / 2.)
            .size(DOT, DOT)
            .enter(Enter::Pop);
        let mut row = Node::group(format!("e:{key}")).at(0., y).size(w, h);
        row.children.extend([when.at(0., 1.), what, dot]);
        g.push(row);
        if let Some((key, from)) = above.replace((key, y + 18.)) {
            let link = vec![(rail, from), (rail, y + 2.)];
            links.push(Node::line(format!("l:{key}"), link, WINDOW_HAIRLINE, 1.5));
        }
        y += h + 12.;
    }
    g.children.extend(links);
    (!events.is_empty()).then(|| g.size(w, y - 12.))
}
