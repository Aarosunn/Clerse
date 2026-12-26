use std::ops::Range;
use std::rc::Rc;

use unicode_segmentation::UnicodeSegmentation;

use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Doc};
use crate::font::MathFont;
use crate::math::{Nodes, Piece, Placed, Ruler, Setter, Spot, Style};
use crate::node::{Node, Slot};

const LINE_SPARE: f32 = 2.;
const TALL_LINE_SPARE: f32 = 5.;
const TALL: f32 = 1.6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub width: f32,
    pub line: f32,
    pub text_up: f32,
    pub text_down: f32,
    pub text_size: f32,
    pub math_size: f32,
    pub full_size: f32,
}

#[derive(Clone, Debug)]
pub struct Words {
    pub text: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub top: f32,
    pub base: f32,
    pub bottom: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub words: Vec<Words>,
    pub inks: Vec<Placed>,
    pub spots: Vec<(usize, Spot)>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

enum Part {
    Text {
        cells: Range<usize>,
        text: String,
        xs: Vec<f32>,
    },
    Math(Piece),
}

impl Part {
    fn width(&self) -> f32 {
        match self {
            Part::Text { xs, .. } => xs.last().copied().unwrap_or(0.),
            Part::Math(piece) => piece.w,
        }
    }
}

#[derive(Default)]
struct Unit {
    parts: Vec<Part>,
    after: f32,
}

impl Unit {
    fn width(&self) -> f32 {
        self.parts.iter().map(Part::width).sum()
    }
}

pub fn set(doc: &Doc, font: &Rc<MathFont>, ruler: &dyn Ruler, look: &Look) -> Page {
    let setter = Setter {
        font: font.clone(),
        ruler,
    };
    let mut page = Page::default();
    let mut start = 0;
    loop {
        let line = doc.line_of(start);
        let units = units(doc, &setter, look, line.clone());
        page.fill(units, look, line.start);
        if line.end >= doc.cells.len() {
            return page;
        }
        start = line.end + 1;
    }
}

fn is_alone(doc: &Doc, line: &Range<usize>, run: &Range<usize>) -> bool {
    let others = line.clone().filter(|i| !run.contains(i));
    let mut others = others.map(|i| doc.cells[i].text_char());
    others.all(|c| c.is_some_and(char::is_whitespace))
}

fn units(doc: &Doc, setter: &Setter, look: &Look, line: Range<usize>) -> Vec<Unit> {
    let mut out: Vec<Unit> = vec![];
    let mut unit = Unit::default();
    let mut at = line.start;
    while at < line.end {
        let cell = &doc.cells[at];
        let Some(c) = cell.text_char() else {
            let run = doc.run_of(at);
            let is_full = is_alone(doc, &line, &run);
            let base = if is_full {
                look.full_size
            } else {
                look.math_size
            };
            let nodes = Nodes {
                nodes: doc.cells[run.clone()].iter().map(|c| &c.node).collect(),
                outer: Cursor::top(run.start),
            };
            let pieces = setter.pieces(&nodes, Style::new(base, is_full), true);
            let count = pieces.len();
            for (i, piece) in pieces.into_iter().enumerate() {
                let after = piece.after;
                unit.parts.push(Part::Math(piece));
                if i + 1 < count {
                    unit.after = after;
                    out.push(std::mem::take(&mut unit));
                }
            }
            at = run.end;
            continue;
        };
        let is_space = c == ' ' || c == '\t';
        let text: String = doc.cells[at..line.end]
            .iter()
            .map_while(Cell::text_char)
            .take_while(|c| (*c == ' ' || *c == '\t') == is_space && !is_wide(*c))
            .collect();
        let text = if is_wide(c) { c.to_string() } else { text };
        let count = text.chars().count();
        let part = Part::Text {
            cells: at..at + count,
            xs: setter.ruler.text(&text),
            text,
        };
        at += count;
        if is_space {
            unit.after = part.width();
            unit.parts.push(part);
            out.push(std::mem::take(&mut unit));
        } else {
            unit.parts.push(part);
            if is_wide(c) {
                out.push(std::mem::take(&mut unit));
            }
        }
    }
    out.push(unit);
    out
}

fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFF60)
}

