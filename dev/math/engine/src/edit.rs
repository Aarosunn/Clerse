use std::ops::Range;

use crate::cursor::{Cursor, Step, places, selected, step};
use crate::doc::{Cell, Doc, Hold};
use crate::latex::{parse_latex, to_latex};
use crate::node::{
    Class, Fence, Node, Row, Slot, base_of, char_of, pair, push_letter, typed_sym, without_group,
};
use crate::rules::{self, Growth, Guess, Near, Sign};
use crate::typed::{El, els, is_operator, parse_typed};

const LEAVES_SCRIPT: &str = "+-=<>*~";
const LEAVES_TERM: &str = ".,;:?\"$\\";
const UNDO_STEPS: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub doc: Doc,
    pub cursor: Cursor,
}

#[derive(Default)]
pub struct Editor {
    now: State,
    anchor: Option<Cursor>,
    undo: Vec<State>,
    redo: Vec<State>,
    before_change: Option<State>,
    before_marked: Option<State>,
    typing_word: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum New {
    None,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Left,
    Right,
    LineStart,
    LineEnd,
    Start,
    End,
}

impl Editor {
    pub fn load(text: &str) -> Self {
        let doc = Doc::load(text);
        let cursor = Cursor::top(doc.cells.len());
        Self {
            now: State { doc, cursor },
            ..Self::default()
        }
    }

    pub fn doc(&self) -> &Doc {
        &self.now.doc
    }
    pub fn cursor(&self) -> &Cursor {
        &self.now.cursor
    }
    pub fn state(&self) -> &State {
        &self.now
    }
    pub fn text(&self) -> String {
        self.now.doc.text()
    }

    pub fn replace_all(&mut self, text: &str) {
        self.edit(|e| {
            let loaded = Self::load(text);
            e.now = loaded.now;
        });
    }

    fn edit(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.now.clone();
        self.typing_word = false;
        self.before_change = None;
        change(self);
        self.anchor = None;
        self.remember(before);
    }

    fn remember(&mut self, before: State) {
        if before.doc != self.now.doc {
            self.undo.push(before);
            if self.undo.len() > UNDO_STEPS {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(state) = self.undo.pop() else {
            return false;
        };
        let undone = std::mem::replace(&mut self.now, state);
        self.redo.push(undone);
        self.rest();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(state) = self.redo.pop() else {
            return false;
        };
        let redone = std::mem::replace(&mut self.now, state);
        self.undo.push(redone);
        self.rest();
        true
    }

    fn rest(&mut self) {
        self.anchor = None;
        self.before_change = None;
        self.typing_word = false;
    }

    pub fn go(&mut self, go: Go, select: bool) {
        let from = self.now.cursor.clone();
        if !select && let Some((path, range)) = self.selection() {
            let at = match go {
                Go::Left => Some(range.start),
                Go::Right => Some(range.end),
                _ => None,
            };
            if let Some(at) = at {
                self.place(Cursor { path, at }, false);
                return;
            }
        }
        let doc = &self.now.doc;
        let line = doc.line_of(from.top_index());
        let to = match go {
            Go::Left => step(doc, &from, -1),
            Go::Right => step(doc, &from, 1),
            Go::LineStart => Some(Cursor::top(line.start)),
            Go::LineEnd => Some(Cursor::top(line.end)),
            Go::Start => Some(Cursor::top(0)),
            Go::End => Some(Cursor::top(doc.cells.len())),
        };
        self.place(to.unwrap_or(from), select);
    }

    pub fn place(&mut self, to: Cursor, select: bool) {
        let from = std::mem::replace(&mut self.now.cursor, to);
        self.before_change = None;
        self.typing_word = false;
        self.anchor = if select {
            Some(self.anchor.take().unwrap_or(from))
        } else {
            None
        };
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Cursor::top(0));
        self.now.cursor = Cursor::top(self.now.doc.cells.len());
    }

    pub fn selection(&self) -> Option<(Vec<Step>, Range<usize>)> {
        let (path, mut range) = selected(self.anchor.as_ref()?, &self.now.cursor);
        if range.is_empty() {
            return None;
        }
        let is_script = |at| matches!(self.now.doc.node_at(&path, at), Some(Node::Script { .. }));
        while range.start > 0 && is_script(range.start) {
            range.start -= 1;
        }
        while is_script(range.end) {
            range.end += 1;
        }
        Some((path, range))
    }

    pub fn copy(&self) -> Option<String> {
        let (path, range) = self.selection()?;
        Some(match self.now.doc.row(&path) {
            Some(row) => format!("\\({}\\)", to_latex(&row[range])),
            None => self.now.doc.text_of(range),
        })
    }

    pub fn cut(&mut self) -> Option<String> {
        let copied = self.copy()?;
        self.edit(|e| {
            e.delete_selection();
            e.settle();
        });
        Some(copied)
    }

    fn delete_selection(&mut self) -> bool {
        let Some((path, range)) = self.selection() else {
            return false;
        };
        self.anchor = None;
        self.replace(&path, range.clone(), vec![]);
        self.now.cursor = Cursor {
            path,
            at: range.start,
        };
        true
    }

    pub fn paste(&mut self, text: &str) {
        self.edit(|e| {
            e.delete_selection();
            let mut pasted = Doc::load(&text.replace("\r\n", "\n"));
            let at = e.now.cursor.at;
            if e.now.cursor.path.is_empty() {
                let mut ids = std::collections::BTreeMap::new();
                for cell in &mut pasted.cells {
                    if let Some(id) = &mut cell.math {
                        *id = *ids.entry(*id).or_insert_with(|| e.now.doc.new_id());
                    }
                }
                let end = at + pasted.cells.len();
                e.now.cursor.at = end;
                e.now.doc.cells.splice(at..at, pasted.cells);
                e.join_formulas(end);
                e.join_formulas(at);
            } else {
                let row = if pasted.cells.iter().any(|c| c.math.is_some()) {
                    let nodes = pasted.nodes(0..pasted.cells.len());
                    parse_latex(&to_latex(&nodes)).unwrap_or(nodes)
                } else {
                    parse_typed(&els(text), None).row
                };
                let row: Row = row.into_iter().map(on_one_line).collect();
                let path = e.now.cursor.path.clone();
                e.now.cursor.at += row.len();
                e.replace(&path, at..at, row);
            }
            e.settle();
        });
    }

    fn join_formulas(&mut self, at: usize) {
        let cells = &mut self.now.doc.cells;
        let is_space = |c: &Cell| c.text_char() == Some(' ');
        let Some(left) = cells[..at].iter().rposition(|c| !is_space(c)) else {
            return;
        };
        let Some(right) = cells[at..].iter().position(|c| !is_space(c)) else {
            return;
        };
        let right = at + right;
        let (Some(to), Some(from)) = (cells[left].math, cells[right].math) else {
            return;
        };
        let continues = joins(&cells[left].node) || joins(&cells[right].node);
        if to == from || (right > left + 1 && !continues) {
            return;
        }
        for cell in &mut cells[left + 1..right] {
            cell.math = Some(to);
        }
        for cell in cells[right..]
            .iter_mut()
            .take_while(|c| c.math == Some(from))
        {
            cell.math = Some(to);
        }
    }

    pub fn mark(&mut self, text: &str) {
        let before = self.unmark();
        self.now.cursor.at += self.insert_literally(text);
        self.before_marked = Some(before);
    }

    pub fn unmark(&mut self) -> State {
        if let Some(before) = self.before_marked.take() {
            self.now = before;
        }
        self.now.clone()
    }

    pub fn is_marking(&self) -> bool {
        self.before_marked.is_some()
    }

    fn insert_literally(&mut self, text: &str) -> usize {
        let at = self.now.cursor.at;
        let path = self.now.cursor.path.clone();
        let nodes: Row = text.chars().map(Node::Char).collect();
        let len = nodes.len();
        match self.now.doc.row_mut(&path) {
            Some(row) => drop(row.splice(at..at, nodes)),
            None => {
                let cells = text.chars().map(|c| Cell::text(c, Hold::Free));
                self.now.doc.cells.splice(at..at, cells);
            }
        }
        len
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.type_char(c);
        }
    }

