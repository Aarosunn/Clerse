use super::{Editor, State, shown};
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Hold};
use crate::latex::to_latex;
use crate::node::{Node, Row, Slot};
use crate::typed::{is_bare_script, is_bare_term, is_powered_fraction, needs_space, to_typed};

impl Editor {
    pub(super) fn type_anew(&mut self, top: usize, depth: usize) {
        let run = self.now.doc.run_of(top);
        let is_base = |at: &usize| self.now.doc.cells[*at].node.is_operand();
        let path = &self.now.cursor.path;
        let base = (run.start..top).rev().take_while(is_base).count();
        let from = if path[0].slot.is_script() {
            top - base
        } else {
            top
        };
        let mut fresh = Self {
            pasted: self.pasted.clone(),
            ..Self::default()
        };
        fresh.retype(&self.now.doc.nodes(from..top));
        for level in 0..depth {
            self.type_level(level, &mut fresh);
        }
        fresh.retype(self.row_ahead(depth));
        let opened = match (self.step_node(depth), path[depth].slot) {
            (Some(Node::Frac(num, _)), _) => {
                fresh.retype_in(num, is_bare_term(num));
                "/".into()
            }
            (Some(Node::Fence(fence)), _) => fence.open.to_string(),
            _ => "sqrt(".into(),
        };
        fresh.script_to_sign();
        fresh.now.cursor = Cursor::top(fresh.now.doc.cells.len());
        for c in opened.chars() {
            fresh.insert_text(c, Hold::Free);
        }
        for level in depth + 1..path.len() {
            self.type_level(level, &mut fresh);
        }
        fresh.retype(self.row_ahead(path.len()));
        fresh.close_as(self.closings(depth));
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

    fn step_node(&self, level: usize) -> Option<&Node> {
        let path = &self.now.cursor.path;
        self.now.doc.node_at(&path[..level], path[level].node)
    }

    fn row_ahead(&self, level: usize) -> &[Node] {
        let Cursor { path, at } = &self.now.cursor;
        let end = path.get(level).map_or(*at, |step| step.node);
        let row = self.now.doc.row(&path[..level]);
        row.map_or(&[], |row| &row[..end])
    }

    fn type_level(&self, level: usize, fresh: &mut Self) {
        fresh.retype(self.row_ahead(level));
        let path = &self.now.cursor.path;
        let slot = path[level].slot;
        let Some(node) = self.step_node(level) else {
            return;
        };
        let is_in_fraction = level > 0 && path[level - 1].slot == Slot::Den;
        let is_in_formula = !fresh.now.cursor.path.is_empty();
        if is_in_formula || is_in_fraction {
            let mut node = node.clone();
            node.slot_mut(slot).map(Row::clear);
            fresh.insert_node(node);
            fresh.now.cursor = fresh.now.cursor.enter(fresh.now.cursor.at, slot, 0);
            return;
        }
        match (node, slot) {
            (Node::Script { sup, .. }, Slot::Sub) => {
                fresh.retype_script('^', sup.as_ref());
                fresh.type_char('_');
            }
            (Node::Script { sub, .. }, _) => {
                fresh.retype_script('_', sub.as_ref());
                fresh.type_char('^');
            }
            (Node::Frac(num, _), _) => {
                fresh.retype_in(num, is_bare_term(num));
                fresh.type_char('/');
            }
            (Node::Fence(fence), _) => fresh.type_char(fence.open),
            _ => fresh.type_text("sqrt("),
        }
    }

    fn closings(&self, depth: usize) -> Vec<Option<char>> {
        let mut open_roots = self.open_roots;
        let levels = (depth..self.now.cursor.path.len()).rev();
        let closing = |level| match self.step_node(level)? {
            Node::Fence(fence) => Some(fence.close),
            Node::Root(_) if open_roots > 0 => {
                open_roots -= 1;
                Some(None)
            }
            Node::Root(_) => Some(Some(')')),
            _ => None,
        };
        levels.filter_map(closing).collect()
    }

    fn close_as(&mut self, closings: Vec<Option<char>>) {
        let path = self.now.cursor.path.clone();
        let is_bracket = |level: &usize| matches!(path[*level].slot, Slot::Fence | Slot::Root);
        let mut levels = (0..path.len()).rev().filter(is_bracket);
        let mut end = self.now.doc.cells.len();
        for close in closings {
            let Some(level) = levels.next() else {
                if let Some(c) = close {
                    self.now.doc.cells.insert(end, Cell::text(c, Hold::Free));
                    end += 1;
                }
                continue;
            };
            let Step { node, .. } = path[level];
            if let Some(Node::Fence(fence)) = self.now.doc.node_mut(&path[..level], node) {
                fence.close = close;
            }
        }
    }

    fn retype(&mut self, row: &[Node]) {
        let mut before = None;
        let mut parts = (row.chunk_by(|a, b| !a.is_structure() && !b.is_structure())).peekable();
        while let Some(part) = parts.next() {
            let next = parts.peek().map(|part| &part[0]);
            if needs_space(before, &part[0], "", "") && self.is_behind_text() {
                self.type_char(' ');
            }
            before = part.last();
            match part {
                [node] if is_powered_fraction(node, next) => self.put_node(node),
                [node] if node.is_structure() => self.retype_node(node),
                part => self.type_text(&to_typed(part)),
            }
        }
    }

    fn retype_in(&mut self, row: &[Node], is_bare: bool) {
        if is_bare || row.is_empty() {
            self.retype(row);
            return;
        }
        self.type_char('(');
        self.retype(row);
        self.type_char(')');
    }

    fn retype_script(&mut self, sign: char, row: Option<&Row>) {
        let Some(row) = row else { return };
        let depth = self.now.cursor.path.len();
        self.type_char(sign);
        let path = self.now.cursor.path.clone();
        if path.last().is_some_and(|step| step.slot.is_script()) {
            self.replace(&path, 0..0, row.clone());
            self.now.cursor.at = row.len();
            self.leave_to(path.len() - 1);
        } else {
            self.retype_in(row, is_bare_script(sign, row));
            self.leave_to(depth);
        }
    }

    fn leave_to(&mut self, depth: usize) {
        self.words_to_text(' ');
        while self.now.cursor.path.len() > depth
            && let Some(outside) = self.now.cursor.after()
        {
            self.now.cursor = outside;
        }
    }

    fn retype_node(&mut self, node: &Node) {
        let before = self.now.clone();
        if !self.pasted.contains(node) && self.retype_by_keys(node) && self.has_retyped(node) {
            return;
        }
        self.now = before;
        self.put_node(node);
    }

    fn put_node(&mut self, node: &Node) {
        self.insert_node(shown(node.clone()));
        self.now.cursor.at += 1;
        self.settle();
    }

    fn retype_by_keys(&mut self, node: &Node) -> bool {
        let depth = self.now.cursor.path.len();
        match node {
            Node::Script { sub, sup } => {
                self.retype_script('_', sub.as_ref());
                self.retype_script('^', sup.as_ref());
            }
            Node::Frac(num, den) => {
                self.retype_in(num, is_bare_term(num));
                self.type_char('/');
                self.retype_in(den, is_bare_term(den));
                self.leave_to(depth);
            }
            Node::Root(body) => {
                self.type_text("sqrt(");
                self.retype(body);
                self.type_char(')');
            }
            Node::Fence(fence) => {
                self.type_char(fence.open);
                self.retype(&fence.body);
                if let Some(close) = fence.close {
                    self.type_char(close);
                }
            }
            Node::Char(_) | Node::Sym(_) | Node::Group(_) | Node::Raw(_) => return false,
        }
        true
    }

    fn is_behind_text(&self) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let before = at
            .checked_sub(1)
            .and_then(|last| self.now.doc.cells.get(last));
        path.is_empty() && before.is_some_and(|cell| cell.text_char().is_some())
    }

    fn has_retyped(&self, node: &Node) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let last = at.checked_sub(1);
        let latex = |node: &Node| to_latex(&[shown(node.clone())]);
        let now = last.and_then(|last| self.now.doc.node_at(path, last));
        let is_same = |now: &Node| latex(now) == latex(node);
        self.is_behind_text() || now.is_some_and(is_same)
    }
}
