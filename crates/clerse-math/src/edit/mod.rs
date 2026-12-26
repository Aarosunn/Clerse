use std::ops::Range;

use crate::cursor::{Cursor, Step, places};
use crate::doc::{Cell, Doc, Hold};
use crate::node::{Node, Row};

mod clipboard;
mod delete;
mod formula;
mod grow;
mod keys;
mod moves;
mod settle;
mod toggle;

pub use moves::Go;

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
