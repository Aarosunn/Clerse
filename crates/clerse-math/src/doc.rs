use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use crate::cursor::Step;
use crate::latex::{joined, parse_latex, to_latex};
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
    pub(crate) letters: Option<Rc<Source>>,
    pub(crate) covered: Option<Rc<Covered>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Covered {
    cells: Vec<Cell>,
    typed: Vec<char>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    code: String,
    nodes: Vec<Node>,
}

impl Source {
    fn unmarked(&self) -> String {
        self.code[2..self.code.len() - 2].into()
    }
}

impl Cell {
    pub fn text(c: char, hold: Hold) -> Self {
        Self {
            node: Node::Char(c),
            math: None,
            hold,
            source: None,
            letters: None,
            covered: None,
        }
    }

    pub fn math(node: Node, id: u32, hold: Hold) -> Self {
        Self {
            node,
            math: Some(id),
            hold,
            source: None,
            letters: None,
            covered: None,
        }
    }

    fn is_same_but_for_letters(&self, other: &Self) -> bool {
        let with_these_letters = || Self {
            letters: self.letters.clone(),
            ..other.clone()
        };
        self == other || *self == with_these_letters()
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
        for run in doc.runs_between_dollars().into_iter().rev() {
            doc.cover_between_dollars(run);
        }
        doc
    }

    fn source(&self, run: &Range<usize>) -> Option<&Source> {
        self.if_unchanged(run, self.cells[run.start].source.as_ref()?)
    }

