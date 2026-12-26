use std::ops::Range;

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
}

impl Cell {
    pub fn text(c: char, hold: Hold) -> Self {
        Self {
            node: Node::Char(c),
            math: None,
            hold,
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
        let code = code_spans(&chars);
        let mut at = 0;
        while at < chars.len() {
            let in_code = code.iter().find(|span| span.contains(&at));
            if let Some(span) = in_code {
                doc.add_text(&chars[span.clone()]);
                at = span.end;
                continue;
            }
            match formula_at(&chars[at..]) {
                Some((row, len)) => {
                    let id = doc.new_id();
                    doc.cells.extend(row.into_iter().map(|node| Cell {
                        node,
                        math: Some(id),
                        hold: Hold::Loaded,
                    }));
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

    pub fn typed_marks(&self) -> Option<(Range<usize>, Vec<Cell>)> {
        let is = |at: usize, c: char| self.cells.get(at).is_some_and(|x| x.text_char() == Some(c));
        let mark = |at: usize, bracket| is(at, '\\') && is(at + 1, bracket);
        (0..self.cells.len())
            .filter(|&at| mark(at, '('))
            .find_map(|at| {
                let line = self.line_of(at);
                let ticks = (line.start..at).filter(|&i| is(i, '`')).count();
                if self.is_code_at(at) {
                    return None;
                }
                let close = (at + 2..line.end).find(|&i| mark(i, ')'))?;
                let mut text = String::from("\\(");
                let mut inner = at + 2;
                while inner < close {
                    match self.cells[inner].text_char() {
                        Some(c) => {
                            text.push(c);
                            inner += 1;
                        }
                        None => {
                            let end = self.run_of(inner).end.min(close);
                            text.push_str(&to_latex(&self.nodes(inner..end)));
                            inner = end;
                        }
                    }
                }
                text.push_str("\\)");
                let chars: Vec<char> = text.chars().collect();
                let (_, len) = formula_at(&chars)?;
                let loaded = Self::load(&text);
                let may_be_code = ticks % 2 == 1 && loaded.text() == text;
                let is_whole = len == chars.len() && !may_be_code;
                is_whole.then(|| (at..close + 2, loaded.cells))
            })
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
            let end = self.run_of(at).end.min(range.end);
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

fn formula_at(chars: &[char]) -> Option<(Vec<Node>, usize)> {
    if !chars.starts_with(&['\\', '(']) {
        return None;
    }
    let mut at = 2;
    while at < chars.len() {
        match chars[at] {
            '\n' | '`' | '\u{fffc}' => return None,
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

pub fn code_spans(chars: &[char]) -> Vec<Range<usize>> {
    let ticks = |at: usize| chars[at..].iter().take_while(|c| **c == '`').count();
    let mut out = vec![];
    let mut at = 0;
    while at < chars.len() {
        let open = ticks(at);
        if open == 0 {
            at += 1;
            continue;
        }
        let is_block = open >= 3 && (at == 0 || chars[at - 1] == '\n');
        let mut end = at + open;
        let mut close = None;
        while end < chars.len() {
            if !is_block && chars[end..].starts_with(&['\n', '\n']) {
                break;
            }
            let here = ticks(end);
            if here == open {
                close = Some(end + here);
                break;
            }
            end += here.max(1);
        }
        match close {
            Some(close) => out.push(at..close),
            None if is_block => out.push(at..chars.len()),
            None => {}
        }
        at = close.unwrap_or(if is_block { chars.len() } else { at + open });
    }
    out
}
