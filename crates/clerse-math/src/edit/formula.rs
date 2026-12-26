use std::ops::Range;

use super::{Editor, shown};
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Hold};
use crate::node::{
    Fence, Node, Row, Slot, base_of, char_of, pair, push_letter, typed_sym, without_group,
};
use crate::rules;

const LEAVES_SCRIPT: &str = "+-=<>*~";
const LEAVES_TERM: &str = ".,;:?\"$\\";

impl Editor {
    pub(super) fn decimal_goes_on(&mut self) -> bool {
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

    pub(super) fn free_script(&self, sign: char) -> Option<usize> {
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

    pub(super) fn script(&mut self, sign: char) {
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

    pub(super) fn fraction(&mut self) {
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

    pub(super) fn math_after(&self, path: &[Step], at: usize) -> usize {
        match self.now.doc.row(path) {
            Some(row) => row.len(),
            None => match self.now.doc.cells.get(at) {
                Some(cell) if cell.math.is_some() => self.now.doc.run_of(at).end,
                _ => at,
            },
        }
    }

    pub(super) fn open(&mut self, c: char) {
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

    pub(super) fn close(&mut self, c: char) -> bool {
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

    pub(super) fn closed(&mut self, path: Vec<Step>, at: usize) {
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

    pub(super) fn key_in_formula(&mut self, c: char) {
        let cursor = self.now.cursor.clone();
        let (path, at) = (&cursor.path, cursor.at);
        let Some(slot) = cursor.slot() else { return };
        if !c.is_alphanumeric() && self.name_to_text(c == '_') {
            self.key(c);
            return;
        }
        let Some(row) = self.now.doc.row(path).cloned() else {
            return;
        };
        let is_done = at == row.len() && row.last().is_some_and(Node::is_operand);
        let is_limit = slot.is_script() && {
            let outer = path[..path.len() - 1].to_vec();
            self.script_base_is_big(&outer, path[path.len() - 1].node)
        };
        match c {
            '$' if row.is_empty() && self.script_to_sign() => self.key(c),
            ' ' if slot.is_term() => {
                self.leave_while(Slot::is_term);
                self.key(' ');
            }
            c if slot.is_term() && is_done && LEAVES_TERM.contains(c) => {
                self.leave_while(Slot::is_term);
                self.key(c);
            }
            '=' if slot.is_script()
                && at == row.len()
                && row.len() > 1
                && row.last() == Some(&Node::Char('!')) =>
            {
                self.replace(path, at - 1..at, vec![]);
                self.leave_while(Slot::is_script);
                self.key('!');
                self.key('=');
            }
            '(' if slot == Slot::Sub && is_done && !is_limit => {
                self.leave();
                self.key(c);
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

    fn script_to_sign(&mut self) -> bool {
        let [Step { node, .. }] = self.now.cursor.path[..] else {
            return false;
        };
        let sign = match self.now.doc.cells[node].node {
            Node::Script { sup: None, .. } => '_',
            Node::Script { sub: None, .. } => '^',
            _ => return false,
        };
        self.now.doc.cells.remove(node);
        self.now.cursor = Cursor::top(node);
        self.insert_text(sign, Hold::Free);
        self.regrow_here();
        true
    }

    pub(super) fn words_to_text(&mut self, next: char) {
        let path = &self.now.cursor.path;
        let Some(top) = path.first().map(|step| step.node) else {
            return;
        };
        let cell = &self.now.doc.cells[top];
        let is_open = matches!(&cell.node, Node::Fence(f) if f.close.is_none());
        let is_only_brackets = path.iter().all(|step| step.slot == Slot::Fence);
        let is_at_end = self.now.cursor.at == self.now.doc.len_of(path);
        if cell.hold != Hold::Free || !is_open || !is_only_brackets || !is_at_end {
            return;
        }
        if rules::has_words(std::slice::from_ref(&cell.node)) {
            self.open_bracket(top);
            return;
        }
        let is_empty = matches!(&cell.node, Node::Fence(f) if f.body.is_empty());
        if is_empty && !matches!(next, ' ' | '/') {
            let is_named = top > 1 && {
                let run = self.now.doc.run_of(top).start..top;
                self.is_guessed_index(top - 1, run)
            };
            let from = if is_named { top - 2 } else { top };
            self.formula_to_text(from..top + 1, Hold::Free);
            self.regrow_here();
        }
    }

    fn open_bracket(&mut self, top: usize) {
        let mut cells = vec![];
        let mut rest = vec![self.now.doc.cells[top].node.clone()];
        while let Some(node) = rest.pop() {
            match node {
                Node::Fence(fence) if fence.close.is_none() => {
                    cells.push(Cell::text(fence.open, Hold::Free));
                    rest.extend(fence.body.into_iter().rev());
                }
                Node::Sym(sym) => {
                    cells.extend(sym.typed.chars().map(|c| Cell::text(c, Hold::Free)));
                }
                Node::Char(c) => cells.push(Cell::text(c, Hold::Free)),
                node => cells.push(Cell::math(shown(node), self.now.doc.new_id(), Hold::Free)),
            }
        }
        let is_solid = |at: &usize| cells[*at].is_solid();
        let solid: Vec<usize> = (0..cells.len()).filter(is_solid).collect();
        self.now.cursor = Cursor::top(top + cells.len());
        self.now.doc.cells.splice(top..=top, cells);
        for at in solid.iter().rev().map(|at| top + at + 1) {
            self.regrow_at(at);
        }
        self.regrow_at(top + solid.first().map_or(1, |at| *at));
    }

    fn is_guessed_index(&self, node: usize, mut run: Range<usize>) -> bool {
        let cells = &self.now.doc.cells;
        let is_only_sign = |i: usize| i == node || !cells[i].is_solid();
        node > 0
            && cells[node].hold == Hold::Free
            && matches!(cells[node - 1].node, Node::Char(c) if c.is_alphabetic())
            && matches!(cells[node].node, Node::Script { sup: None, .. })
            && run.all(is_only_sign)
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
        let run = self.now.doc.run_of(node);
        let is_guess = self.is_guessed_index(node, run);
        let Some(index) = self.now.doc.row(path) else {
            return false;
        };
        if !is_guess || *at != index.len() || !rules::is_name(&letters_of(index), goes_on) {
            return false;
        }
        self.formula_to_text(node - 1..node + 1, Hold::Free);
        true
    }
}

fn letters_of(row: &[Node]) -> String {
    let typed = |node: &Node| match node {
        Node::Sym(sym) => sym.typed.into(),
        node => char_of(node).map_or_else(String::new, String::from),
    };
    row.iter().map(typed).collect()
}
