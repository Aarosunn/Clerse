use std::ops::Range;

use super::Editor;
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Hold};
use crate::node::{Node, Slot, char_of};
use crate::rules;

impl Editor {
    pub(super) fn words_to_text(&mut self, next: char) {
        let path = &self.now.cursor.path;
        let Some(top) = path.first().map(|step| step.node) else {
            return;
        };
        let cell = &self.now.doc.cells[top];
        if cell.hold != Hold::Free || !self.is_at_every_end() {
            return;
        }
        let level = self.level_with_words(path);
        if level.is_some_and(|level| self.type_again_as_text(level)) {
            self.words_to_text(next);
            return;
        }
        let cell = &self.now.doc.cells[top];
        let is_empty =
            matches!(&cell.node, Node::Fence(f) if f.close.is_none() && f.body.is_empty());
        if is_empty && matches!(next, ')' | ']' | '\n') {
            let is_named = top > 1 && {
                let run = self.now.doc.run_of(top).start..top;
                self.is_guessed_index(top - 1, run)
            };
            let from = if is_named { top - 2 } else { top };
            self.formula_to_text(from..top + 1, Hold::Free);
            self.regrow_here();
        }
    }

    fn first_bracket(path: &[Step]) -> Option<usize> {
        let is_bracket = |step: &Step| matches!(step.slot, Slot::Fence | Slot::Root);
        path.iter().position(is_bracket)
    }

    fn level_with_words(&self, path: &[Step]) -> Option<usize> {
        let fence_at = |level: usize| match self.now.doc.node_at(&path[..level], path[level].node) {
            Some(Node::Fence(fence)) => Some(fence.open),
            _ => None,
        };
        let script = path.iter().position(|step| step.slot.is_script());
        let whole = script
            .map(|script| script + 1)
            .filter(|&level| path.get(level).is_some_and(|step| step.node == 0))
            .and_then(|level| Some((level, fence_at(level)?)));
        let has_words = |level: &usize| {
            let Some(row) = self.now.doc.row(&path[..=*level]) else {
                return false;
            };
            let finds = match whole {
                Some((from, open)) if from <= *level && open == '{' => return false,
                Some((from, _)) if from <= *level => rules::has_phrase,
                _ if path[*level].slot.is_script() => return false,
                _ => rules::has_words,
            };
            finds(row)
        };
        let words = (0..path.len()).rev().find(has_words)?;
        Some(Self::first_bracket(&path[..=words]).unwrap_or(words))
    }

    fn is_at_every_end(&self) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let is_begun = |depth: usize| {
            let node = self.now.doc.node_at(&path[..depth], path[depth].node);
            matches!(node, Some(Node::Frac(_, den)) if den.is_empty())
        };
        let is_last = |depth: usize| {
            (path[depth].slot != Slot::Num || is_begun(depth))
                && (depth == 0 || path[depth].node + 1 == self.now.doc.len_of(&path[..depth]))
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
        let typed = |node: &Node| match node {
            Node::Sym(sym) => Some(sym.typed.into()),
            node => char_of(node).map(String::from),
        };
        let letters: Option<String> = row.iter().map(typed).collect();
        letters.filter(|_| self.is_guessed_index(node, run))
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
