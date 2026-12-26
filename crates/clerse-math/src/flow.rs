use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use unicode_segmentation::UnicodeSegmentation;

use crate::cursor::Cursor;
use crate::doc::{Cell, Doc};
use crate::font::MathFont;
use crate::math::{Nodes, Piece, Placed, Ruler, Setter, Spot, Style};
use crate::node::{Node, Slot};
use crate::page::{Line, Page, Words};

const SPARE: f32 = 0.12;
const STEPS_IN_A_LINE: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub width: f32,
    pub line: f32,
    pub text_up: f32,
    pub text_down: f32,
    pub text_size: f32,
    pub math_size: f32,
    pub least_size: f32,
}

impl Look {
    fn above_base(&self) -> f32 {
        (self.line - self.text_up - self.text_down) / 2. + self.text_up
    }

    fn growth(&self, ink: f32, room: f32) -> f32 {
        if ink <= room {
            return 0.;
        }
        let step = self.line / STEPS_IN_A_LINE;
        ((ink + SPARE * self.text_size - room) / step).ceil() * step
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sizes(HashMap<u32, bool>);

impl Sizes {
    pub fn follow(&mut self, doc: &Doc, cursor: Option<&Cursor>) {
        let was = std::mem::take(&mut self.0);
        let Some(cursor) = cursor else { return };
        let line = doc.line_of(cursor.top_index());
        for run in doc.runs() {
            if line.start <= run.start
                && run.end <= line.end
                && let Some(id) = doc.cells[run.start].math
            {
                let is_large = was.get(&id).copied();
                let is_large = is_large.unwrap_or_else(|| is_alone(doc, &line, &run));
                self.0.insert(id, is_large);
            }
        }
    }

    fn is_large(&self, doc: &Doc, line: &Range<usize>, run: &Range<usize>) -> bool {
        let kept = doc.cells[run.start].math.and_then(|id| self.0.get(&id));
        kept.copied().unwrap_or_else(|| is_alone(doc, line, run))
    }
}

fn is_alone(doc: &Doc, line: &Range<usize>, run: &Range<usize>) -> bool {
    let others = line.clone().filter(|i| !run.contains(i));
    let mut others = others.map(|i| doc.cells[i].text_char());
    others.all(|c| c.is_some_and(char::is_whitespace))
}

pub fn set(doc: &Doc, font: &Rc<MathFont>, ruler: &dyn Ruler, look: &Look, sizes: &Sizes) -> Page {
    let setter = Setter {
        font: font.clone(),
        ruler,
        least_size: look.least_size,
    };
    let mut page = Page::default();
    let mut start = 0;
    loop {
        let line = doc.line_of(start);
        let mut strip = Strip::default();
        strip.fill(doc, &setter, look, sizes, line.clone());
        for row in rows(&strip.items, look.width) {
            strip.close(row, doc, look, line.start, &mut page);
        }
        if line.end >= doc.cells.len() {
            return page;
        }
        start = line.end + 1;
    }
}

struct Item {
    x: f32,
    w: f32,
    may_break: bool,
    hangs: bool,
    what: What,
}

enum What {
    Letter(Range<usize>),
    Math(Piece),
}

struct Run {
    start: usize,
    x: f32,
    xs: Vec<f32>,
}

#[derive(Default)]
struct Strip {
    items: Vec<Item>,
    runs: Vec<Run>,
    w: f32,
}

const AS_A_LETTER: char = 'x';

impl Strip {
    fn fill(&mut self, doc: &Doc, setter: &Setter, look: &Look, sizes: &Sizes, line: Range<usize>) {
        let mut before = '\0';
        let mut at = line.start;
        while at < line.end {
            if doc.cells[at].text_char().is_none() {
                let run = doc.run_of(at);
                let style = Style::new(look.math_size, sizes.is_large(doc, &line, &run));
                for (i, mut piece) in pieces(doc, &run, setter, style).into_iter().enumerate() {
                    if piece.w > look.width && look.width > 0. {
                        piece.shrink(look.width / piece.w);
                    }
                    let x = self.w;
                    self.w += piece.w + piece.after;
                    self.items.push(Item {
                        x,
                        w: piece.w,
                        may_break: i > 0 || setter.ruler.breaks(before, AS_A_LETTER),
                        hangs: false,
                        what: What::Math(piece),
                    });
                }
                before = AS_A_LETTER;
                at = run.end;
                continue;
            }
            let cells = doc.cells[at..line.end].iter();
            let text: String = cells.map_while(Cell::text_char).collect();
            let xs = setter.ruler.text(&text);
            let mut from = 0;
            for letter in text.graphemes(true) {
                let to = from + letter.chars().count();
                let first = letter.chars().next().unwrap_or(' ');
                self.items.push(Item {
                    x: self.w + xs[from],
                    w: xs[to] - xs[from],
                    may_break: setter.ruler.breaks(before, first),
                    hangs: first == ' ' && before != ' ',
                    what: What::Letter(at + from..at + to),
                });
                before = first;
                from = to;
            }
            let w = xs.last().copied().unwrap_or(0.);
            self.runs.push(Run {
                start: at,
                x: self.w,
                xs,
            });
            self.w += w;
            at += from;
        }
    }

    fn close(&mut self, row: Range<usize>, doc: &Doc, look: &Look, start: usize, page: &mut Page) {
        let row_x = self.items.get(row.start).map_or(0., |i| i.x);
        let (mut up, mut down) = (0_f32, 0_f32);
        for item in &self.items[row.clone()] {
            if let What::Math(piece) = &item.what {
                (up, down) = (up.max(piece.up), down.max(piece.down));
            }
        }
        let above = look.above_base();
        let below = look.line - above;
        let top = page.height();
        let text_top = top + look.growth(up, above);
        let base = text_top + above;
        let line = page.lines.len();
        let from = page.spots.len();
        page.lines.push(Line {
            top,
            text_top,
            base,
            bottom: text_top + look.line + look.growth(down, below),
            spots: (from, from),
            cells: (0, 0),
        });
        let spot = |at: usize, x: f32| Spot {
            cursor: Cursor::top(at),
            x,
            y: base,
            size: look.text_size,
            row_up: above,
            row_down: below,
        };
        if row.is_empty() {
            page.spots.push((line, spot(start, 0.)));
        }
        let mut words: Option<Range<usize>> = None;
        for item in &mut self.items[row] {
            match &mut item.what {
                What::Letter(cells) => match &mut words {
                    Some(words) => words.end = cells.end,
                    None => words = Some(cells.clone()),
                },
                What::Math(piece) => {
                    if let Some(words) = words.take() {
                        place(&self.runs, words, doc, row_x, line, &spot, page);
                    }
                    let piece = std::mem::take(piece);
                    let x = item.x - row_x;
                    page.spots.extend(piece.spots.into_iter().map(|s| {
                        let (x, y) = (s.x + x, s.y + base);
                        (line, Spot { x, y, ..s })
                    }));
                    let inks = piece.inks.into_iter();
                    page.inks
                        .extend(inks.map(|i| (line, Placed { x: i.x + x, ..i })));
                }
            }
        }
        if let Some(words) = words {
            place(&self.runs, words, doc, row_x, line, &spot, page);
        }
        page.end_line(from);
    }
}

fn pieces(doc: &Doc, run: &Range<usize>, setter: &Setter, style: Style) -> Vec<Piece> {
    let outer = Cursor::top(run.start);
    let nodes: Vec<&Node> = doc.cells[run.clone()].iter().map(|c| &c.node).collect();
    let [Node::Fence(fence)] = nodes[..] else {
        return setter.pieces(&Nodes { nodes, outer }, style, true);
    };
    if !fence.hidden || fence.body.is_empty() {
        return setter.pieces(&Nodes { nodes, outer }, style, true);
    }
    let body = Nodes {
        nodes: fence.body.iter().collect(),
        outer: outer.enter(run.start, Slot::Fence, 0),
    };
    let mut pieces = setter.pieces(&body, style, true);
    let edge = |piece: &mut Piece, inside: usize, at: usize| {
        let spot = piece
            .spots
            .iter()
            .find(|s| s.cursor == outer.enter(run.start, Slot::Fence, inside));
        if let Some(spot) = spot.cloned() {
            let cursor = Cursor::top(at);
            piece.spots.push(Spot { cursor, ..spot });
        }
    };
    if let Some(first) = pieces.first_mut() {
        edge(first, 0, run.start);
    }
    if let Some(last) = pieces.last_mut() {
        edge(last, fence.body.len(), run.end);
    }
    pieces
}

fn place(
    runs: &[Run],
    cells: Range<usize>,
    doc: &Doc,
    row_x: f32,
    line: usize,
    spot: &dyn Fn(usize, f32) -> Spot,
    page: &mut Page,
) {
    let Some(run) = runs.iter().rfind(|r| r.start <= cells.start) else {
        return;
    };
    let x = |at: usize| run.x + run.xs[at - run.start] - row_x;
    let spots = (cells.start..=cells.end).map(|at| (line, spot(at, x(at))));
    page.spots.extend(spots);
    let text = doc.cells[cells.clone()].iter();
    page.words.push(Words {
        text: text.filter_map(Cell::text_char).collect(),
        x: x(cells.start),
        line,
    });
}

fn rows(items: &[Item], width: f32) -> Vec<Range<usize>> {
    let (mut out, mut from, mut candidate) = (vec![], 0, None);
    for (at, item) in items.iter().enumerate() {
        if item.may_break && at > from {
            candidate = Some(at);
        }
        let is_over = |from: usize| item.x + item.w - items[from].x > width;
        while at > from && !item.hangs && is_over(from) {
            let to = candidate.take().unwrap_or(at);
            out.push(from..to);
            from = to;
        }
    }
    out.push(from..items.len());
    out
}