#[derive(Default)]
struct Row {
    parts: Vec<(f32, Part)>,
    x: f32,
}

impl Page {
    fn fill(&mut self, units: Vec<Unit>, look: &Look, start: usize) {
        let mut row = Row::default();
        for unit in units {
            let is_space_unit = matches!(unit.parts.last(), Some(Part::Text { text, .. }) if text.starts_with([' ', '\t']));
            let hanging = if is_space_unit { unit.after } else { 0. };
            let needed = unit.width() - hanging;
            if row.x > 0. && row.x + needed > look.width {
                self.close(std::mem::take(&mut row), look, start);
            }
            let after = if is_space_unit { 0. } else { unit.after };
            for part in unit.parts {
                for part in cut(part, look.width) {
                    if row.x > 0.
                        && row.x + part.width() - hanging > look.width
                        && needed > look.width
                    {
                        self.close(std::mem::take(&mut row), look, start);
                    }
                    let w = part.width();
                    row.parts.push((row.x, part));
                    row.x += w;
                }
            }
            row.x += after;
        }
        self.close(row, look, start);
    }

    fn close(&mut self, row: Row, look: &Look, start: usize) {
        let spare = (look.line - look.text_up - look.text_down) / 2.;
        let (mut up, mut down) = (look.text_up + spare, look.text_down + spare);
        for (_, part) in &row.parts {
            if let Part::Math(piece) = part {
                let is_tall = piece.up + piece.down > TALL * look.line;
                let spare = if is_tall { TALL_LINE_SPARE } else { LINE_SPARE };
                up = up.max(piece.up + spare);
                down = down.max(piece.down + spare);
            }
        }
        let top = self.lines.last().map_or(0., |l| l.bottom);
        let base = (top + up).round();
        let line = self.lines.len();
        self.lines.push(Line {
            top,
            base,
            bottom: base + down.ceil(),
        });
        let spot = |at: usize, x: f32| Spot {
            cursor: Cursor::top(at),
            x,
            y: base,
            size: look.text_size,
            row_up: look.text_up,
            row_down: look.text_down,
        };
        if row.parts.is_empty() {
            self.spots.push((line, spot(start, 0.)));
        }
        for (x, part) in row.parts {
            match part {
                Part::Text { cells, text, xs } => {
                    let places = cells.start..=cells.end;
                    let spots = places.zip(&xs).map(|(at, dx)| (line, spot(at, x + dx)));
                    self.spots.extend(spots);
                    if !text.trim().is_empty() {
                        self.words.push(Words { text, x, y: base });
                    }
                }
                Part::Math(piece) => {
                    let spots = piece.spots.into_iter().map(|s| {
                        let (x, y) = (s.x + x, s.y + base);
                        (line, Spot { x, y, ..s })
                    });
                    self.spots.extend(spots);
                    self.inks.extend(piece.inks.into_iter().map(|i| Placed {
                        x: i.x + x,
                        y: i.y + base,
                        ..i
                    }));
                }
            }
        }
    }

    pub fn height(&self) -> f32 {
        self.lines.last().map_or(0., |l| l.bottom)
    }

    pub fn spot(&self, cursor: &Cursor) -> Option<&(usize, Spot)> {
        self.spots.iter().rev().find(|(_, s)| s.cursor == *cursor)
    }

    pub fn hit(&self, stops: &[Cursor], x: f32, y: f32) -> Option<Cursor> {
        let line = self.lines.iter().position(|l| y < l.bottom);
        let line = line.unwrap_or(self.lines.len().checked_sub(1)?);
        self.nearest(stops, line, x, y)
    }