    pub fn type_char(&mut self, c: char) {
        self.unmark();
        let before = self.now.clone();
        self.before_change = None;
        if self.delete_selection() {
            self.settle();
        }
        self.anchor = None;
        self.key(c);
        self.settle();
        let maths = |s: &State| s.doc.cells.iter().filter(|c| c.math.is_some()).count();
        let is_word = c.is_alphanumeric()
            && self.now.cursor.path.is_empty()
            && self.now.cursor.at == before.cursor.at + 1
            && self.now.doc.cells.len() == before.doc.cells.len() + 1
            && maths(&self.now) == maths(&before);
        if !(is_word && self.typing_word) {
            self.remember(before);
        }
        self.typing_word = is_word;
    }

    fn key(&mut self, c: char) {
        if c == '\n' || c == '\r' {
            while let Some(outside) = self.now.cursor.after() {
                self.now.cursor = outside;
            }
            self.insert_text('\n');
        } else if self.now.cursor.path.is_empty() {
            self.key_in_text(c);
        } else {
            self.key_in_formula(c);
        }
    }

    fn insert_text(&mut self, c: char) {
        let at = self.now.cursor.at;
        self.now.doc.cells.insert(at, Cell::text(c, Hold::Free));
        self.now.cursor.at += 1;
    }

    fn is_code(&self, at: usize) -> bool {
        let line = self.now.doc.line_of(at);
        let ticks = self.now.doc.cells[line.start..at]
            .iter()
            .filter(|c| c.text_char() == Some('`'))
            .count();
        ticks % 2 == 1 || self.now.doc.is_code_at(at)
    }

    fn signs(&self, range: Range<usize>, loaded_too: bool) -> Vec<Sign> {
        let sign = |c: &Cell| match (c.text_char(), c.hold) {
            _ if c.is_solid() => Sign::Solid,
            (_, Hold::Chosen) => Sign::Stop,
            (_, Hold::Loaded) if !loaded_too => Sign::Stop,
            (Some(c), _) => Sign::Ch(c),
            (None, _) => char_of(&c.node).map_or(Sign::Solid, Sign::Ch),
        };
        self.now.doc.cells[range].iter().map(sign).collect()
    }

    fn signs_before(&self, at: usize) -> Vec<Sign> {
        let line = self.now.doc.line_of(at);
        self.signs(line.start..at, true)
    }

    fn key_in_text(&mut self, c: char) {
        let at = self.now.cursor.at;
        if self.is_code(at) {
            self.insert_text(c);
            return;
        }
        if matches!(c, '^' | '/') {
            self.group_to_math(at);
        }
        let at = self.now.cursor.at;
        let before = at.checked_sub(1).map(|b| &self.now.doc.cells[b]);
        let after_operand = before.is_some_and(|c| c.math.is_some() && c.node.is_operand());
        match c {
            '^' | '_' if after_operand || self.free_script(c).is_some() => self.script(c),
            '^' => match rules::base_before(&self.signs_before(at)) {
                Some(len) => self.start(c, |e| {
                    e.start_term(at - len..at);
                    e.script('^');
                    e.regrow_new();
                }),
                None => self.insert_text(c),
            },
            '/' if after_operand => self.fraction(),
            '(' | '[' if self.goes_on(c) => self.start(c, |e| e.open(c)),
            '(' if rules::root_before(&self.signs_before(at)) => self.start(c, |e| {
                e.now.doc.cells.drain(at - 4..at);
                e.now.cursor.at = at - 4;
                e.insert_node(Node::Root(vec![]));
                e.now.cursor = e.now.cursor.enter(at - 4, Slot::Root, 0);
                e.regrow_new();
            }),
            ')' | ']' if self.close(c) => {}
            c if c.is_ascii_digit() && self.decimal_goes_on() => self.key(c),
            c => self.plain_key(c),
        }
    }

    fn plain_key(&mut self, c: char) {
        let before = self.now.clone();
        let at = self.now.cursor.at;
        self.insert_text(c);
        let is_index = c.is_alphanumeric()
            && at > 0
            && self.now.doc.cells[at - 1].text_char() == Some('_')
            && self.now.doc.cells[at - 1].hold != Hold::Chosen
            && rules::letter_before(&self.signs_before(at - 1));
        if is_index {
            self.now.doc.cells.drain(at - 1..=at);
            self.now.cursor.at = at - 1;
            self.insert_node(Node::Script {
                sub: Some(vec![Node::Char(c)]),
                sup: None,
            });
            self.now.cursor = self.now.cursor.enter(at - 1, Slot::Sub, 1);
            self.regrow_new();
        } else if !(c == ')' && self.brackets(at)) {
            self.regrow_here();
        }
        self.note_change(before, c);
    }

    fn start(&mut self, c: char, change: impl FnOnce(&mut Self)) {
        let before = self.now.clone();
        change(self);
        self.note_change(before, c);
    }

    fn note_change(&mut self, mut before: State, c: char) {
        let at = before.cursor.at;
        let behind = at.checked_sub(1).and_then(|b| before.doc.cells[b].math);
        before.doc.cells.insert(at, Cell::text(c, Hold::Free));
        before.cursor.at += 1;
        let (old, new) = (&before.doc.cells, &self.now.doc.cells);
        let same =
            |(a, b): &(&Cell, &Cell)| a.node == b.node && a.math.is_some() == b.math.is_some();
        let start = old.iter().zip(new).take_while(same).count();
        let most = old.len().min(new.len()) - start;
        let end = (old.iter().rev().zip(new.iter().rev()).take(most))
            .take_while(same)
            .count();
        let changed = start..(old.len() - end).max(start);
        let is_other = |i: usize| {
            i != at
                && old[i].math.is_none()
                && matches!(old[i].node, Node::Char(c) if c.is_alphanumeric())
        };
        let is_drawn_anew = |i: usize| i == at && behind.is_some();
        let merged = matches!(
            self.now.cursor.at.checked_sub(1).and_then(|b| new.get(b)),
            Some(Cell {
                node: Node::Sym(_),
                ..
            })
        );
        let is_noted = changed.clone().any(is_other)
            || (merged && changed.clone().any(is_drawn_anew) && self.now.cursor.path.is_empty());
        if !is_noted {
            return;
        }
        for (i, cell) in before.doc.cells.iter_mut().enumerate() {
            if changed.contains(&i) && !cell.node.is_space() {
                cell.hold = Hold::Chosen;
                if i == at && merged {
                    cell.math = behind;
                }
            }
        }
        self.before_change = Some(before);
    }

