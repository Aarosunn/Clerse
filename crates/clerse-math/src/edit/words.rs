use std::ops::Range;

use super::{Editor, State, shown};
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Hold};
use crate::node::{Node, Slot, char_of};
use crate::rules;
use crate::typed::{El, els, script, term, to_typed};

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
        let is_bracket = |step: &Step| matches!(step.slot, Slot::Fence | Slot::Root);
        if let Some(depth) = path.iter().position(is_bracket)
            && path[..depth]
                .last()
                .is_none_or(|step| step.slot == Slot::Den)
            && let Some(node) = self.now.doc.node_at(&path[..depth], path[depth].node)
            && rules::has_words(std::slice::from_ref(node))
        {
            let deep = path.len();
            self.type_anew(top, depth);
            if self.now.cursor.path.len() < deep {
                self.words_to_text(next);
            }
            return;
        }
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

    fn is_at_every_end(&self) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let is_last = |depth: usize| {
            path[depth].slot != Slot::Num
                && (depth == 0 || path[depth].node + 1 == self.now.doc.len_of(&path[..depth]))
        };
        *at == self.now.doc.len_of(path) && (0..path.len()).all(is_last)
    }

    fn type_anew(&mut self, top: usize, depth: usize) {
        let run = self.now.doc.run_of(top);
        let is_base = |at: &usize| self.now.doc.cells[*at].node.is_operand();
        let is_script = self.now.cursor.path[0].slot.is_script();
        let base = (run.start..top).rev().take_while(is_base).count();
        let from = if is_script { top - base } else { top };
        let mut ahead = typed_els(&self.now.doc.nodes(from..top));
        ahead.extend(self.typed_down(0..depth));
        ahead.extend(self.typed_row(depth));
        let mut open = self.typed_opening(depth);
        if ahead.last() == Some(&El::Ch('/')) {
            open.insert(0, El::Ch('/'));
            ahead.pop();
        }
        let inside = self.typed_down(depth + 1..self.now.cursor.path.len() + 1);
        let mut fresh = Self::default();
        ahead.into_iter().for_each(|el| fresh.type_el(el));
        fresh.now.cursor = Cursor::top(fresh.now.doc.cells.len());
        for el in open {
            if let El::Ch(c) = el {
                fresh.insert_text(c, Hold::Free);
            }
        }
        inside.into_iter().for_each(|el| fresh.type_el(el));
        let State { mut doc, cursor } = fresh.now;
        self.now.doc.adopt(&mut doc.cells);
        self.now.cursor = cursor;
        match self.now.cursor.path.first_mut() {
            Some(step) => step.node += from,
            None => self.now.cursor.at += from,
        }
        self.now.doc.cells.splice(from..=top, doc.cells);
        self.regrow_at(from);
    }

    fn type_el(&mut self, el: El) {
        match el {
            El::Ch(c) => self.type_char(c),
            El::Node(node) => {
                self.insert_node(node);
                self.now.cursor.at += 1;
                self.settle();
            }
        }
    }

    fn typed_down(&self, levels: Range<usize>) -> Vec<El> {
        let row = |level| [self.typed_row(level), self.typed_opening(level)].concat();
        levels.flat_map(row).collect()
    }

    fn typed_row(&self, level: usize) -> Vec<El> {
        let Cursor { path, at } = &self.now.cursor;
        let row = self.now.doc.row(&path[..level]);
        let end = path.get(level).map_or(*at, |step| step.node);
        row.map_or_else(Vec::new, |row| typed_els(&row[..end]))
    }

    fn typed_opening(&self, level: usize) -> Vec<El> {
        let path = &self.now.cursor.path;
        let node = |step: &Step| self.now.doc.node_at(&path[..level], step.node);
        let opening = |step: &Step| match (node(step)?, step.slot) {
            (Node::Frac(num, _), Slot::Den) => Some(term(num) + "/"),
            (Node::Fence(fence), _) => Some(fence.open.into()),
            (Node::Root(_), _) => Some("sqrt(".into()),
            (Node::Script { sup, .. }, Slot::Sub) => Some(script("^", sup.as_ref()) + "_"),
            (Node::Script { sub, .. }, _) => Some(script("_", sub.as_ref()) + "^"),
            _ => None,
        };
        els(&path.get(level).and_then(opening).unwrap_or_default())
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

fn typed_els(row: &[Node]) -> Vec<El> {
    let parts = row.chunk_by(|a, b| a.can_be_typed() && b.can_be_typed());
    let typed = |part: &[Node]| match part {
        [node] if !node.can_be_typed() => vec![El::Node(shown(node.clone()))],
        part => els(&to_typed(part)),
    };
    parts.flat_map(typed).collect()
}
