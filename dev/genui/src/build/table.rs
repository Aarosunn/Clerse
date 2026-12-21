//! `Table(title?, [columns], [[row], …])`

use clerse_theme::tokens::*;

use super::{Args, text::paragraph};
use crate::lang::Value;
use crate::node::{Enter, Font, Measure, Node, centered};

const HEAD: Font = Font::medium(12.5);
const CELL: Font = Font::ui(13.5);
const PADX: f32 = 12.;

/// A cell that is nothing but a known state reads as a mark and its word. High and low are bad and
/// good only in a column about something bad: `head` says so.
fn tone(head: &str, s: &str) -> Option<u32> {
    let head = head.to_lowercase();
    let bad = [
        "sever",
        "risk",
        "priority",
        "impact",
        "urgen",
        "difficult",
        "danger",
    ]
    .iter()
    .any(|w| head.contains(w));
    Some(match s.trim().to_lowercase().as_str() {
        "high" if bad => DANGER,
        "medium" | "moderate" if bad => SECTION_DOT_WAITING,
        "low" if bad => SUCCESS,
        "critical" | "error" | "failed" | "fail" | "blocker" => DANGER,
        "warning" | "warn" => SECTION_DOT_WAITING,
        "pass" | "passed" => SUCCESS,
        "info" | "nit" => TEXT_HINT,
        _ => return None,
    })
}

fn cell_text(v: &Value) -> String {
    match v {
        Value::Call { args, .. } => args.iter().map(Value::text).collect::<Vec<_>>().join(" "),
        v => v.text(),
    }
}

pub fn build(m: &dyn Measure, a: &Args, w: f32) -> Option<Node> {
    // Columns are still being named: their widths mean nothing yet.
    if a.list(0).is_empty() || !a.get(0)?.done() {
        return None;
    }
    let cols: Vec<String> = a.list(0).iter().map(Value::text).collect();
    Some(grid(m, &cols, a.list(1), a.done, w))
}

/// Also what a markdown table is drawn with.
pub fn grid(m: &dyn Measure, cols: &[String], rows: &[Value], done: bool, w: f32) -> Node {
    let n = cols.len();
    let rows: Vec<Vec<&Value>> = rows
        .iter()
        .map(|r| r.list().iter().take(n).collect())
        .collect();
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|v| cell_text(v)).collect())
        .collect();
    let numeric: Vec<bool> = (0..n)
        .map(|c| {
            let mut col = rows.iter().filter_map(|r| r.get(c)).peekable();
            col.peek().is_some() && col.all(|v| matches!(v, Value::Num(_)))
        })
        .collect();

    let widths = widths(m, cols, &cells, w);
    let mut g = Node::group("table");
    let mut x = 0.;
    let mut xs = Vec::new();
    for (c, name) in cols.iter().enumerate() {
        xs.push(x);
        let mut t = paragraph(
            m,
            &format!("h{c}"),
            name,
            widths[c] - PADX,
            HEAD,
            TEXT_SECONDARY,
        );
        t.x = if numeric[c] {
            x + widths[c] - PADX - t.w
        } else {
            x
        };
        g.push(t);
        x += widths[c];
    }
    let mut y = 26.;
    g.push(Node::line("rule", vec![(0., y), (w, y)], CONTROL_FILL, 1.));
    for (r, row) in cells.iter().enumerate() {
        let mut line = Node::group(format!("r{r}"));
        let mut h = 20f32;
        for (c, s) in row.iter().enumerate() {
            let t = match tone(&cols[c], s) {
                Some(color) => {
                    let mut p = Node::group(format!("c{c}"));
                    p.push(
                        Node::rect("m", color, 4.)
                            .at(0., 6.)
                            .size(8., 8.)
                            .enter(Enter::Pop),
                    );
                    let t = paragraph(m, "t", s, widths[c] - PADX - 14., CELL, TEXT).at(14., 0.);
                    let th = t.h;
                    p.push(t);
                    p.size(widths[c], th)
                }
                None => {
                    let ink = if c == 0 { TEXT } else { TEXT_PROSE };
                    let mut t = paragraph(m, &format!("c{c}"), s, widths[c] - PADX, CELL, ink);
                    if numeric[c] {
                        t.x = widths[c] - PADX - t.w;
                    }
                    t
                }
            };
            h = h.max(t.h);
            let x = t.x + xs[c];
            line.push(t.at(x, 0.));
        }
        // While the row grows, what wrapped into it shows as there is room.
        line.clip = true;
        g.push(line.at(0., y + 8.).size(w, h));
        y += h + 16.;
        if r + 1 < cells.len() {
            g.push(Node::line(
                format!("l{r}"),
                vec![(0., y), (w, y)],
                ROW_DIVIDER,
                1.,
            ));
        }
    }
    if done && cells.is_empty() {
        g.push(centered(
            m,
            "none",
            "No rows",
            CELL,
            TEXT_HINT,
            w / 2.,
            y + 18.,
        ));
        y += 36.;
    }
    g.size(w, y)
}

/// The columns that need little get it (in coarse steps, so one more letter does not move
/// everything beside it); the wide ones share the rest.
fn widths(m: &dyn Measure, cols: &[String], cells: &[Vec<String>], w: f32) -> Vec<f32> {
    let n = cols.len();
    let fair = w / n as f32;
    let natural: Vec<f32> = (0..n)
        .map(|c| {
            let head = m.width(&cols[c], HEAD);
            let body = cells
                .iter()
                .filter_map(|r| r.get(c))
                .map(|s| m.width(s, CELL) + if tone(&cols[c], s).is_some() { 14. } else { 0. })
                .fold(head, f32::max);
            ((body + PADX) / 28.).ceil() * 28.
        })
        .collect();
    let mut out = vec![0.; n];
    let mut wide: Vec<usize> = (0..n).collect();
    let mut left = w;
    loop {
        let share = left / wide.len().max(1) as f32;
        let fits: Vec<usize> = wide
            .iter()
            .copied()
            .filter(|c| natural[*c] <= share.max(fair * 0.8))
            .collect();
        if fits.len() == wide.len() {
            // Room for all: what is left over goes to every column alike.
            let spare =
                (left - wide.iter().map(|c| natural[*c]).sum::<f32>()).max(0.) / wide.len() as f32;
            wide.iter().for_each(|c| out[*c] = natural[*c] + spare);
            return out;
        }
        if fits.is_empty() {
            break;
        }
        for c in &fits {
            out[*c] = natural[*c];
            left -= natural[*c];
        }
        wide.retain(|c| !fits.contains(c));
    }
    let sum: f32 = wide.iter().map(|c| natural[*c].min(520.)).sum();
    for c in &wide {
        out[*c] = (left * natural[*c].min(520.) / sum).max(48.);
    }
    // More columns than the room takes: all of them give.
    let over = out.iter().sum::<f32>() / w;
    if over > 1. {
        out.iter_mut().for_each(|x| *x /= over);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_is_only_bad_where_the_column_says_so() {
        assert_eq!(tone("Severity", "high"), Some(DANGER));
        assert_eq!(tone("tokio", "high"), None);
        assert_eq!(tone("Result", "failed"), Some(DANGER));
    }
}
