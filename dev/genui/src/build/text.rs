//! Words: wrapping, inline code and bold, and the little markdown a reply needs around its UI.

use clerse_theme::tokens::*;

use super::PANEL;
use crate::lang::Value;
use crate::node::{Enter, Font, Measure, Node, Weight};

struct Word {
    text: String,
    font: Font,
    color: u32,
    space: bool,
}

/// `code`, **bold** and plain words. An unclosed mark styles what follows it: the closing one is
/// most likely still on its way.
fn words(s: &str, font: Font, color: u32) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let (mut code, mut bold, mut space, mut em) = (false, false, false, false);
    let mut cur = String::new();
    let mut it = s.chars().peekable();
    let flush =
        |cur: &mut String, space: &mut bool, code: bool, bold: bool, out: &mut Vec<Word>| {
            if !cur.is_empty() {
                let f = match (code, bold) {
                    (true, _) => Font {
                        size: font.size * 0.92,
                        mono: true,
                        weight: Weight::Regular,
                    },
                    (_, true) => Font {
                        weight: Weight::Semibold,
                        ..font
                    },
                    _ => font,
                };
                let color = if code {
                    ACCENT_TEXT
                } else if bold {
                    TEXT
                } else {
                    color
                };
                out.push(Word {
                    text: std::mem::take(cur),
                    font: f,
                    color,
                    space: *space,
                });
                *space = false;
            }
        };
    while let Some(c) = it.next() {
        match c {
            '`' => {
                flush(&mut cur, &mut space, code, bold, &mut out);
                code = !code;
            }
            '*' if !code && it.peek() == Some(&'*') => {
                it.next();
                flush(&mut cur, &mut space, code, bold, &mut out);
                bold = !bold;
            }
            // *emphasis*: opens before a letter, closes after one.
            '*' if !code
                && if em {
                    !cur.is_empty()
                } else {
                    cur.is_empty() && it.peek().is_some_and(|c| c.is_alphabetic())
                } =>
            {
                em = !em;
            }
            c if c.is_whitespace() => {
                flush(&mut cur, &mut space, code, bold, &mut out);
                space = true;
            }
            c => cur.push(c),
        }
    }
    flush(&mut cur, &mut space, code, bold, &mut out);
    out
}

/// Wrapped text, one node per word so each can come in on its own.
pub fn paragraph(m: &dyn Measure, key: &str, s: &str, w: f32, font: Font, color: u32) -> Node {
    // The only tags models write in prose; there is no smaller, lower type here.
    let s = &["<sub>", "</sub>", "<sup>", "</sup>"]
        .iter()
        .fold(s.to_string(), |s, t| s.replace(t, ""));
    let lh = (font.size * 1.45).round();
    let w = w.max(font.size);
    let mut g = Node::group(key);
    let ws = words(s, font, color);
    let (mut x, mut y, mut widest) = (0f32, 0., 0f32);
    let mut n = 0;
    let mut i = 0;
    while i < ws.len() {
        // Pieces with no space between them (`code`, then a comma) wrap as one.
        let end = (i + 1..ws.len()).find(|j| ws[*j].space).unwrap_or(ws.len());
        let widths: Vec<f32> = ws[i..end]
            .iter()
            .map(|p| m.width(&p.text, p.font))
            .collect();
        let total: f32 = widths.iter().sum();
        let gap = if ws[i].space && x > 0. {
            m.width(" ", font)
        } else {
            0.
        };
        if x > 0. && x + gap + total > w {
            (x, y) = (0., y + lh);
        } else {
            x += gap;
        }
        for (p, pw) in ws[i..end].iter().zip(widths) {
            for (text, pw) in broken(m, &p.text, p.font, pw, w) {
                if x > 0. && x + pw > w + 0.5 && total > w {
                    (x, y) = (0., y + lh);
                }
                let mut t = Node::text(format!("{n}"), text, p.font, p.color)
                    .at(x, y)
                    .enter(Enter::Rise);
                t.snap = true;
                g.push(t.size(pw, lh));
                n += 1;
                x += pw;
                widest = widest.max(x);
            }
        }
        i = end;
    }
    g.size(widest.min(w), if n == 0 { 0. } else { y + lh })
}

/// A word wider than the line, cut into pieces that fit.
fn broken(m: &dyn Measure, s: &str, f: Font, sw: f32, w: f32) -> Vec<(String, f32)> {
    if sw <= w {
        return vec![(s.to_string(), sw)];
    }
    let mut out: Vec<(String, f32)> = vec![(String::new(), 0.)];
    for c in s.chars() {
        let cw = m.width(c.encode_utf8(&mut [0; 4]), f);
        if out.last().is_some_and(|l| l.1 + cw > w && !l.0.is_empty()) {
            out.push((String::new(), 0.));
        }
        let l = out.last_mut().expect("starts with one");
        l.0.push(c);
        l.1 += cw;
    }
    out
}

