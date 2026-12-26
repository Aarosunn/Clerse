use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use crate::cursor::Step;
use crate::latex::{parse_latex, to_latex};
use crate::node::Node;
use crate::typed::to_typed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Free,
    Loaded,
    Chosen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub node: Node,
    pub math: Option<u32>,
    pub hold: Hold,
    pub(crate) source: Option<Rc<Source>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Source {
    code: String,
    nodes: Vec<Node>,
}

impl Cell {
    pub fn text(c: char, hold: Hold) -> Self {
        Self {
            node: Node::Char(c),
            math: None,
            hold,
            source: None,
        }
    }

    pub fn math(node: Node, id: u32, hold: Hold) -> Self {
        Self {
            node,
            math: Some(id),
            hold,
            source: None,
        }
    }

    pub fn text_char(&self) -> Option<char> {
        match self.node {
            Node::Char(c) if self.math.is_none() => Some(c),
            _ => None,
        }
    }

    pub fn is_solid(&self) -> bool {
        self.math.is_some() && (self.hold != Hold::Free || self.node.is_structure())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doc {
    pub cells: Vec<Cell>,
    ids: u32,
}

impl Doc {
    pub fn load(text: &str) -> Self {
        let mut doc = Self::default();
        let chars: Vec<char> = text.chars().collect();
        let mut code = code_spans(&chars).into_iter().peekable();
        let mut at = 0;
        while at < chars.len() {
            if let Some(span) = code.next_if(|span| span.start <= at) {
                doc.add_text(&chars[at..span.end]);
                at = span.end;
                continue;
            }
            let until = code.peek().map_or(chars.len(), |span| span.start);
            match formula_at(&chars[at..until]) {
                Some((row, len)) => {
                    let id = doc.new_id();
                    let source = Source {
                        code: chars[at..at + len].iter().collect(),
                        nodes: row.clone(),
                    };
                    let first = doc.cells.len();
                    let cells = row.into_iter();
                    (doc.cells).extend(cells.map(|n| Cell::math(n, id, Hold::Loaded)));
                    doc.cells[first].source = Some(Rc::new(source));
                    at += len;
                }
                None => {
                    doc.add_text(&chars[at..=at]);
                    at += 1;
                }
            }
        }
        doc
    }

    fn source(&self, run: &Range<usize>) -> Option<&str> {
        let source = self.cells[run.start].source.as_ref()?;
        let nodes = self.cells[run.clone()].iter().map(|c| &c.node);
        nodes.eq(&source.nodes).then_some(&source.code)
    }

    pub(crate) fn changed_runs(&self) -> Vec<Range<usize>> {
        let mut runs = self.runs();
        runs.retain(|run| self.source(run).is_none());
        runs
    }

    pub fn typed(text: &str) -> Self {
        let cells = text.chars().map(|c| Cell::text(c, Hold::Free));
        Self {
            cells: cells.collect(),
            ids: 0,
        }
    }

    pub fn has_math(&self) -> bool {
        self.cells.iter().any(|c| c.math.is_some())
    }

    pub fn byte_at(&self, at: usize) -> usize {
        self.text_of(0..at).len()
    }

    pub fn place_at(&self, byte: usize) -> usize {
        let (mut at, mut here) = (0, 0);
        while at < self.cells.len() && here < byte {
            if let Some(c) = self.cells[at].text_char() {
                here += c.len_utf8();
                at += 1;
                continue;
            }
            let end = self.run_of(at).end;
            here += self.text_of(at..end).len();
            at = end;
        }
        at
    }

    pub(crate) fn ids(&self) -> u32 {
        self.ids
    }

    pub(crate) fn set_ids(&mut self, ids: u32) {
        self.ids = ids;
    }

    pub fn typed_marks(&self) -> Option<(Range<usize>, Vec<Cell>)> {
        let is = |at: usize, c: char| self.cells.get(at).is_some_and(|x| x.text_char() == Some(c));
        let mark = |at: usize, bracket| is(at, '\\') && is(at + 1, bracket);
        let code = self.code();
        let (mut open, mut ticks) = (None, 0);
        for at in 0..self.cells.len() {
            if is(at, '\n') {
                (open, ticks) = (None, 0);
            } else if is(at, '`') {
                (open, ticks) = (None, ticks + 1);
            } else if mark(at, '(') && ticks % 2 == 0 && !touches(&code, &(at..at + 1)) {
                open = Some(at);
            } else if mark(at, ')')
                && let Some(open) = open.take()
                && let Some(cells) = self.between_marks(open..at + 2)
            {
                return Some((open..at + 2, cells));
            }
        }
        None
    }

    fn between_marks(&self, range: Range<usize>) -> Option<Vec<Cell>> {
        let mut text = String::new();
        let mut at = range.start;
        let mut is_as_read = true;
        while at < range.end {
            is_as_read &= self.cells[at].hold == Hold::Loaded;
            if let Some(c) = self.cells[at].text_char() {
                text.push(c);
                at += 1;
                continue;
            }
            let end = self.run_of(at).end;
            is_as_read &= self.source(&(at..end)).is_some();
            let mut row = self.nodes(at..end);
            row.iter_mut().for_each(Node::show);
            text.push_str(&to_latex(&row));
            at = end;
        }
        if is_as_read && self.cells[range].iter().any(|c| c.math.is_some()) {
            return None;
        }
        let chars: Vec<char> = text.chars().collect();
        let (_, len) = formula_at(&chars)?;
        (len == chars.len()).then(|| Self::load(&text).cells)
    }

    fn add_text(&mut self, chars: &[char]) {
        let cells = chars.iter().map(|&c| Cell::text(c, Hold::Loaded));
        self.cells.extend(cells);
    }

    pub fn new_id(&mut self) -> u32 {
        self.ids += 1;
        self.ids
    }

    pub fn text(&self) -> String {
        self.text_of(0..self.cells.len())
    }

    pub fn text_of(&self, range: Range<usize>) -> String {
        let mut out = String::new();
        let mut at = range.start;
        while at < range.end {
            if let Some(c) = self.cells[at].text_char() {
                out.push(c);
                at += 1;
                continue;
            }
            let run = self.run_of(at);
            if run.start == at
                && run.end <= range.end
                && let Some(code) = self.source(&run)
            {
                out.push_str(code);
                at = run.end;
                continue;
            }
            let end = run.end.min(range.end);
            let row = self.nodes(at..end);
            out.push_str(&format!("\\({}\\)", to_latex(&row)));
            at = end;
        }
        out
    }

    pub fn nodes(&self, range: Range<usize>) -> Vec<Node> {
        self.cells[range].iter().map(|c| c.node.clone()).collect()
    }

    pub fn run_of(&self, at: usize) -> Range<usize> {
        let id = self.cells[at].math;
        let same = |c: &&Cell| c.math == id;
        let before = self.cells[..at].iter().rev().take_while(same).count();
        let after = self.cells[at..].iter().take_while(same).count();
        at - before..at + after
    }

    pub fn runs(&self) -> Vec<Range<usize>> {
        let mut out = vec![];
        let mut at = 0;
        while at < self.cells.len() {
            let run = self.run_of(at);
            at = run.end;
            if self.cells[run.start].math.is_some() {
                out.push(run);
            }
        }
        out
    }

    pub fn line_of(&self, at: usize) -> Range<usize> {
        let is_break = |c: &Cell| c.text_char() == Some('\n');
        let before = self.cells[..at].iter().rev().take_while(|c| !is_break(c));
        let after = self.cells[at..].iter().take_while(|c| !is_break(c));
        at - before.count()..at + after.count()
    }

    pub fn row(&self, path: &[Step]) -> Option<&Vec<Node>> {
        let (first, rest) = path.split_first()?;
        let mut row = self.cells.get(first.node)?.node.slot(first.slot)?;
        for step in rest {
            row = row.get(step.node)?.slot(step.slot)?;
        }
        Some(row)
    }

    pub fn row_mut(&mut self, path: &[Step]) -> Option<&mut Vec<Node>> {
        let (first, rest) = path.split_first()?;
        let mut row = (self.cells.get_mut(first.node)?.node).slot_mut(first.slot)?;
        for step in rest {
            row = row.get_mut(step.node)?.slot_mut(step.slot)?;
        }
        Some(row)
    }

    pub fn len_of(&self, path: &[Step]) -> usize {
        self.row(path).map_or(self.cells.len(), Vec::len)
    }

    pub fn node_at(&self, path: &[Step], at: usize) -> Option<&Node> {
        match self.row(path) {
            Some(row) => row.get(at),
            None => self.cells.get(at).map(|c| &c.node),
        }
    }

    pub fn node_mut(&mut self, path: &[Step], at: usize) -> Option<&mut Node> {
        if path.is_empty() {
            return self.cells.get_mut(at).map(|c| &mut c.node);
        }
        self.row_mut(path)?.get_mut(at)
    }

    pub fn code(&self) -> Vec<Range<usize>> {
        let char_of = |c: &Cell| c.text_char().unwrap_or('\u{fffc}');
        code_spans(&self.cells.iter().map(char_of).collect::<Vec<_>>())
    }

    pub fn is_code_at(&self, at: usize) -> bool {
        let char_of = |c: &Cell| c.text_char().unwrap_or('\u{fffc}');
        let mut chars: Vec<char> = self.cells.iter().map(char_of).collect();
        chars.insert(at, '\u{fffc}');
        code_spans(&chars).iter().any(|span| span.contains(&at))
    }

    pub fn make_text(&mut self, range: Range<usize>, hold: Hold) -> usize {
        let typed = to_typed(&self.nodes(range.clone()));
        let cells: Vec<Cell> = typed.chars().map(|c| Cell::text(c, hold)).collect();
        let len = cells.len();
        self.cells.splice(range, cells);
        len
    }
}

pub fn as_typed(text: &str) -> Cow<'_, str> {
    if !text.contains("\\(") {
        return Cow::Borrowed(text);
    }
    let mut doc = Doc::load(text);
    for run in doc.runs().into_iter().rev() {
        doc.make_text(run, Hold::Free);
    }
    Cow::Owned(doc.text())
}

fn formula_at(chars: &[char]) -> Option<(Vec<Node>, usize)> {
    if !chars.starts_with(&['\\', '(']) {
        return None;
    }
    let mut at = 2;
    while at < chars.len() {
        match chars[at] {
            '\n' | '`' => return None,
            '\\' if chars.get(at + 1) == Some(&'(') => return None,
            '\\' if chars[at + 1..].starts_with(&['\\', '(']) => return None,
            '\\' if chars.get(at + 1) == Some(&')') => {
                let code: String = chars[2..at].iter().collect();
                let row = parse_latex(&code).filter(|_| !code.trim().is_empty())?;
                return Some((row, at + 2));
            }
            '\\' if chars.get(at + 1).is_some_and(|c| *c != '\n') => at += 2,
            _ => at += 1,
        }
    }
    None
}

pub(crate) fn touches(spans: &[Range<usize>], range: &Range<usize>) -> bool {
    let next = spans.partition_point(|s| s.end <= range.start);
    spans.get(next).is_some_and(|s| s.start < range.end)
}

pub fn code_spans(chars: &[char]) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut at = 0;
    while at < chars.len() {
        let is_line_start = at == 0 || chars[at - 1] == '\n';
        if is_line_start && let Some(end) = block_end(chars, at) {
            out.push(at..end);
            at = end;
            continue;
        }
        let open = run_of(chars, at, '`');
        let close = if open > 0 {
            closing(chars, at, open)
        } else {
            None
        };
        if let Some(end) = close {
            out.push(at..end);
        }
        at = close.unwrap_or(at + open.max(1));
    }
    out
}