    fn if_unchanged<'a>(&self, run: &Range<usize>, source: &'a Source) -> Option<&'a Source> {
        let nodes = self.cells[run.clone()].iter().map(|c| &c.node);
        nodes.eq(&source.nodes).then_some(source)
    }

    pub(crate) fn letters_of(&self, run: &Range<usize>) -> Option<&str> {
        let letters = self.cells[run.start].letters.as_ref()?;
        Some(&self.if_unchanged(run, letters)?.code)
    }

    pub(crate) fn written(&self, run: &Range<usize>) -> Option<&str> {
        let code = || Some(self.source(run)?.code.as_str());
        self.letters_of(run).or_else(code)
    }

    pub(crate) fn keep_letters(&mut self, run: &Range<usize>, code: String) {
        let nodes = self.nodes(run.clone());
        self.cells[run.start].letters = Some(Rc::new(Source { code, nodes }));
    }

    pub(crate) fn keep_code_as_letters(&mut self) {
        for run in self.runs() {
            if let Some(code) = self.source(&run).map(Source::unmarked) {
                self.keep_letters(&run, code);
            }
        }
    }

    pub(crate) fn is_as_read(&self, run: &Range<usize>) -> bool {
        self.source(run).is_some()
    }

    fn spelled(&self, range: Range<usize>) -> String {
        let row = self.nodes(range.clone());
        let plain = to_latex(&row);
        let source_at = |at: usize| {
            let source = self.cells[at].source.as_ref()?;
            let end = at + source.nodes.len();
            let is_whole = end <= range.end && self.source(&(at..end)).is_some();
            is_whole.then(|| (end, source.unmarked()))
        };
        let (mut parts, mut from, mut at) = (vec![], range.start, range.start);
        while at < range.end {
            let Some((end, code)) = source_at(at) else {
                at += 1;
                continue;
            };
            parts.extend([(from, to_latex(&self.nodes(from..at))), (at, code)]);
            (from, at) = (end, end);
        }
        if parts.is_empty() {
            return plain;
        }
        parts.push((from, to_latex(&self.nodes(from..range.end))));
        for (at, code) in &mut parts {
            let before = self.cells[range.start..*at].iter().rev();
            let mut before = before.map(|c| &c.node).filter(|n| !n.is_space());
            if matches!(before.next(), Some(Node::Script { .. }))
                && code.trim_start().starts_with(['^', '_'])
            {
                code.insert_str(0, "{}");
            }
        }
        let code = joined(parts.iter().map(|(_, code)| &**code));
        let drawn = |row: Vec<Node>| -> Vec<Node> {
            row.into_iter().filter(|node| !node.is_space()).collect()
        };
        let is_same = read_all(&code).is_some_and(|read| drawn(read) == drawn(row));
        if is_same { code } else { plain }
    }

    pub(crate) fn changed_runs(&self) -> Vec<Range<usize>> {
        let mut runs = self.runs();
        runs.retain(|run| self.source(run).is_none());
        runs
    }

    pub(crate) fn typed_in(text: &str, by_hand: &Range<usize>) -> Self {
        let cell = |(at, c)| match by_hand.contains(&at) {
            true => Cell::text(c, Hold::Free),
            false => Cell::text(c, Hold::Loaded),
        };
        let cells = text.chars().enumerate().map(cell);
        Self {
            cells: cells.collect(),
            ids: 0,
        }
    }

    pub(crate) fn differs_only_in_letters(&self, other: &Self) -> bool {
        let mut cells = self.cells.iter().zip(&other.cells);
        self != other
            && self.ids == other.ids
            && self.cells.len() == other.cells.len()
            && cells.all(|(a, b)| a.is_same_but_for_letters(b))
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
        let literal = self.literal();
        let (mut open, mut in_tick, mut at) = (None, false, 0);
        while at < self.cells.len() {
            let mut len = 1;
            if touches(&literal, &(at..at + 1)) {
                open = None;
            } else if is(at, '`') {
                (open, in_tick) = (None, true);
            } else if is(at, '\n') {
                in_tick = false;
                open = open.filter(|_| !is_line_blank(self.cells[at + 1..].iter().map(char_of)));
            } else if is(at, '\\') && is(at + 1, '(') {
                (open, len) = ((!in_tick).then_some(at), 2);
            } else if is(at, '\\')
                && is(at + 1, ')')
                && let Some(open) = open.take()
            {
                if let Some(cells) = self.between_marks(open..at + 2) {
                    return Some((open..at + 2, cells));
                }
            } else if open.is_some() && is(at, '\\') && is(at + 1, '\\') && !is(at + 2, '(') {
                len = 2;
            }
            at += len;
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
        formula_at(&chars).filter(|(_, len)| *len == chars.len())?;
        Some(Self::load(&text).cells)
    }

    fn add_text(&mut self, chars: &[char]) {
        let cells = chars.iter().map(|&c| Cell::text(c, Hold::Loaded));
        self.cells.extend(cells);
    }

    pub fn new_id(&mut self) -> u32 {
        self.ids += 1;
        self.ids
    }

    pub(crate) fn put_in(&mut self, at: usize, mut other: Self) {
        let ids = self.ids;
        let move_id = |cell: &mut Cell| {
            if let Some(id) = &mut cell.math {
                *id += ids;
            }
        };
        for cell in &mut other.cells {
            move_id(cell);
            if let Some(covered) = &mut cell.covered {
                Rc::make_mut(covered).cells.iter_mut().for_each(move_id);
            }
        }
        self.ids += other.ids;
        self.cells.splice(at..at, other.cells);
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
                && let Some(source) = self.source(&run)
            {
                out.push_str(&source.code);
                at = run.end;
                continue;
            }
            let end = run.end.min(range.end);
            out.push_str(&format!("\\({}\\)", self.spelled(at..end)));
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
        code_spans(&self.chars())
    }

    pub(crate) fn dollars(&self) -> Vec<Range<usize>> {
        let spans = |chars: &[char]| dollar_spans(chars, &code_spans(chars));
        self.spans_with_breaks(self.chars(), spans)
    }

    pub(crate) fn runs_between_dollars(&self) -> Vec<Range<usize>> {
        let mut runs = self.runs();
        if !runs.is_empty() {
            let dollars = self.dollars();
            runs.retain(|run| touches(&dollars, run));
        }
        runs
    }

    pub(crate) fn literal(&self) -> Vec<Range<usize>> {
        self.spans_with_breaks(self.chars(), literal_spans)
    }

    fn spans_with_breaks(
        &self,
        chars: Vec<char>,
        spans: impl Fn(&[char]) -> Vec<Range<usize>>,
    ) -> Vec<Range<usize>> {
        let mut broken = if chars.contains(&'$') {
            self.runs()
        } else {
            vec![]
        };
        broken.retain(|run| self.between_dollars(run).contains('\n'));
        if broken.is_empty() {
            return spans(&chars);
        }
        let (mut shown, mut places, mut from) = (vec![], vec![], 0);
        for Range { start, .. } in broken {
            shown.extend_from_slice(&chars[from..start]);
            shown.extend([FORMULA, '\n']);
            places.extend(from..start);
            places.extend([start, start]);
            from = start;
        }
        shown.extend_from_slice(&chars[from..]);
        places.extend(from..=chars.len());
        let to_cells = |span: Range<usize>| places[span.start]..places[span.end];
        spans(&shown).into_iter().map(to_cells).collect()
    }

    pub(crate) fn chars(&self) -> Vec<char> {
        self.cells.iter().map(char_of).collect()
    }

    pub fn is_literal_at(&self, at: usize) -> bool {
        let mut chars = self.chars();
        chars.insert(at, FORMULA);
        let code = code_spans(&chars);
        let line = self.line_of(at).start..at;
        let mut ticks = line.filter(|&i| chars[i] == '`');
        let here = at..at + 1;
        touches(&code, &here)
            || touches(&dollar_spans(&chars, &code), &here)
            || ticks.any(|i| !touches(&code, &(i..i + 1)))
    }

    pub(crate) fn is_marked_at(&self, at: usize) -> bool {
        let is_break = |i: &usize| self.cells[*i].text_char() == Some('\n');
        let is_end =
            |i: &usize| is_break(i) && is_line_blank(self.cells[i + 1..].iter().map(char_of));
        let start = (0..at).rev().find(is_end).map_or(0, |end| end + 1);
        let mut depth: Option<usize> = None;
        let mut before = None;
        for cell in &self.cells[start..at] {
            let c = cell.text_char();
            depth = match (before, c) {
                (_, Some('`')) => None,
                (Some('\\'), Some('(')) => Some(0),
                (_, Some('(')) => depth.map(|open| open + 1),
                (_, Some(')')) => depth.and_then(|open| open.checked_sub(1)),
                _ => depth,
            };
            before = c;
        }
        depth.is_some()
    }

    pub(crate) fn part_ids(&mut self) {
        let mut seen = HashSet::new();
        for run in self.runs() {
            if !seen.insert(self.cells[run.start].math) {
                let id = self.new_id();
                for cell in &mut self.cells[run] {
                    cell.math = Some(id);
                }
            }
        }
    }

    pub(crate) fn cover_as_code(&mut self, run: Range<usize>) -> usize {
        let code = self.source(&run).map(|source| source.code.clone());
        let letters = code.or_else(|| self.letters_of(&run).map(String::from));
        let letters = letters.unwrap_or_else(|| to_typed(&self.nodes(run.clone())));
        self.cover(run, &letters)
    }

    fn between_dollars(&self, run: &Range<usize>) -> String {
        let written = self.written(run).map(String::from);
        written.unwrap_or_else(|| self.spelled(run.clone()))
    }

    pub(crate) fn cover_between_dollars(&mut self, run: Range<usize>) -> usize {
        let code = self.between_dollars(&run);
        self.cover(run, &code)
    }

    fn cover(&mut self, run: Range<usize>, letters: &str) -> usize {
        let start = run.start;
        let cells = self.cells[run.clone()].to_vec();
        let len = self.put_letters(run, letters, Hold::Loaded);
        if let Some(first) = self.cells[start..start + len].first_mut() {
            let typed = letters.chars().collect();
            first.covered = Some(Rc::new(Covered { cells, typed }));
        }
        len
    }

    pub(crate) fn uncovered(&self) -> Option<(Range<usize>, Vec<Cell>)> {
        if self.cells.iter().all(|c| c.covered.is_none()) {
            return None;
        }
        let literal = self.literal();
        self.cells.iter().enumerate().find_map(|(at, cell)| {
            let covered = cell.covered.as_ref()?;
            let range = at..at + covered.typed.len();
            let now = self.cells.get(range.clone())?.iter().map(Cell::text_char);
            let is_same = now.eq(covered.typed.iter().map(|c| Some(*c)));
            (is_same && !touches(&literal, &range)).then(|| (range, covered.cells.clone()))
        })
    }

    pub fn make_text(&mut self, range: Range<usize>, hold: Hold) -> usize {
        let typed = to_typed(&self.nodes(range.clone()));
        self.put_letters(range, &typed, hold)
    }

    pub(crate) fn put_letters(&mut self, range: Range<usize>, letters: &str, hold: Hold) -> usize {
        let cells: Vec<Cell> = letters.chars().map(|c| Cell::text(c, hold)).collect();
        let len = cells.len();
        self.cells.splice(range, cells);
        len
    }
}