    fn nearest(&self, stops: &[Cursor], line: usize, x: f32, y: f32) -> Option<Cursor> {
        let away = |s: &Spot| {
            let (top, bottom) = (s.y - 0.75 * s.size, s.y + 0.25 * s.size);
            let dy = (top - y).max(y - bottom).max(0.);
            (s.x - x).powi(2) + 4. * dy.powi(2)
        };
        let here = self.spots.iter().filter(|(l, _)| *l == line);
        let here = here.filter(|(_, s)| stops.contains(&s.cursor));
        let found = here.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))?;
        Some(found.1.cursor.clone())
    }

    pub fn above_or_below(
        &self,
        doc: &Doc,
        stops: &[Cursor],
        cursor: &Cursor,
        by: isize,
    ) -> Option<Cursor> {
        let (line, spot) = self.spot(cursor)?;
        if let Some((path, slot)) = other_slot(doc, cursor, by) {
            let is_there = |c: &Cursor| {
                (c.path.split_last()).is_some_and(|(last, outer)| {
                    outer == path.path
                        && *last
                            == Step {
                                node: path.at,
                                slot,
                            }
                })
            };
            let there = self.spots.iter().filter(|(_, s)| is_there(&s.cursor));
            let there = there.filter(|(_, s)| stops.contains(&s.cursor));
            let away = |s: &Spot| (s.x - spot.x).abs();
            let found = there.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
            return found.map(|(_, s)| s.cursor.clone());
        }
        let Some(next) = line
            .checked_add_signed(by)
            .filter(|l| *l < self.lines.len())
        else {
            let end = if by < 0 { 0 } else { doc.cells.len() };
            return Some(Cursor::top(end));
        };
        self.nearest(stops, next, spot.x, self.lines[next].base)
    }

    pub fn areas(&self, path: &[Step], range: &Range<usize>) -> Vec<Area> {
        let inside = |s: &Spot| {
            s.cursor.path == path && range.start <= s.cursor.at && s.cursor.at <= range.end
        };
        let mut out = vec![];
        for (at, line) in self.lines.iter().enumerate() {
            let here = self.spots.iter().filter(|(l, s)| *l == at && inside(s));
            let here: Vec<&Spot> = here.map(|(_, s)| s).collect();
            let xs = here.iter().map(|s| s.x);
            let (from, to) = (
                xs.clone().fold(f32::MAX, f32::min),
                xs.fold(f32::MIN, f32::max),
            );
            let Some(first) = here.first() else { continue };
            let (y, bottom) = if path.is_empty() {
                (line.top, line.bottom)
            } else {
                (first.y - first.row_up, first.y + first.row_down)
            };
            out.push(Area {
                x: from,
                y,
                w: to - from,
                h: bottom - y,
            });
        }
        out
    }
}

fn cut(part: Part, width: f32) -> Vec<Part> {
    let Part::Text { cells, text, xs } = part else {
        return vec![part];
    };
    if xs.last().is_none_or(|w| *w <= width) {
        return vec![Part::Text { cells, text, xs }];
    }
    let letters: Vec<&str> = text.graphemes(true).collect();
    let (mut out, mut from, mut done) = (vec![], 0, 0);
    while done < letters.len() {
        let (mut end, mut count) = (from, 0);
        for letter in &letters[done..] {
            let next = end + letter.chars().count();
            if count > 0 && xs[next] - xs[from] > width {
                break;
            }
            (end, count) = (next, count + 1);
        }
        out.push(Part::Text {
            cells: cells.start + from..cells.start + end,
            text: letters[done..done + count].concat(),
            xs: xs[from..=end].iter().map(|x| x - xs[from]).collect(),
        });
        (from, done) = (end, done + count);
    }
    out
}

fn other_slot(doc: &Doc, cursor: &Cursor, by: isize) -> Option<(Cursor, Slot)> {
    let mut here = cursor.clone();
    while let Some(from) = here.slot() {
        here = here.before()?;
        let to = match (from, by < 0) {
            (Slot::Den, true) => Slot::Num,
            (Slot::Num, false) => Slot::Den,
            (Slot::Sub, true) => Slot::Sup,
            (Slot::Sup, false) => Slot::Sub,
            _ => continue,
        };
        let node: Option<&Node> = doc.node_at(&here.path, here.at);
        if node.is_some_and(|n| n.slot(to).is_some()) {
            return Some((here, to));
        }
    }
    None
}
