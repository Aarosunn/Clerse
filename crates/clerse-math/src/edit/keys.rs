use super::{Editor, State};
use crate::cursor::Cursor;
use crate::doc::{Cell, Hold};
use crate::node::{Node, Slot};
use crate::rules;

pub fn may_start(text: &str, at: usize, c: char) -> bool {
    matches!(c, '^' | '(' | ')' | '\\')
        || c.is_alphanumeric() && text[..at].ends_with('_')
        || text.contains("\\(")
}

impl Editor {
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.type_char(c);
        }
    }

    pub fn type_char(&mut self, c: char) {
        self.unmark();
        let c = if c == '\r' { '\n' } else { c };
        let before = self.now.clone();
        let is_replaced = self.delete_selection();
        if is_replaced {
            self.settle();
        }
        self.anchor = None;
        let is_added = !is_replaced && self.is_behind_letters();
        self.press(c, is_added.then_some(&before));
        if self.is_too_much(&before) {
            self.now = before;
            self.rest();
            return;
        }
        let maths = |s: &State| s.doc.cells.iter().filter(|c| c.math.is_some()).count();
        let is_word = c.is_alphanumeric()
            && self.now.cursor.path.is_empty()
            && self.now.cursor.at == before.cursor.at + 1
            && self.now.doc.cells.len() == before.doc.cells.len() + 1
            && maths(&self.now) == maths(&before);
        let mut before = before;
        if is_word
            && self.typing_word
            && let Some(change) = self.undo.pop()
        {
            change.take_back(&mut before);
        }
        self.remember(before);
        self.typing_word = is_word;
    }

    fn press(&mut self, c: char, added_to: Option<&State>) {
        self.before_change = None;
        if self.is_after_marks() {
            self.insert_text(c, Hold::Chosen);
        } else {
            if c == '/' {
                self.before_lines.push(self.now.clone());
            }
            self.key(c);
            if self.now.cursor.path.is_empty() {
                self.before_lines.clear();
            }
        }
        if let Some(before) = added_to {
            self.add_letter(before, c);
        }
        self.settle();
        if let Some(before) = added_to {
            self.add_letter(before, c);
        }
    }

    pub(super) fn is_after_marks(&self) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let last = at.checked_sub(1).filter(|_| path.is_empty());
        self.marked_by_hand.is_some()
            && last.is_some_and(|last| self.now.doc.cells[last].math == self.marked_by_hand)
    }

    pub(super) fn key(&mut self, c: char) {
        if !c.is_alphanumeric() {
            self.words_below_line_to_text();
        }
        if matches!(c, ')' | ']' | '\n') {
            self.empty_bracket_to_text();
        }
        if matches!(c, '@' | '#') {
            self.address_to_text();
        }
        if c == '\n' {
            self.leave_all();
            self.insert_text('\n', Hold::Free);
        } else if self.now.cursor.path.is_empty() {
            self.key_in_text(c);
        } else {
            self.key_in_formula(c);
        }
    }

    pub(super) fn insert_text(&mut self, c: char, hold: Hold) {
        let at = self.now.cursor.at;
        self.now.doc.cells.insert(at, Cell::text(c, hold));
        self.now.cursor.at += 1;
    }

    pub(super) fn is_literal(&self, at: usize) -> bool {
        self.now.doc.is_literal_at(at)
    }

    fn key_in_text(&mut self, c: char) {
        let at = self.now.cursor.at;
        if self.is_literal(at) || self.now.doc.is_marked_at(at) {
            self.insert_text(c, Hold::Free);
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
                None => self.insert_text(c, Hold::Free),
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
        self.insert_text(c, Hold::Free);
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

    pub(super) fn start(&mut self, c: char, change: impl FnOnce(&mut Self)) {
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
}
