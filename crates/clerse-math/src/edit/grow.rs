use std::ops::Range;

use super::{Editor, State, shown};
use crate::doc::{Cell, Hold};
use crate::node::{Node, Slot, base_of, char_of};
use crate::rules::{self, Growth, Guess, Near, Sign};
use crate::typed::{El, parse_typed};

#[derive(Clone, Copy, PartialEq)]
enum New {
    None,
    Left,
    Right,
}

impl Editor {
    pub(super) fn signs(&self, range: Range<usize>, loaded_too: bool) -> Vec<Sign> {
        let sign = |c: &Cell| match (c.text_char(), c.hold) {
            _ if c.is_solid() => Sign::Solid,
            (_, Hold::Chosen) => Sign::Stop,
            (_, Hold::Loaded) if !loaded_too => Sign::Stop,
            (Some(c), _) => Sign::Ch(c),
            (None, _) => char_of(&c.node).map_or(Sign::Solid, Sign::Ch),
        };
        self.now.doc.cells[range].iter().map(sign).collect()
    }

    pub(super) fn signs_before(&self, at: usize) -> Vec<Sign> {
        let line = self.now.doc.line_of(at);
        self.signs(line.start..at, true)
    }

    pub(super) fn convert(&mut self, range: Range<usize>, id: u32) {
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
        let row = parsed.row.into_iter();
        let cells = row.map(|n| Cell::math(n, id, Hold::Free));
        self.now.doc.cells.splice(range, cells);
    }

    pub(super) fn start_term(&mut self, range: Range<usize>) {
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

    pub(super) fn group_to_math(&mut self, at: usize) {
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

    pub(super) fn goes_on(&self, c: char) -> bool {
        let at = self.now.cursor.at;
        let cells = &self.now.doc.cells[..at];
        let Some(last) = cells.iter().rposition(|c| c.text_char() != Some(' ')) else {
            return false;
        };
        if self.is_ended_behind(last) {
            return false;
        }
        let cell = &cells[last];
        let is_operator = !cell.node.is_operand() || self.near(last).takes_next;
        cell.math.is_some() && (is_operator || (last + 1 == at && c == '('))
    }

    pub(super) fn is_ended_behind(&self, last: usize) -> bool {
        let between = &self.now.doc.cells[last + 1..self.now.cursor.at];
        between.iter().any(|c| c.hold == Hold::Chosen)
    }

    pub(super) fn regrow_here(&mut self) {
        let at = self.now.cursor.at;
        self.regrow_between(at, at, New::None);
    }

    pub(super) fn regrow_new(&mut self) {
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
        if let (Some(left), Some(id), Some(_)) = (left, left_id, right_id)
            && growth.joined
            && !(start == at && self.is_beside_what_came(left, at))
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

    pub(super) fn is_beside_what_came(&self, left: usize, right: usize) -> bool {
        let doc = &self.now.doc;
        [left, right].map(|at| doc.is_as_read(&doc.run_of(at))) != [false, false]
    }

    pub(super) fn turn_to_letters(&mut self, at: usize) -> usize {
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

    pub(super) fn brackets(&mut self, close: usize) -> bool {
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
}
