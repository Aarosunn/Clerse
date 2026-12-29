use clerse_theme::tokens::*;

use super::text::paragraph;
use super::{Args, Cx, hold, value};
use crate::figure::shows;
use crate::lang::Value;
use crate::node::{Button, Font, Node, centered};

const BUTTON: f32 = 26.;
const COUNT: Font = Font::medium(12.5);
const CAPTION: Font = Font::ui(13.5);
const LEAST_CAPTION: f32 = 160.;

#[derive(Clone, Copy, Default)]
pub struct Turned<'a> {
    pub to: &'a [usize],
    pub held: bool,
}

struct Frame<'a> {
    caption: &'a str,
    figure: Option<&'a Value>,
    done: bool,
}

fn unwritten(v: &Value) -> bool {
    matches!(v, Value::Ref(_) | Value::Null)
}

fn frame_of(v: &Value) -> Option<Frame<'_>> {
    let parts: &[Value] = match v {
        Value::Call { name, args, .. } if name == "Frame" => args,
        Value::List { items, .. } => items,
        Value::Call { .. } => std::slice::from_ref(v),
        Value::Ref(_) | Value::Null => &[],
        _ => return None,
    };
    let (caption, figure) = match parts {
        [Value::Str { s, .. }, rest @ ..] => (s.as_str(), rest.first()),
        [figure, rest @ ..] => (
            rest.first().and_then(Value::str).unwrap_or(""),
            Some(figure),
        ),
        [] => ("", None),
    };
    Some(Frame {
        caption,
        figure,
        done: v.done() && !unwritten(v),
    })
}

pub(super) fn build(cx: &Cx, a: &Args, ready: bool, w: f32, depth: usize) -> Option<Node> {
    let walk = cx.walks.replace(cx.walks.get() + 1);
    let there = a.list(0).iter();
    let there = there.filter(|v| !cx.doc.done || !unwritten(v));
    let frames: Vec<Frame> = there.filter_map(frame_of).collect();
    let last = frames.len().checked_sub(1)?;
    let now = cx.turned.to.get(walk).map_or(0, |at| (*at).min(last));
    let mut shown = None;
    let mut tallest = 0f32;
    for (i, f) in frames.iter().enumerate() {
        let figure = (f.figure).filter(|v| !cx.doc.done || !matches!(v, Value::Ref(_)));
        let built = figure
            .and_then(|v| value(cx, "figure", v, w, true, depth + 1))
            .filter(|n| !cx.doc.done || shows(n));
        if built.is_none() && ready && figure.is_some_and(Value::done) {
            return None;
        }
        let waits = built.is_none() && !f.done && !cx.doc.done && i == now;
        let built = built.or_else(|| waits.then(|| hold(cx, "", w)));
        tallest = tallest.max(built.as_ref().map_or(0., |n| n.h));
        if i == now {
            shown = built;
        }
    }
    if ready && tallest == 0. {
        return None;
    }
    let mut g = Node::group("walk");
    g.children.extend(shown);
    let y = if tallest > 0. { tallest + 14. } else { 0. };

    let alone = ready && last == 0;
    let beside = if alone {
        0.
    } else {
        buttons(cx, &mut g, (walk, now, last), y) + 14.
    };
    let (x, top) = if alone {
        (0., y)
    } else if w - beside < LEAST_CAPTION {
        (0., y + BUTTON + 8.)
    } else {
        (beside, y + 3.)
    };
    let captions = frames.iter().enumerate().map(|(i, f)| {
        let key = format!("caption{i}");
        paragraph(cx.m, &key, f.caption, w - x, CAPTION, TEXT_PROSE).at(x, top)
    });
    let captions: Vec<Node> = captions.collect();
    let least = if alone { y } else { y + BUTTON };
    let low = captions.iter().map(|c| c.y + c.h).fold(least, f32::max);
    g.children.extend(captions.into_iter().nth(now));
    Some(g.size(w, low))
}

fn buttons(cx: &Cx, g: &mut Node, (walk, now, last): (usize, usize, usize), y: f32) -> f32 {
    let widest = format!("{} / {}", last + 1, last + 1);
    let count_w = cx.m.width(&widest, COUNT) + 16.;
    let live = cx.ended && !cx.turned.held;
    let button = |on: bool, to: Option<usize>| {
        let to = to.filter(|to| live && *to <= last);
        button(Button { walk, on, to })
    };
    let count = format!("{} / {}", now + 1, last + 1);
    let (x, middle) = (BUTTON + count_w / 2., y + BUTTON / 2.);
    g.push(button(false, now.checked_sub(1)).at(0., y));
    g.push(centered(
        cx.m,
        "count",
        &count,
        COUNT,
        TEXT_SECONDARY,
        x,
        middle,
    ));
    g.push(button(true, Some(now + 1)).at(BUTTON + count_w, y));
    2. * BUTTON + count_w
}

fn button(it: Button) -> Node {
    let ink = if it.to.is_some() {
        TEXT.into()
    } else {
        QUOTE_LINE
    };
    let (key, wing) = if it.on { ("on", -2.) } else { ("back", 2.) };
    let mut b = Node::rect(key, CHAT_BOX, 7.).size(BUTTON, BUTTON);
    let middle = BUTTON / 2.;
    let arrow = [(wing, -4.), (-wing, 0.), (wing, 4.)].map(|p| (middle + p.0, middle + p.1));
    b.push(Node::line("arrow", arrow.to_vec(), ink, 1.6));
    b.button = Some(it);
    b
}