fn run_of(chars: &[char], at: usize, c: char) -> usize {
    chars[at..].iter().take_while(|x| **x == c).count()
}

fn closing(chars: &[char], at: usize, open: usize) -> Option<usize> {
    let mut end = at + open;
    while end < chars.len() && !chars[end..].starts_with(&['\n', '\n']) {
        let here = run_of(chars, end, '`');
        if here == open {
            return Some(end + here);
        }
        end += here.max(1);
    }
    None
}

fn block_end(chars: &[char], line: usize) -> Option<usize> {
    let end_of = |at: usize| at + chars[at..].iter().take_while(|c| **c != '\n').count();
    let fence = |line: usize, before: &str| {
        let marks = chars[line..].iter().take_while(|c| before.contains(**c));
        let at = line + marks.count();
        let sign = *chars.get(at).filter(|c| matches!(c, '`' | '~'))?;
        let count = run_of(chars, at, sign);
        Some((sign, count, at + count..end_of(at)))
    };
    let (sign, count, info) = fence(line, " \t>-*+")?;
    if count < 3 || (sign == '`' && chars[info.clone()].contains(&'`')) {
        return None;
    }
    let mut end = info.end;
    while end < chars.len() {
        let line = end + 1;
        end = end_of(line);
        if let Some((other, more, rest)) = fence(line, " \t>")
            && other == sign
            && more >= count
            && chars[rest].iter().all(|c| c.is_whitespace())
        {
            break;
        }
    }
    Some(end)
}
