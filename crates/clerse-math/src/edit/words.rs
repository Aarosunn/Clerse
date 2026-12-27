use std::ops::Range;

use super::{Editor, State};
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Doc, Hold};
use crate::node::{Node, Slot, char_of};
use crate::rules;

impl Editor {
    pub(super) fn words_below_line_to_text(&mut self) {
        let Cursor { path, .. } = &self.now.cursor;
        let is_in_bracket = !path.iter().all(|step| step.slot.is_term());
        let is_below = self.now.cursor.slot() == Some(Slot::Den);
        if is_in_bracket || !is_below || !self.is_at_every_end() {
            return;
        }
        let is_free = self.now.doc.cells[self.now.cursor.top_index()].hold == Hold::Free;
        let row = self.now.doc.row(path).filter(|row| rules::has_words(row));
        let words = row.filter(|_| is_free).and_then(|row| letters_of(row));
        let Some(words) = words else { return };
        let Some(before) = self.before_line() else {
            return;
        };
        self.now = before;
        self.leave_all();
        for c in std::iter::once('/').chain(words.chars()) {
            self.insert_text(c, Hold::Free);
        }
        self.regrow_here();
    }

    fn before_line(&mut self) -> Option<State> {
        let mut begun = self.now.clone();
        begun.doc.row_mut(&begun.cursor.path)?.clear();
        begun.cursor.at = 0;
        let nodes = |doc: &Doc| doc.nodes(0..doc.cells.len());
        while let Some(before) = self.before_lines.pop() {
            let mut editor = Self {
                now: before.clone(),
                ..Self::default()
            };
            editor.key('/');
            editor.settle();
            let State { doc, cursor } = &editor.now;
            if *cursor == begun.cursor && nodes(doc) == nodes(&begun.doc) {
                return Some(before);
            }
        }
        None
    }

    pub(super) fn empty_bracket_to_text(&mut self) {
        let Some(top) = self.now.cursor.path.first().map(|step| step.node) else {
            return;
        };
        let cell = &self.now.doc.cells[top];
        let is_empty =
            matches!(&cell.node, Node::Fence(f) if f.close.is_none() && f.body.is_empty());
        if cell.hold != Hold::Free || !is_empty {
            return;
        }
        let is_named = top > 1 && {
            let run = self.now.doc.run_of(top).start..top;
            self.is_guessed_index(top - 1, run)
        };
        let from = if is_named { top - 2 } else { top };
        self.formula_to_text(from..top + 1, Hold::Free);
        self.regrow_here();
    }

    pub(super) fn is_at_every_end(&self) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let is_last = |depth: usize| {
            let row = &path[..depth];
            let node = self.now.doc.node_at(row, path[depth].node);
            let is_closed = matches!(node, Some(Node::Fence(fence)) if fence.close.is_some());
            path[depth].slot != Slot::Num
                && !is_closed
                && (depth == 0 || path[depth].node + 1 == self.now.doc.len_of(row))
        };
        *at == self.now.doc.len_of(path) && (0..path.len()).all(is_last)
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

    fn index_at(&self, node: usize) -> Option<String> {
        let run = self.now.doc.run_of(node);
        let Node::Script { sub: Some(row), .. } = &self.now.doc.cells[node].node else {
            return None;
        };
        letters_of(row).filter(|_| self.is_guessed_index(node, run))
    }

    pub(super) fn name_to_text(&mut self, goes_on: bool) -> bool {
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
        let is_name = |index: &String| rules::is_name(index, goes_on);
        let Some(index) = self.index_at(node).filter(is_name) else {
            return false;
        };
        let is_at_end = *at == self.now.doc.len_of(path);
        if is_at_end {
            self.index_to_text(node, &index);
        }
        is_at_end
    }

    fn index_to_text(&mut self, node: usize, index: &str) {
        let Some(base) = char_of(&self.now.doc.cells[node - 1].node) else {
            return;
        };
        let typed = format!("{base}_{index}");
        self.with_cursor(node - 1..node + 1, |doc, range| {
            doc.put_letters(range, &typed, Hold::Free)
        });
    }

    pub(super) fn address_to_text(&mut self) {
        let top = self.now.cursor.top_index();
        let end = if self.now.cursor.path.is_empty() {
            top
        } else {
            top + 1
        };
        let is_blank = |c: &Cell| c.text_char().is_some_and(char::is_whitespace);
        let cells = &self.now.doc.cells[..end];
        let start = cells.iter().rposition(is_blank).map_or(0, |at| at + 1);
        for node in (start..end).rev() {
            if let Some(index) = self.index_at(node) {
                self.index_to_text(node, &index);
            }
        }
    }
}

fn letters_of(row: &[Node]) -> Option<String> {
    let typed = |node: &Node| match node {
        Node::Sym(sym) => Some(sym.typed.into()),
        node => char_of(node).map(String::from),
    };
    row.iter().map(typed).collect()
}