/// Something that can't be drawn, as it was written.
pub fn source(m: &dyn Measure, key: &str, src: &str, w: f32) -> Node {
    let mut b = Node::rect(format!("{key}!"), PANEL, 8.);
    b.clip = true;
    let mut y = 10.;
    for (i, l) in src.lines().enumerate() {
        // Marks mean nothing in source: show them.
        let plain = l.replace(['`', '*'], "");
        let t = paragraph(
            m,
            &format!("{i}"),
            &plain,
            w - 24.,
            Font::mono(12.5),
            TEXT_SECONDARY,
        );
        let h = t.h.max(18.);
        b.push(t.at(12., y));
        y += h;
    }
    b.size(w, y + 10.)
}

pub fn markdown(m: &dyn Measure, key: &str, s: &str, w: f32) -> Node {
    let mut g = Node::group(key);
    let mut y = 0.;
    let mut code: Option<Vec<&str>> = None;
    let mut para = String::new();
    let mut k = 0;
    let mut add = |n: Node, x: f32, gap: f32| {
        let h = n.h;
        g.push(n.at(x, y));
        y += h + gap;
    };
    let mut lines: Vec<&str> = s.lines().collect();
    lines.push("");
    let mut rows: Vec<Vec<Value>> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if t.starts_with("```") || (code.is_some() && i + 1 == lines.len()) {
            match code.take() {
                Some(c) => {
                    let mut b = Node::rect(format!("c{k}"), PANEL, 8.);
                    for (i, c) in c.iter().enumerate() {
                        b.push(
                            Node::text(format!("{i}"), *c, Font::mono(12.5), TEXT_PROSE)
                                .at(12., 10. + i as f32 * 18.),
                        );
                    }
                    b.clip = true;
                    add(b.size(w, 20. + c.len() as f32 * 18.), 0., 10.);
                    k += 1;
                }
                None => code = Some(Vec::new()),
            }
            continue;
        }
        if let Some(c) = &mut code {
            c.push(l);
            continue;
        }
        let row = t.starts_with('|');
        if row {
            let cells: Vec<&str> = t.trim_matches('|').split('|').map(str::trim).collect();
            if !cells
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|c| "-: ".contains(c)))
            {
                rows.push(
                    cells
                        .iter()
                        .map(|c| Value::Str {
                            s: (*c).into(),
                            done: true,
                        })
                        .collect(),
                );
            }
        } else if !rows.is_empty() {
            let cols: Vec<String> = rows.remove(0).iter().map(Value::text).collect();
            let body: Vec<Value> = rows
                .drain(..)
                .map(|items| Value::List { items, done: true })
                .collect();
            let mut t = super::table::grid(m, &cols, &body, false, w);
            t.key = format!("p{k}");
            add(t, 0., 12.);
            k += 1;
        }
        let head = t.starts_with('#');
        let bullet = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "));
        let numbered = t
            .split_once(". ")
            .filter(|x| x.0.len() < 3 && x.0.parse::<u8>().is_ok());
        let item = bullet.or(numbered.map(|x| x.1));
        if (t.is_empty() || head || row || item.is_some()) && !para.is_empty() {
            add(
                paragraph(m, &format!("p{k}"), &para, w, super::BODY, TEXT_PROSE),
                0.,
                8.,
            );
            para.clear();
            k += 1;
        }
        if head {
            let h = t.trim_start_matches('#').trim();
            add(
                paragraph(m, &format!("p{k}"), h, w, Font::semi(16.), TEXT),
                0.,
                8.,
            );
            k += 1;
        } else if let Some(t) = item {
            let mut r = Node::group(format!("p{k}"));
            let x = if let Some((n, _)) = numbered {
                r.push(Node::text("n", format!("{n}."), super::BODY, TEXT_HINT).at(2., 0.));
                24.
            } else {
                r.push(Node::rect("dot", TEXT_HINT, 2.5).at(4., 8.).size(5., 5.));
                18.
            };
            let t = paragraph(m, "t", t, w - x, super::BODY, TEXT_PROSE).at(x, 0.);
            let h = t.h;
            r.push(t);
            add(r.size(w, h), 0., 5.);
            k += 1;
        } else if !t.is_empty() && !row {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(t);
        }
    }
    let h = g.children.last().map_or(0., |c| c.y + c.h);
    g.size(w, h)
}
