use clerse_theme::tokens::*;

use super::text::paragraph;
use super::{Args, Cx, value};
use crate::lang::Value;
use crate::node::{Font, Node, Turn, centered};

const BUTTON: f32 = 26.;
const COUNT: Font = Font::medium(12.5);
const CAPTION: Font = Font::ui(13.5);
const LEAST_CAPTION: f32 = 160.;

struct Frame<'a> {
    caption: &'a str,
    figure: Option<&'a Value>,
}

fn frame_of(v: &Value) -> Option<Frame<'_>> {
    let parts: &[Value] = match v {
        Value::Call { args, .. } => args,
        Value::List { items, .. } => items,
        _ => return None,
    };
    let caption = parts.first().and_then(Value::str)?;
    Some(Frame {
        caption,
        figure: parts.get(1),
    })
}

pub(super) fn build(cx: &Cx, a: &Args, ready: bool, w: f32, depth: usize) -> Option<Node> {
    let walk = cx.walks.replace(cx.walks.get() + 1);
    let frames: Vec<Frame> = a.list(0).iter().filter_map(frame_of).collect();
    let last = frames.len().checked_sub(1)?;
    let now = cx.turned.get(walk).map_or(0, |at| (*at).min(last));
    let mut shown = None;
    let mut tallest = 0f32;
    for (i, f) in frames.iter().enumerate() {
        let Some(v) = f.figure else { continue };
        let figure = value(cx, "figure", v, w, true, depth + 1);
        if figure.is_none() && ready {
            return None;
        }
        tallest = tallest.max(figure.as_ref().map_or(0., |n| n.h));
        if i == now {
            shown = figure;
        }
    }
    if ready && frames.iter().all(|f| f.figure.is_none()) {
        return None;
    }
    let mut g = Node::group("walk");
    g.children.extend(shown);
    let y = if tallest > 0. { tallest + 14. } else { 0. };

    let count = format!("{} / {}", now + 1, last + 1);
    let widest = format!("{} / {}", last + 1, last + 1);
    let count_w = cx.m.width(&widest, COUNT) + 16.;
    let turn = |to: Option<usize>| to.filter(|_| cx.ended).map(|to| Turn { walk, to });
    let back = turn(now.checked_sub(1));
    let next = turn(Some(now + 1).filter(|to| *to <= last));
    let middle = BUTTON + count_w / 2.;
    g.push(button("back", back, false).at(0., y));
    let at = (middle, y + BUTTON / 2.);
    g.push(centered(
        cx.m,
        "count",
        &count,
        COUNT,
        TEXT_SECONDARY,
        at.0,
        at.1,
    ));
    g.push(button("next", next, true).at(BUTTON + count_w, y));

    let beside = 2. * BUTTON + count_w + 14.;
    let under = w - beside < LEAST_CAPTION;
    let (x, top) = if under {
        (0., y + BUTTON + 8.)
    } else {
        (beside, y + 3.)
    };
    let captions = frames.iter().enumerate().map(|(i, f)| {
        let key = format!("caption{i}");
        paragraph(cx.m, &key, f.caption, w - x, CAPTION, TEXT_PROSE).at(x, top)
    });
    let captions: Vec<Node> = captions.collect();
    let low = captions
        .iter()
        .map(|c| c.y + c.h)
        .fold(y + BUTTON, f32::max);
    g.children.extend(captions.into_iter().nth(now));
    Some(g.size(w, low))
}

fn button(key: &str, turn: Option<Turn>, forward: bool) -> Node {
    let ink = if turn.is_some() { TEXT } else { TEXT_FAINT };
    let mut b = Node::rect(key, PILL, 7.).size(BUTTON, BUTTON);
    let (middle, wing) = (BUTTON / 2., if forward { -2. } else { 2. });
    let arrow = [(wing, -4.), (-wing, 0.), (wing, 4.)].map(|p| (middle + p.0, middle + p.1));
    b.push(Node::line("arrow", arrow.to_vec(), ink, 1.6));
    b.turn = turn;
    b
}