pub fn without_formulas(text: &str) -> (String, Vec<String>) {
    let doc = Doc::load(&text.replace(FORMULA, ""));
    let runs = doc.runs();
    let (mut words, mut at) = (String::new(), 0);
    for run in &runs {
        words.push_str(&doc.text_of(at..run.start));
        words.push(FORMULA);
        at = run.end;
    }
    words.push_str(&doc.text_of(at..doc.cells.len()));
    let formulas = runs.into_iter().map(|run| to_typed(&doc.nodes(run)));
    (words, formulas.collect())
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

pub const FORMULA: char = '\u{fffc}';

fn char_of(cell: &Cell) -> char {
    cell.text_char().unwrap_or(FORMULA)
}

fn is_line_blank(mut rest: impl Iterator<Item = char>) -> bool {
    let sign = rest.find(|c| *c == '\n' || !c.is_whitespace());
    sign.is_none_or(|c| c == '\n')
}

pub(crate) fn read_all(code: &str) -> Option<Vec<Node>> {
    let chars: Vec<char> = format!("\\({code}\\)").chars().collect();
    let (row, len) = formula_at(&chars)?;
    (len == chars.len()).then_some(row)
}

fn formula_at(chars: &[char]) -> Option<(Vec<Node>, usize)> {
    if !chars.starts_with(&['\\', '(']) {
        return None;
    }
    let mut at = 2;
    while at < chars.len() {
        #[cfg(test)]
        crate::work::add(1);
        match chars[at] {
            '`' => return None,
            '\n' if is_line_blank(chars[at + 1..].iter().copied()) => return None,
            '\\' if chars.get(at + 1) == Some(&'(') => return None,
            '\\' if chars[at + 1..].starts_with(&['\\', '(']) => return None,
            '\\' if chars.get(at + 1) == Some(&')') => {
                let code: String = chars[2..at].iter().collect();
                let code = code.replace('\n', " ");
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

pub(crate) fn literal_spans(chars: &[char]) -> Vec<Range<usize>> {
    let mut spans = code_spans(chars);
    let dollars = dollar_spans(chars, &spans);
    spans.retain(|code| !touches(&dollars, code));
    spans.extend(dollars);
    spans.sort_unstable_by_key(|span| span.start);
    spans
}

struct Opening {
    at: usize,
    is_double: bool,
    is_before_digit: bool,
}

fn dollar_spans(chars: &[char], code: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut code = code.iter().peekable();
    let mut open: Option<Opening> = None;
    let mut at = 0;
    while at < chars.len() {
        if let Some(span) = code.next_if(|span| span.start <= at) {
            at = span.end;
            continue;
        }
        let len = run_of(chars, at, '$');
        if len == 0 {
            let goes_on =
                |open: &Opening| open.is_double && !is_line_blank(chars[at + 1..].iter().copied());
            if chars[at] == '\n' {
                open = open.filter(goes_on);
            }
            at += 1;
            continue;
        }
        let is_double = len > 1;
        let is_in_double = open.as_ref().is_some_and(|open| open.is_double);
        let end = if is_in_double { at + len } else { at + 1 };
        let is_before_digit = chars.get(end).is_some_and(char::is_ascii_digit);
        let is_after_text = at > 0 && !chars[at - 1].is_whitespace();
        let closes = |open: &mut Opening| {
            let are_prices = open.is_before_digit && is_before_digit;
            open.is_double && is_double || is_after_text && !are_prices
        };
        if let Some(open) = open.take_if(closes) {
            out.push(open.at..end);
            at = end;
            continue;
        }
        if is_double || !is_in_double && !is_after_price(chars, at) {
            open = Some(Opening {
                at,
                is_double,
                is_before_digit,
            });
        }
        at += len;
    }
    out
}

fn is_after_price(chars: &[char], at: usize) -> bool {
    let before = chars[..at].strip_suffix(&[' ']).unwrap_or(&chars[..at]);
    let ends_word = |c: &char| c.is_whitespace() || ",.;:!?)".contains(*c);
    before.last().is_some_and(char::is_ascii_digit) && chars.get(at + 1).is_none_or(ends_word)
}

fn run_of(chars: &[char], at: usize, c: char) -> usize {
    let len = chars[at..].iter().take_while(|x| **x == c).count();
    #[cfg(test)]
    crate::work::add(len + 1);
    len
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
