use super::Editor;
use crate::cursor::{Cursor, Step};
use crate::doc::Hold;
use crate::node::{
    Fence, Node, Row, Slot, base_of, char_of, pair, push_letter, spell_lone_operator, typed_sym,
    without_group,
};
use crate::typed::{MATH_SIGNS, ends_term};

pub(super) const ENDS_FORMULA: &str = "`$\n";
const LEAVES_SCRIPT: &str = "+-=<>*~'`";

impl Editor {
    pub(super) fn decimal_goes_on(&mut self) -> bool {
        let at = self.now.cursor.at;
        let path = self.now.cursor.path.clone();
        let node = |back: usize| {
            at.checked_sub(back)
                .and_then(|i| self.now.doc.node_at(&path, i))
        };
        let is_text = path.is_empty()
            && (at.checked_sub(1)).is_some_and(|dot| self.now.doc.cells[dot].hold == Hold::Chosen);
        if is_text || node(1) != Some(&Node::Char('.')) {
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
        let is_ended = cursor.path.is_empty() && self.is_ended_behind(last);
        let is_near =
            last + 1 == cursor.at || (!is_ended && self.script_base_is_big(&cursor.path, last));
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
        if from == at {
            self.insert_node(Node::Char('/'));
            self.now.cursor.at += 1;
            return;
        }
        let num = self.replace(&path, from..at, vec![Node::Frac(vec![], vec![])]);
        let num = without_group(num);
        if let Some(Node::Frac(place, _)) = self.now.doc.node_mut(&path, from) {
            *place = num;
        }
        self.now.cursor = Cursor { path, at: from }.enter(from, Slot::Den, 0);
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
}

#[derive(Clone, Copy)]
pub(super) enum Leave {
    All,
    Term,
    Script,
    One,
    Bracket(char),
}

#[derive(Clone, Copy)]
pub(super) struct SlotEdge {
    pub(super) slot: Slot,
    pub(super) is_empty: bool,
    pub(super) is_done: bool,
    pub(super) is_limit: bool,
    pub(super) has_pairs: bool,
    pub(super) is_at_every_end: bool,
}

impl SlotEdge {
    pub(super) fn leave(&self, c: char) -> Option<Leave> {
        match c {
            '`' if self.slot.is_script() && !self.is_empty => Some(Leave::Script),
            c if ENDS_FORMULA.contains(c)
                && !(self.slot.is_script() && self.is_empty)
                && self.is_at_every_end =>
            {
                Some(Leave::All)
            }
            ' ' if self.slot.is_term() => Some(Leave::Term),
            '|' if self.slot.is_term() && self.is_done && self.has_pairs => Some(Leave::Term),
            c if self.slot.is_term() && self.is_done && ends_term(c) => Some(Leave::Term),
            '(' | '[' if self.slot == Slot::Sub && self.is_done && !self.is_limit => {
                Some(Leave::One)
            }
            c if self.slot.is_script()
                && self.is_done
                && !self.is_limit
                && (LEAVES_SCRIPT.contains(c) || MATH_SIGNS.contains(c)) =>
            {
                Some(Leave::Script)
            }
            _ => None,
        }
    }
}

impl Editor {
    pub(super) fn leave(&mut self) {
        if let Some(outside) = self.now.cursor.after() {
            self.now.cursor = outside;
        }
    }

    pub(super) fn leave_all(&mut self) {
        self.leave_while(|_| true);
    }

    pub(super) fn leave_for(&mut self, leave: Leave) {
        match leave {
            Leave::All => self.leave_all(),
            Leave::Term => self.leave_while(Slot::is_term),
            Leave::Script => self.leave_while(Slot::is_script),
            Leave::One => self.leave(),
            Leave::Bracket(c) => {
                self.close_open_bracket(c);
            }
        }
    }

    pub(super) fn slot_edge(&self, path: &[Step], at: usize) -> Option<SlotEdge> {
        let slot = path.last()?.slot;
        let row = self.now.doc.row(path)?;
        let is_done = at == row.len() && row.last().is_some_and(Node::is_operand);
        let is_limit = slot.is_script() && {
            let outer = &path[..path.len() - 1];
            self.script_base_is_big(outer, path[path.len() - 1].node)
        };
        let bars = row.iter().filter(|n| **n == Node::Char('|')).count();
        Some(SlotEdge {
            slot,
            is_empty: row.is_empty(),
            is_done,
            is_limit,
            has_pairs: bars.is_multiple_of(2),
            is_at_every_end: self.is_at_every_end(),
        })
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
        let Some(edge) = self.slot_edge(path, at) else {
            return;
        };
        let (is_done, is_limit) = (edge.is_done, edge.is_limit);
        match c {
            '$' if row.is_empty() && self.script_to_sign() => self.key(c),
            '{' if slot.is_term() && row.is_empty() => self.open(c),
            '}' if self.close_braces() => {}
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
            c if edge.leave(c).is_some() => {
                if let Some(leave) = edge.leave(c) {
                    self.leave_for(leave);
                }
                self.key(c);
            }
            '^' | '_' if slot.is_script() && is_done && self.other_script(c, is_limit) => {}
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
            ')' | ']' if self.close_open_bracket(c) => {}
            c if c.is_ascii_digit() && self.decimal_goes_on() => self.key(c),
            c => self.letter_in_formula(if c == '`' { '\'' } else { c }),
        }
    }

    fn close_braces(&mut self) -> bool {
        let path = self.now.cursor.path.clone();
        let open = |depth: &usize| {
            let node = self.now.doc.node_at(&path[..*depth], path[*depth].node);
            matches!(node, Some(Node::Fence(fence)) if fence.close.is_none())
        };
        let Some(depth) = (0..path.len()).rev().find(open) else {
            return false;
        };
        let (row, at) = (path[..depth].to_vec(), path[depth].node);
        let is_brace = |n: &Node| matches!(n, Node::Fence(f) if f.open == '{');
        if !self.now.doc.node_at(&row, at).is_some_and(is_brace) {
            return false;
        }
        self.before_change = Some(self.now.clone());
        let old = self.replace(&row, at..at + 1, vec![]);
        let Some(Node::Fence(fence)) = old.into_iter().next() else {
            return false;
        };
        let len = fence.body.len();
        self.replace(&row, at..at, fence.body);
        let at = at + len;
        let is_whole = at == len && at == self.now.doc.len_of(&row);
        self.now.cursor = Cursor { path: row, at };
        if is_whole {
            self.leave();
        }
        true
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

    pub(super) fn has_open_bracket(&self) -> bool {
        let mut trial = Self {
            now: self.now.clone(),
            ..Self::default()
        };
        trial.close_open_bracket(')')
    }

    fn close_open_bracket(&mut self, c: char) -> bool {
        self.close(c) || self.closes_text(c)
    }

    pub(super) fn is_in_closed_fence(&self) -> bool {
        let mut row = self.now.cursor.path.clone();
        let fence = row.pop().and_then(|s| self.now.doc.node_at(&row, s.node));
        matches!(fence, Some(Node::Fence(f)) if f.close.is_some())
    }

    fn closes_text(&mut self, c: char) -> bool {
        let Cursor { path, at } = self.now.cursor.clone();
        if self.is_in_closed_fence() && at == self.now.doc.len_of(&path) {
            self.leave();
            return true;
        }
        let cell = self.now.cursor.top_index();
        let depth = self.now.doc.cells[..cell]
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
            is_changed = push_letter(row, c) && !spell_lone_operator(row);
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

    pub(super) fn script_to_sign(&mut self) -> bool {
        let mut path = self.now.cursor.path.clone();
        let is_empty = self.now.doc.row(&path).is_some_and(Vec::is_empty);
        let Some(Step { node, slot }) = path.pop().filter(|s| is_empty && s.slot.is_script())
        else {
            return false;
        };
        let sign = if slot == Slot::Sub { '_' } else { '^' };
        let is_only = self
            .now
            .doc
            .node_at(&path, node)
            .is_some_and(|n| n.slots().len() == 1);
        if is_only {
            self.replace(&path, node..node + 1, vec![]);
        } else if let Some(Node::Script { sub, sup }) = self.now.doc.node_mut(&path, node) {
            *(if slot == Slot::Sub { sub } else { sup }) = None;
        }
        let is_removed = is_only && path.is_empty();
        let top = self.now.cursor.top_index();
        self.now.cursor = Cursor::top(top + usize::from(!is_removed));
        self.insert_text(sign, Hold::Free);
        self.regrow_here();
        true
    }
}