    fn insert_node(&mut self, node: Node) {
        let at = self.now.cursor.at;
        let path = self.now.cursor.path.clone();
        self.replace(&path, at..at, vec![node]);
    }

    fn id_at(&mut self, range: &Range<usize>) -> u32 {
        let cells = &self.now.doc.cells;
        let inside = cells[range.clone()].iter().find_map(|c| c.math);
        let before = range.start.checked_sub(1).and_then(|b| cells[b].math);
        let after = cells.get(range.end).and_then(|c| c.math);
        (inside.or(before).or(after)).unwrap_or_else(|| self.now.doc.new_id())
    }

    fn replace(&mut self, path: &[Step], range: Range<usize>, nodes: Row) -> Row {
        if let Some(row) = self.now.doc.row_mut(path) {
            return row.splice(range, nodes.into_iter().map(shown)).collect();
        }
        if nodes.is_empty() {
            let cells = self.now.doc.cells.drain(range);
            return cells.map(|c| shown(c.node)).collect();
        }
        let id = self.id_at(&range);
        let cells = nodes.into_iter().map(|node| Cell {
            node,
            math: Some(id),
            hold: Hold::Free,
        });
        let old = self.now.doc.cells.splice(range, cells);
        old.map(|c| shown(c.node)).collect()
    }

    fn convert(&mut self, range: Range<usize>, id: u32) {
        let cells = &self.now.doc.cells[range.clone()];
        let els: Vec<El> = cells
            .iter()
            .map(|cell| match (&cell.node, cell.is_solid()) {
                (Node::Char(c), false) => El::Ch(*c),
                (node, _) => El::Node(shown(node.clone())),
            })
            .collect();
        let cursor = &mut self.now.cursor;
        let mark = cursor.top_index();
        let inside = range.start < mark && mark <= range.end && cursor.path.is_empty();
        let apart = inside.then(|| mark - range.start);
        let parsed = parse_typed(&els, apart);
        let len = parsed.row.len();
        let mark = if mark >= range.end {
            mark - range.len() + len
        } else if mark > range.start {
            range.start + parsed.starts.partition_point(|s| s + range.start < mark)
        } else {
            mark
        };
        match cursor.path.first_mut() {
            Some(step) => step.node = mark,
            None => cursor.at = mark,
        }
        let cells = parsed.row.into_iter().map(|node| Cell {
            node,
            math: Some(id),
            hold: Hold::Free,
        });
        self.now.doc.cells.splice(range, cells);
    }

    fn start_term(&mut self, range: Range<usize>) {
        let id = self.id_at(&range);
        let from = range.start;
        self.convert(range, id);
        let last = self.now.cursor.at - 1;
        if last >= from
            && let Node::Frac(_, den) = &self.now.doc.cells[last].node
        {
            self.now.cursor = self.now.cursor.enter(last, Slot::Den, den.len());
        }
    }

    fn group_to_math(&mut self, at: usize) {
        let is_close = at
            .checked_sub(1)
            .is_some_and(|b| matches!(self.now.doc.cells[b].text_char(), Some(')' | ']')));
        if !is_close {
            return;
        }
        if let Some(len) = rules::base_before(&self.signs_before(at)) {
            let range = at - len..at;
            if self.now.doc.cells[range.clone()].iter().any(Cell::is_solid) {
                let id = self.id_at(&range);
                self.convert(range, id);
            }
        }
    }

    fn near(&self, at: usize) -> Near {
        let cells = &self.now.doc.cells;
        let run = self.now.doc.run_of(at);
        let nodes = cells[run.start..=at].iter().map(|c| &c.node);
        let is_operator = !cells[at].node.is_operand() && !cells[at].node.is_space();
        let is_int = |n: &Node| matches!(n, Node::Sym(s) if s.typed == "int");
        Near {
            is_there: true,
            takes_next: is_operator || base_of(nodes.clone()).is_some_and(Node::takes_next),
            integral: nodes.into_iter().any(is_int),
        }
    }

    fn goes_on(&self, c: char) -> bool {
        let at = self.now.cursor.at;
        let cells = &self.now.doc.cells[..at];
        let Some(last) = cells.iter().rposition(|c| c.text_char() != Some(' ')) else {
            return false;
        };
        let cell = &cells[last];
        let is_operator = !cell.node.is_operand() || self.near(last).takes_next;
        cell.math.is_some() && (is_operator || (last + 1 == at && c == '('))
    }

    fn regrow_here(&mut self) {
        let at = self.now.cursor.at;
        self.regrow_between(at, at, New::None);
    }

    fn regrow_new(&mut self) {
        let is_inside = !self.now.cursor.path.is_empty();
        let at = self.now.cursor.top_index() - usize::from(!is_inside);
        let run = self.now.doc.run_of(at);
        let is_solid = |i: &usize| self.now.doc.cells[*i].is_solid();
        let (first, last) = (run.clone().find(is_solid), run.rev().find(is_solid));
        if let (Some(first), Some(last)) = (first, last) {
            self.regrow_between(last + 1, last + 1, New::Left);
            self.regrow_between(first, first, New::Right);
        }
    }

    fn regrow_between(&mut self, from: usize, mut to: usize, new: New) {
        let line = self.now.doc.line_of(from);
        let cells = &self.now.doc.cells;
        let left = (line.start..from).rev().find(|&i| cells[i].is_solid());
        let start = left.map_or(line.start, |i| i + 1);
        let mut at = start;
        while let Some(cell) = self.now.doc.cells.get(at) {
            if cell.text_char() == Some('\n') || (at >= to && cell.is_solid()) {
                break;
            }
            let letters = if cell.is_solid() {
                1
            } else {
                self.turn_to_letters(at)
            };
            to += if at < to { letters - 1 } else { 0 };
            at += letters;
        }
        let right = self.now.doc.cells.get(at).filter(|c| c.is_solid());
        let right_id = right.and_then(|c| c.math);
        let near_left = left.map_or(Near::default(), |i| self.near(i));
        let near_right = Near {
            is_there: right_id.is_some(),
            ..Near::default()
        };
        let [strict, open] = [false, true].map(|loaded_too| {
            let signs = self.signs(start..at, loaded_too);
            rules::grow(&signs, near_left, near_right)
        });
        let growth = match new {
            New::None => strict,
            _ if open.joined => open,
            New::Left => Growth {
                from_right: strict.from_right.min(at - start - open.from_left),
                ..open
            },
            New::Right => Growth {
                from_left: strict.from_left.min(at - start - open.from_right),
                ..open
            },
        };
        let left_id = left.and_then(|i| self.now.doc.cells[i].math);
        if growth.joined
            && let (Some(id), Some(_)) = (left_id, right_id)
        {
            let run = self.now.doc.run_of(at);
            for cell in &mut self.now.doc.cells[at..run.end] {
                cell.math = Some(id);
            }
            self.convert(start..at, id);
            return;
        }
        if let Some(id) = right_id {
            self.convert(at - growth.from_right..at, id);
        }
        if let Some(id) = left_id {
            self.convert(start..start + growth.from_left, id);
        }
    }

    fn turn_to_letters(&mut self, at: usize) -> usize {
        let cell = &mut self.now.doc.cells[at];
        if cell.math.take().is_none() {
            return 1;
        }
        cell.hold = Hold::Free;
        let Node::Sym(sym) = cell.node else {
            return 1;
        };
        let letters = sym.typed.chars().map(|c| Cell::text(c, Hold::Free));
        let more = sym.typed.len() - 1;
        self.now.doc.cells.splice(at..=at, letters);
        let cursor = &mut self.now.cursor;
        let mark = cursor
            .path
            .first_mut()
            .map_or(&mut cursor.at, |s| &mut s.node);
        if *mark > at {
            *mark += more;
        }
        more + 1
    }

    fn brackets(&mut self, close: usize) -> bool {
        let doc = &self.now.doc;
        let line = doc.line_of(close);
        let mut depth = 0;
        let open = (line.start..=close).rev().find(|&i| {
            match doc.cells[i].text_char() {
                Some(')') => depth += 1,
                Some('(') => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        let Some(open) = open.filter(|&i| doc.cells[i].hold != Hold::Chosen) else {
            return false;
        };
        let before = self.now.clone();
        self.regrow_between(open, close + 1, New::None);
        let is_text = |c: &&Cell| c.text_char().is_some();
        let texts = |s: &State| s.doc.cells.iter().filter(is_text).count();
        let is_taken = self.now.doc.cells.get(self.now.cursor.at.wrapping_sub(1));
        if is_taken.is_some_and(|c| matches!(c.node, Node::Fence(_)))
            && texts(&self.now) < texts(&before)
        {
            return true;
        }
        self.now = before;
        let inner = self.signs(open + 1..close, true);
        if inner.contains(&Sign::Solid) || rules::guess(&inner) != Guess::Math {
            return false;
        }
        let ahead = self.signs(line.start..open, true);
        let range = match ahead.last() {
            Some(Sign::Ch('_')) => match rules::base_before(&ahead[..ahead.len() - 1]) {
                Some(len) => open - 1 - len..close + 1,
                None => return false,
            },
            Some(Sign::Ch(c)) if c.is_alphanumeric() || matches!(c, ')' | ']') => {
                match rules::base_before(&ahead) {
                    Some(len) => open - len..close + 1,
                    None => return false,
                }
            }
            Some(Sign::Solid) => open..close + 1,
            Some(Sign::Stop) => return false,
            Some(Sign::Ch(c)) if "\\$#@&%~^._/".contains(*c) => return false,
            _ => {
                self.mark_math(open, close);
                self.regrow_new();
                return true;
            }
        };
        let id = self.id_at(&range);
        self.convert(range, id);
        self.regrow_new();
        true
    }

    fn mark_math(&mut self, open: usize, close: usize) {
        let id = self.now.doc.new_id();
        self.convert(open..close + 1, id);
        let cell = &mut self.now.doc.cells[open];
        if let Node::Fence(fence) = &mut cell.node {
            if matches!(fence.body[..], [Node::Sym(_)]) {
                cell.node = fence.body.remove(0);
                cell.hold = Hold::Chosen;
            } else {
                fence.only_marks_math = true;
            }
        }
    }

    fn decimal_goes_on(&mut self) -> bool {
        let at = self.now.cursor.at;
        let path = self.now.cursor.path.clone();
        let node = |back: usize| {
            at.checked_sub(back)
                .and_then(|i| self.now.doc.node_at(&path, i))
        };
        if node(1) != Some(&Node::Char('.')) {
            return false;
        }
        let Some(before) = node(2) else { return false };
        let Some(&slot) = before.slots().last().filter(|s| s.is_term()) else {
            return false;
        };
        let row = before.slot(slot);
        let ends_in_digit = row
            .and_then(|r| r.last())
            .is_some_and(|n| matches!(n, Node::Char(c) if c.is_ascii_digit()));
        if !ends_in_digit {
            return false;
        }
        let len = row.map_or(0, Vec::len);
        self.replace(&path, at - 1..at, vec![]);
        self.now.cursor.at = at - 1;
        self.now.cursor = self.now.cursor.enter(at - 2, slot, len);
        self.insert_node(Node::Char('.'));
        self.now.cursor.at += 1;
        true
    }

    fn script_base_is_big(&self, path: &[Step], at: usize) -> bool {
        let before: Vec<&Node> = (0..at)
            .filter_map(|i| self.now.doc.node_at(path, i))
            .collect();
        base_of(before.into_iter()).is_some_and(Node::is_big)
    }

    fn free_script(&self, sign: char) -> Option<usize> {
        let cursor = &self.now.cursor;
        let node = |i: usize| self.now.doc.node_at(&cursor.path, i);
        let last = (0..cursor.at)
            .rev()
            .find(|&i| node(i).is_some_and(|n| !n.is_space()))?;
        let Some(Node::Script { sub, sup }) = node(last) else {
            return None;
        };
        let is_free = if sign == '_' { sub } else { sup }.is_none();
        let is_near = last + 1 == cursor.at || self.script_base_is_big(&cursor.path, last);
        (is_free && is_near).then_some(last)
    }

    fn script(&mut self, sign: char) {
        let slot = if sign == '_' { Slot::Sub } else { Slot::Sup };
        let node = if let Some(found) = self.free_script(sign) {
            let path = self.now.cursor.path.clone();
            self.fill_script(&path, found, slot);
            found
        } else {
            let (sub, sup) = if sign == '_' {
                (Some(vec![]), None)
            } else {
                (None, Some(vec![]))
            };
            self.insert_node(Node::Script { sub, sup });
            self.now.cursor.at
        };
        self.now.cursor = self.now.cursor.enter(node, slot, 0);
    }

    fn fill_script(&mut self, path: &[Step], at: usize, slot: Slot) {
        if let Some(Node::Script { sub, sup }) = self.now.doc.node_mut(path, at) {
            let row = if slot == Slot::Sub { sub } else { sup };
            row.get_or_insert_default();
        }
    }

    fn fraction(&mut self) {
        let Cursor { path, at } = self.now.cursor.clone();
        let is_top = path.is_empty();
        let mut from = at;
        while from > 0
            && (!is_top || self.now.doc.cells[from - 1].math.is_some())
            && (self.now.doc.node_at(&path, from - 1)).is_some_and(Node::is_operand)
        {
            from -= 1;
        }
        let num = self.replace(&path, from..at, vec![Node::Frac(vec![], vec![])]);
        let num = without_group(num);
        let slot = if num.is_empty() { Slot::Num } else { Slot::Den };
        if let Some(Node::Frac(place, _)) = self.now.doc.node_mut(&path, from) {
            *place = num;
        }
        self.now.cursor = Cursor { path, at: from }.enter(from, slot, 0);
    }

    fn math_after(&self, path: &[Step], at: usize) -> usize {
        match self.now.doc.row(path) {
            Some(row) => row.len(),
            None => match self.now.doc.cells.get(at) {
                Some(cell) if cell.math.is_some() => self.now.doc.run_of(at).end,
                _ => at,
            },
        }
    }

    fn open(&mut self, c: char) {
        let Cursor { path, at } = self.now.cursor.clone();
        if path.is_empty() {
            let last = self.now.doc.cells[..at]
                .iter()
                .rposition(|c| c.math.is_some());
            if let Some(last) = last {
                let id = self.now.doc.cells[last].math;
                for cell in &mut self.now.doc.cells[last..at] {
                    cell.math = id;
                }
            }
        }
        let end = self.math_after(&path, at);
        let body = self.replace(&path, at..end, vec![Node::Fence(Fence::open(c, vec![]))]);
        if let Some(Node::Fence(fence)) = self.now.doc.node_mut(&path, at) {
            fence.body = body;
        }
        self.now.cursor = self.now.cursor.enter(at, Slot::Fence, 0);
    }

    fn close(&mut self, c: char) -> bool {
        let mut path = self.now.cursor.path.clone();
        let mut at = self.now.cursor.at;
        loop {
            let from = if path.is_empty() {
                let is_math = at
                    .checked_sub(1)
                    .is_some_and(|b| self.now.doc.cells[b].math.is_some());
                if is_math {
                    self.now.doc.run_of(at - 1).start
                } else {
                    at
                }
            } else {
                0
            };
            let is_open = |n: Option<&Node>| matches!(n, Some(Node::Fence(f)) if f.close.is_none());
            let sibling = (from..at)
                .rev()
                .find(|&i| is_open(self.now.doc.node_at(&path, i)));
            if let Some(found) = sibling {
                let more = self.replace(&path, found + 1..at, vec![]);
                if let Some(Node::Fence(fence)) = self.now.doc.node_mut(&path, found) {
                    fence.body.extend(more);
                    fence.close = Some(c);
                }
                self.closed(path, found);
                return true;
            }
            let Some(step) = path.pop() else { return false };
            if step.slot == Slot::Root {
                self.now.cursor = Cursor {
                    path,
                    at: step.node + 1,
                };
                return true;
            }
            if is_open(self.now.doc.node_at(&path, step.node)) {
                let mut rest = vec![];
                if let Some(Node::Fence(fence)) = self.now.doc.node_mut(&path, step.node) {
                    rest = fence.body.split_off(at);
                    fence.close = Some(c);
                }
                if !rest.is_empty() {
                    let after = step.node + 1;
                    self.replace(&path, after..after, rest);
                }
                self.closed(path, step.node);
                return true;
            }
            at = step.node + 1;
        }
    }

    fn closed(&mut self, path: Vec<Step>, at: usize) {
        self.now.cursor = Cursor { path, at: at + 1 };
        let is_alone = self.now.doc.len_of(&self.now.cursor.path) == 1;
        if is_alone && self.now.cursor.slot().is_some_and(Slot::is_term) {
            self.before_change = Some(self.now.clone());
            let path = self.now.cursor.path.clone();
            if let Some(row) = self.now.doc.row_mut(&path) {
                *row = without_group(std::mem::take(row));
            }
            self.leave();
        }
    }

    fn leave(&mut self) {
        if let Some(outside) = self.now.cursor.after() {
            self.now.cursor = outside;
        }
    }

    fn leave_while(&mut self, fits: impl Fn(Slot) -> bool) {
        while self.now.cursor.slot().is_some_and(&fits) {
            self.leave();
        }
    }

    fn key_in_formula(&mut self, c: char) {
        let cursor = self.now.cursor.clone();
        let (path, at) = (&cursor.path, cursor.at);
        let Some(slot) = cursor.slot() else { return };
        if !c.is_alphanumeric() && self.name_to_text(c == '_') {
            self.key(c);
            return;
        }
        let row = self.now.doc.row(path).cloned().unwrap_or_default();
        let is_done = at == row.len() && row.last().is_some_and(Node::is_operand);
        let is_limit = slot.is_script() && {
            let outer = path[..path.len() - 1].to_vec();
            self.script_base_is_big(&outer, path[path.len() - 1].node)
        };
        match c {
            ' ' if slot.is_term() => {
                self.leave_while(Slot::is_term);
                self.key(' ');
            }
            c if slot.is_term() && is_done && LEAVES_TERM.contains(c) => {
                self.leave_while(Slot::is_term);
                self.key(c);
            }
            '=' if slot.is_script() && row.len() > 1 && row.last() == Some(&Node::Char('!')) => {
                self.replace(path, at - 1..at, vec![]);
                self.leave_while(Slot::is_script);
                self.key('!');
                self.key('=');
            }
            '^' | '_' if slot.is_script() && is_done && self.other_script(c, is_limit) => {}
            c if slot.is_script() && is_done && !is_limit && LEAVES_SCRIPT.contains(c) => {
                self.leave_while(Slot::is_script);
                self.key(c);
            }
            '^' | '_' => self.script(c),
            '/' => self.fraction(),
            '(' if at >= 4
                && row[at - 4..at] == "sqrt".chars().map(Node::Char).collect::<Row>() =>
            {
                self.replace(path, at - 4..at, vec![Node::Root(vec![])]);
                self.now.cursor.at = at - 4;
                self.now.cursor = self.now.cursor.enter(at - 4, Slot::Root, 0);
            }
            '(' | '[' => self.open(c),
            ')' | ']' if self.close(c) => {}
            ')' | ']' if self.closes_text(c) => {}
            c if c.is_ascii_digit() && self.decimal_goes_on() => self.key(c),
            c => self.letter_in_formula(if c == '`' { '\'' } else { c }),
        }
    }

    fn other_script(&mut self, sign: char, is_limit: bool) -> bool {
        let mut path = self.now.cursor.path.clone();
        let Some(step) = path.pop() else { return false };
        let slot = if sign == '_' { Slot::Sub } else { Slot::Sup };
        let node = self.now.doc.node_at(&path, step.node);
        let is_taken = node.is_none_or(|n| n.slot(slot).is_some());
        if step.slot == slot || is_taken || (sign == '_' && !is_limit) {
            return false;
        }
        self.fill_script(&path, step.node, slot);
        self.now.cursor = Cursor {
            path,
            at: step.node,
        }
        .enter(step.node, slot, 0);
        true
    }

    fn closes_text(&mut self, c: char) -> bool {
        let Cursor { path, at } = self.now.cursor.clone();
        let mut outer = path.clone();
        let step = outer.pop();
        let is_closed_fence = step.is_some_and(|s| s.slot == Slot::Fence);
        if is_closed_fence && at == self.now.doc.len_of(&path) {
            self.leave();
            return true;
        }
        let cell = self.now.cursor.top_index();
        let line = self.now.doc.line_of(cell);
        let depth = self.now.doc.cells[line.start..cell]
            .iter()
            .fold(0, |depth, c| match c.text_char() {
                Some('(' | '[') => depth + 1,
                Some(')' | ']') if depth > 0 => depth - 1,
                _ => depth,
            });
        if depth == 0 {
            return false;
        }
        self.now.cursor = Cursor::top(cell + 1);
        self.key(c);
        true
    }

    fn letter_in_formula(&mut self, c: char) {
        let mut plain = self.now.clone();
        let Cursor { path, at } = self.now.cursor.clone();
        let Some(row) = self.now.doc.row_mut(&path) else {
            return;
        };
        let rest = row.split_off(at);
        let mut is_changed = false;
        let both = row.last().and_then(char_of).and_then(|b| pair(b, c));
        if c.is_alphabetic() {
            is_changed = push_letter(row, c);
            if let [Node::Sym(sym)] = row[..]
                && !sym.is_operand()
            {
                *row = sym.typed.chars().map(Node::Char).collect();
                is_changed = false;
            }
        } else if let Some(sym) = both {
            row.pop();
            row.push(Node::Sym(sym));
            is_changed = true;
        } else if let (Some(sym), '*') = (typed_sym("*"), c) {
            row.push(Node::Sym(sym));
            is_changed = true;
        } else {
            row.push(Node::Char(c));
        }
        self.now.cursor.at = row.len();
        row.extend(rest);
        if is_changed {
            if let Some(row) = plain.doc.row_mut(&path) {
                row.insert(at, Node::Char(c));
            }
            plain.cursor.at += 1;
            self.before_change = Some(plain);
        } else if c.is_alphanumeric() {
            self.name_to_text(false);
        }
    }

    fn name_to_text(&mut self, goes_on: bool) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let [
            Step {
                node,
                slot: Slot::Sub,
            },
        ] = path[..]
        else {
            return false;
        };
        let cells = &self.now.doc.cells;
        let Some(base) = node.checked_sub(1) else {
            return false;
        };
        let is_only_sign = |i: usize| i == node || !cells[i].is_solid();
        let is_guess = cells[node].hold == Hold::Free
            && matches!(cells[base].node, Node::Char(c) if c.is_alphabetic())
            && matches!(cells[node].node, Node::Script { sup: None, .. })
            && self.now.doc.run_of(node).all(is_only_sign);
        let index = self.now.doc.row(path).cloned().unwrap_or_default();
        if !is_guess || *at != index.len() || !rules::is_name(&letters_of(&index), goes_on) {
            return false;
        }
        self.formula_to_text(base..node + 1, Hold::Free);
        true
    }

    pub fn backspace(&mut self) {
        if let Some(plain) = self.before_change.take() {
            self.edit(|e| {
                e.now = plain;
                e.settle();
            });
            return;
        }
        self.edit(|e| {
            if !e.delete_selection() {
                e.delete_back();
            }
            e.settle();
            if e.now.cursor.path.is_empty() && !e.is_code(e.now.cursor.at) {
                e.regrow_here();
            }
            e.settle();
        });
    }

    pub fn delete(&mut self) {
        let before = self.now.cursor.clone();
        self.edit(|e| {
            if e.delete_selection() {
                e.settle();
                return;
            }
            let Cursor { path, at } = e.now.cursor.clone();
            let next = e.now.doc.node_at(&path, at);
            if matches!(next, Some(Node::Frac(..))) {
                e.take_apart(&path, at);
                e.now.cursor = before;
            } else if let Some(next) = step(&e.now.doc, &e.now.cursor, 1) {
                e.now.cursor = next;
                e.delete_back();
            }
            e.settle();
            if e.now.cursor.path.is_empty() && !e.is_code(e.now.cursor.at) {
                e.regrow_here();
            }
            e.settle();
        });
    }

    fn delete_back(&mut self) {
        let Cursor { path, at } = self.now.cursor.clone();
        let Some(last) = at.checked_sub(1) else {
            self.delete_from_start(path);
            return;
        };
        let Some(node) = self.now.doc.node_at(&path, last).cloned() else {
            return;
        };
        match &node {
            Node::Char(_) | Node::Sym(_) => {
                let from = if path.is_empty() {
                    let before = step(&self.now.doc, &self.now.cursor, -1);
                    before
                        .filter(|c| c.path.is_empty() && c.at < last)
                        .map_or(last, |c| {
                            let is_text = self.now.doc.cells[last].math.is_none();
                            if is_text { c.at } else { last }
                        })
                } else {
                    last
                };
                self.replace(&path, from..at, vec![]);
                self.now.cursor.at = from;
            }
            Node::Raw(code) => {
                let is_whole = path.is_empty() && self.now.doc.run_of(last).len() == 1;
                let cells: Vec<Cell> = if is_whole {
                    code.chars().map(|c| Cell::text(c, Hold::Chosen)).collect()
                } else {
                    vec![]
                };
                if is_whole {
                    self.now.cursor.at = last + cells.len();
                    self.now.doc.cells.splice(last..at, cells);
                } else {
                    self.replace(&path, last..at, vec![]);
                    self.now.cursor.at = last;
                }
            }
            Node::Frac(..) => self.take_apart(&path, last),
            Node::Fence(fence) if !fence.hidden && fence.close.is_some() => {
                let len = fence.body.len();
                if let Some(Node::Fence(fence)) = self.now.doc.node_mut(&path, last) {
                    fence.close = None;
                    fence.only_marks_math = false;
                }
                self.now.cursor = self.now.cursor.enter(last, Slot::Fence, len);
            }
            Node::Script { .. } | Node::Root(_) | Node::Fence(_) => {
                let Some(&slot) = node.slots().last() else {
                    self.replace(&path, last..at, vec![]);
                    self.now.cursor.at = last;
                    return;
                };
                let len = node.slot(slot).map_or(0, Vec::len);
                self.now.cursor = self.now.cursor.enter(last, slot, len);
                self.delete_back();
            }
        }
    }

    fn delete_from_start(&mut self, mut path: Vec<Step>) {
        let Some(step) = path.pop() else { return };
        let Some(node) = self.now.doc.node_at(&path, step.node).cloned() else {
            return;
        };
        let body = node.slot(step.slot).cloned().unwrap_or_default();
        let at = step.node;
        self.now.cursor = Cursor {
            path: path.clone(),
            at,
        };
        match node {
            Node::Frac(num, den) if step.slot == Slot::Num => {
                if num.is_empty() {
                    self.replace(&path, at..at + 1, den);
                }
            }
            Node::Frac(num, _) => {
                self.take_apart(&path, at);
                self.now.cursor.at = at + factor(num).len() + 1;
            }
            Node::Script { sub, sup } => {
                let other = if step.slot == Slot::Sub {
                    sup.map(|sup| (None, Some(sup)))
                } else {
                    sub.map(|sub| (Some(sub), None))
                };
                let script = other.map(|(sub, sup)| Node::Script { sub, sup });
                let after = usize::from(script.is_some() && step.slot == Slot::Sup);
                self.now.cursor.at = at + after;
                let mut nodes: Row = script.into_iter().collect();
                nodes.splice(after..after, body);
                self.replace(&path, at..at + 1, nodes);
            }
            _ => {
                self.replace(&path, at..at + 1, body);
            }
        }
    }

    fn take_apart(&mut self, path: &[Step], at: usize) {
        let Some(Node::Frac(num, den)) = self.now.doc.node_at(path, at).cloned() else {
            return;
        };
        let mut nodes = factor(num);
        let slash = at + nodes.len();
        nodes.push(Node::Char('/'));
        nodes.extend(factor(den));
        let end = at + nodes.len();
        self.replace(path, at..at + 1, nodes);
        if path.is_empty() {
            self.now.doc.cells[slash].hold = Hold::Chosen;
        }
        self.now.cursor = Cursor {
            path: path.to_vec(),
            at: end,
        };
    }

    fn settle(&mut self) {
        for run in self.now.doc.runs().into_iter().rev() {
            if !self.now.doc.cells[run.clone()].iter().any(Cell::is_solid) {
                let mut at = run.start;
                for _ in run {
                    at += self.turn_to_letters(at);
                }
            }
        }
        let code = self.now.doc.code();
        for run in self.now.doc.runs().into_iter().rev() {
            if code
                .iter()
                .any(|span| span.start < run.end && run.start < span.end)
            {
                self.formula_to_text(run, Hold::Free);
            }
        }
        while let Some((range, mut cells)) = self.now.doc.typed_marks() {
            let id = self.now.doc.new_id();
            cells.iter_mut().for_each(|c| c.math = Some(id));
            let less = range.len() - cells.len();
            let top = self.now.cursor.top_index();
            if range.start < top && top < range.end {
                self.now.cursor = Cursor::top(range.start + cells.len());
            } else {
                self.shift_cursor(range.start, -(less as isize));
            }
            self.now.doc.cells.splice(range, cells);
        }
        while let Some((path, at)) = self.open_fence_with_rest() {
            self.take_rest(&path, at);
        }
        while let Some((path, at, end)) = self.open_fence_with_its_end() {
            self.close_at(&path, at, end);
        }
        for run in self.now.doc.runs() {
            for at in run.clone() {
                let hidden = self.is_hidden(&run, at);
                if let Node::Fence(fence) = &mut self.now.doc.cells[at].node {
                    fence.hidden = hidden;
                }
            }
        }
        self.dissolve_marks();
        let is_empty = |c: &Cell| {
            matches!(&c.node, Node::Fence(f) if f.hidden && f.body.is_empty())
                || matches!(
                    &c.node,
                    Node::Script {
                        sub: None,
                        sup: None
                    }
                )
        };
        while let Some(at) = self.now.doc.cells.iter().position(is_empty) {
            self.now.doc.cells.remove(at);
            let top = self.now.cursor.top_index();
            let is_inside = !self.now.cursor.path.is_empty() && top == at;
            if is_inside {
                self.now.cursor = Cursor::top(at);
            } else if top > at {
                self.shift_cursor(at, -1);
            }
        }
    }

    fn open_fences(&self) -> Vec<(Vec<Step>, usize)> {
        let mut out = vec![];
        let mut rows: Vec<Vec<Step>> = vec![vec![]];
        while let Some(path) = rows.pop() {
            for at in 0..self.now.doc.len_of(&path) {
                let Some(node) = self.now.doc.node_at(&path, at) else {
                    continue;
                };
                if matches!(node, Node::Fence(f) if f.close.is_none()) {
                    out.push((path.clone(), at));
                }
                let steps = node.slots().iter().map(|&slot| Step { node: at, slot });
                rows.extend(steps.map(|step| [&path[..], &[step]].concat()));
            }
        }
        out
    }

    fn open_fence_with_rest(&self) -> Option<(Vec<Step>, usize)> {
        let has_rest = |(path, at): &(Vec<Step>, usize)| self.math_after(path, *at) > at + 1;
        self.open_fences().into_iter().find(has_rest)
    }

    fn open_fence_with_its_end(&self) -> Option<(Vec<Step>, usize, usize)> {
        self.open_fences().into_iter().find_map(|(path, at)| {
            let Some(Node::Fence(fence)) = self.now.doc.node_at(&path, at) else {
                return None;
            };
            let is_end = |n: &Node| matches!(n, Node::Char(')' | ']'));
            let end = fence.body.iter().position(is_end)?;
            Some((path, at, end))
        })
    }

    fn close_at(&mut self, path: &[Step], at: usize, end: usize) {
        let Some(Node::Fence(fence)) = self.now.doc.node_mut(path, at) else {
            return;
        };
        let rest = fence.body.split_off(end + 1);
        fence.close = fence.body.pop().as_ref().and_then(char_of);
        let more = rest.len();
        if more > 0 {
            self.replace(path, at + 1..at + 1, rest);
        }
        let depth = path.len();
        let cursor = &mut self.now.cursor;
        if cursor.path.get(..depth) != Some(path) {
            return;
        }
        let is_inside = cursor.path.get(depth).is_some_and(|step| step.node == at);
        let level = if is_inside { depth + 1 } else { depth };
        let index = match cursor.path.get_mut(level) {
            Some(step) => &mut step.node,
            None => &mut cursor.at,
        };
        if is_inside && *index > end {
            *index = at + *index - end;
            cursor.path.remove(depth);
        } else if !is_inside && *index > at {
            *index += more;
        }
    }

    fn take_rest(&mut self, path: &[Step], at: usize) {
        let end = self.math_after(path, at);
        let rest = self.replace(path, at + 1..end, vec![]);
        let Some(Node::Fence(fence)) = self.now.doc.node_mut(path, at) else {
            return;
        };
        let len = fence.body.len();
        fence.body.extend(rest);
        let depth = path.len();
        let cursor = &mut self.now.cursor;
        if cursor.path.get(..depth) != Some(path) {
            return;
        }
        let into = |index: usize| (at < index && index <= end).then(|| len + index - at - 1);
        let step = Step {
            node: at,
            slot: Slot::Fence,
        };
        match cursor.path.get_mut(depth) {
            Some(next) => {
                if let Some(index) = into(next.node).filter(|_| next.node < end) {
                    next.node = index;
                    cursor.path.insert(depth, step);
                } else if depth == 0 && next.node >= end {
                    next.node -= end - at - 1;
                }
            }
            None => {
                if let Some(index) = into(cursor.at) {
                    cursor.at = index;
                    cursor.path.push(step);
                } else if depth == 0 && cursor.at > end {
                    cursor.at -= end - at - 1;
                }
            }
        }
    }

    fn dissolve_marks(&mut self) {
        let is_spent = |c: &Cell| {
            matches!(&c.node, Node::Fence(f)
                if f.hidden && matches!(f.body[..], [Node::Char(_) | Node::Sym(_)]))
        };
        while let Some(at) = self.now.doc.cells.iter().position(is_spent) {
            let cell = &mut self.now.doc.cells[at];
            if let Node::Fence(fence) = &mut cell.node {
                cell.node = fence.body.remove(0);
            }
            let cursor = &mut self.now.cursor;
            if !cursor.path.is_empty() && cursor.top_index() == at {
                *cursor = Cursor::top(at + cursor.at);
            }
            if matches!(self.now.doc.cells[at].node, Node::Sym(_)) {
                self.now.doc.cells[at].hold = Hold::Chosen;
            } else {
                self.now.doc.cells[at].math = None;
            }
        }
    }

    fn shift_cursor(&mut self, from: usize, by: isize) {
        let cursor = &mut self.now.cursor;
        let mark = cursor
            .path
            .first_mut()
            .map_or(&mut cursor.at, |s| &mut s.node);
        if *mark > from {
            *mark = mark.saturating_add_signed(by);
        }
    }

    fn is_hidden(&self, run: &Range<usize>, at: usize) -> bool {
        let cells = &self.now.doc.cells;
        let Node::Fence(fence) = &cells[at].node else {
            return false;
        };
        if !fence.only_marks_math {
            return false;
        }
        let before = (at > run.start).then(|| &cells[at - 1].node);
        let after = (at + 1 < run.end).then(|| &cells[at + 1].node);
        let is_fraction = matches!(fence.body[..], [Node::Frac(..)]);
        let is_factor = before.is_some_and(|n| n.is_operand() && !n.takes_next());
        let is_powered =
            after.is_some_and(|n| matches!(n, Node::Script { .. } | Node::Char('!' | '%')));
        run.len() == 1 || (is_fraction && !is_factor && !is_powered)
    }

    fn formula_to_text(&mut self, run: Range<usize>, hold: Hold) -> usize {
        let top = self.now.cursor.top_index();
        let is_inside = run.start < top || !self.now.cursor.path.is_empty() && run.start == top;
        let len = self.now.doc.make_text(run.clone(), hold);
        if is_inside && top <= run.end {
            self.now.cursor = Cursor::top(run.start + len);
        } else {
            self.shift_cursor(run.start, len as isize - run.len() as isize);
        }
        len
    }

    pub fn toggle(&mut self) {
        self.edit(|e| {
            let top = e.now.cursor.top_index();
            let is_nested = !e.now.cursor.path.is_empty();
            let mut range = match e.selection() {
                Some((path, range)) if path.is_empty() => range,
                Some((path, _)) => path[0].node..path[0].node + 1,
                None if is_nested => top..top + 1,
                None => match e.phrase(top) {
                    Some(range) => range,
                    None => return,
                },
            };
            let cells = &e.now.doc.cells;
            while range.len() > 1 && cells[range.start].text_char() == Some(' ') {
                range.start += 1;
            }
            while range.len() > 1 && cells[range.end - 1].text_char() == Some(' ') {
                range.end -= 1;
            }
            e.toggle_range(range);
            e.settle();
        });
    }

    fn phrase(&self, at: usize) -> Option<Range<usize>> {
        let cells = &self.now.doc.cells;
        let is_math = |i: usize| cells.get(i).is_some_and(|c| c.math.is_some());
        if let Some(i) = [at.wrapping_sub(1), at].into_iter().find(|&i| is_math(i)) {
            return Some(self.now.doc.run_of(i));
        }
        if let Some(chosen) = self.chosen_text(at) {
            return Some(chosen);
        }
        let line = self.now.doc.line_of(at);
        let sign = |c: &Cell| c.text_char().map_or(Sign::Solid, Sign::Ch);
        let signs: Vec<Sign> = cells[line.clone()].iter().map(sign).collect();
        let found = rules::phrase_at(&signs, at - line.start)?;
        let range = found.start + line.start..found.end + line.start;
        let first_math = range.clone().find(|&i| is_math(i));
        first_math.map_or(Some(range), |i| Some(self.now.doc.run_of(i)))
    }

    fn chosen_text(&self, at: usize) -> Option<Range<usize>> {
        let cells = &self.now.doc.cells;
        let char_at = |i: usize| cells.get(i).and_then(Cell::text_char);
        let is_chosen =
            |i: usize| char_at(i).is_some_and(|c| c != '\n') && cells[i].hold == Hold::Chosen;
        let is_part = |i: usize| {
            is_chosen(i)
                || (char_at(i) == Some(' ') && i > 0 && is_chosen(i - 1) && is_chosen(i + 1))
        };
        let found = [at.wrapping_sub(1), at]
            .into_iter()
            .find(|&i| is_chosen(i))?;
        let start = (0..found).rev().take_while(|&i| is_part(i)).last();
        let end = (found..cells.len()).take_while(|&i| is_part(i)).last();
        let is_word = |i: &usize| char_at(*i).is_some_and(|c| !c.is_whitespace());
        let end = end.map_or(found + 1, |i| i + 1);
        let more = (end..cells.len()).take_while(is_word).count();
        Some(start.unwrap_or(found)..end + more)
    }

    fn toggle_range(&mut self, mut range: Range<usize>) {
        let doc = &self.now.doc;
        let has_math = doc.cells[range.clone()].iter().any(|c| c.math.is_some());
        if has_math {
            for run in doc.runs().into_iter().rev() {
                if run.start < range.end && range.start < run.end {
                    self.formula_to_text(run, Hold::Chosen);
                }
            }
            return;
        }
        if doc
            .code()
            .iter()
            .any(|s| s.start < range.end && range.start < s.end)
        {
            return;
        }
        let has_break = |c: &Cell| c.text_char() == Some('\n');
        if range.is_empty() || doc.cells[range.clone()].iter().any(has_break) {
            return;
        }
        for cell in &mut self.now.doc.cells[range.clone()] {
            cell.hold = Hold::Free;
        }
        if !self.now.cursor.path.is_empty() || self.now.cursor.at < range.end {
            self.now.cursor = Cursor::top(range.end);
        }
        let id = self.now.doc.new_id();
        let len = self.now.doc.cells.len();
        self.convert(range.clone(), id);
        range.end -= len - self.now.doc.cells.len();
        for cell in &mut self.now.doc.cells[range.clone()] {
            cell.hold = Hold::Chosen;
        }
        if range.len() == 1
            && let Node::Fence(fence) = &mut self.now.doc.cells[range.start].node
            && fence.close.is_some()
        {
            fence.only_marks_math = true;
        }
    }

    pub fn unsure(&self) -> Vec<Range<usize>> {
        let doc = &self.now.doc;
        let code = doc.code();
        let mut opened: Vec<usize> = vec![];
        let mut out = vec![];
        for (at, cell) in doc.cells.iter().enumerate() {
            match cell.text_char() {
                Some('\n') => opened.clear(),
                Some('(') => opened.push(at),
                Some(')') => {
                    let Some(open) = opened.pop() else { continue };
                    let is_typed = doc.cells[open..=at].iter().all(|c| c.hold == Hold::Free);
                    let is_code = code.iter().any(|s| s.contains(&open));
                    let inner = open + 1..at;
                    if is_typed
                        && !is_code
                        && rules::guess(&self.signs(inner, true)) == Guess::Unsure
                    {
                        out.push(open..at + 1);
                    }
                }
                _ => {}
            }
        }
        out
    }

    pub fn toggle_at(&mut self, range: Range<usize>) {
        self.now.cursor = Cursor::top(range.end);
        self.toggle();
    }

    pub fn stops(&self) -> Vec<Cursor> {
        let stops = places(&self.now.doc).into_iter().filter(|p| p.is_stop);
        stops.map(|p| p.cursor).collect()
    }
}

fn shown(mut node: Node) -> Node {
    if let Node::Fence(fence) = &mut node {
        fence.hidden = false;
    }
    node
}

fn on_one_line(node: Node) -> Node {
    match node {
        Node::Char('\n' | '\t') => Node::Char(' '),
        Node::Char('`') => Node::Char('\''),
        node => node,
    }
}

fn factor(row: Row) -> Row {
    let is_simple = row
        .iter()
        .all(|n| n.is_operand() && !matches!(n, Node::Frac(..)));
    if is_simple {
        row
    } else {
        vec![Node::Fence(Fence::closed('(', ')', row))]
    }
}

fn joins(node: &Node) -> bool {
    match node {
        Node::Char(c) => is_operator(*c),
        Node::Sym(sym) => matches!(sym.class, Class::Bin | Class::Rel),
        _ => false,
    }
}

fn letters_of(row: &[Node]) -> String {
    let typed = |node: &Node| match node {
        Node::Sym(sym) => sym.typed.into(),
        node => char_of(node).map_or_else(String::new, String::from),
    };
    row.iter().map(typed).collect()
}
