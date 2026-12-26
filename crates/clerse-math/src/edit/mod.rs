use std::ops::Range;

use crate::cursor::{Cursor, Step, places};
use crate::doc::{Cell, Doc, Hold};
use crate::node::{DEEPEST, Node, Row};

mod change;
mod clipboard;
mod delete;
mod formula;
mod grow;
mod keys;
mod moves;
mod pieces;
mod settle;
mod toggle;
mod words;

use change::Change;
pub use keys::may_start;
pub use moves::Go;
use pieces::{Piece, TypedSince};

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
    undo: Vec<Change>,
    redo: Vec<Change>,
    before_change: Option<State>,
    marked: Option<(State, String)>,
    typing_word: bool,
    after_marks: bool,
    pieces: Option<TypedSince>,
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

    pub fn typed(text: &str) -> Self {
        let doc = Doc::typed(text);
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

    fn edit(&mut self, change: impl FnOnce(&mut Self)) {
        self.unmark();
        let before = self.now.clone();
        self.typing_word = false;
        self.after_marks = false;
        self.before_change = None;
        self.pieces = None;
        change(self);
        self.anchor = None;
        self.remember(before);
    }

    fn remember(&mut self, before: State) {
        if (self.now.doc.cells.iter()).any(|c| c.node.depth() > DEEPEST) {
            self.now = before;
            self.rest();
            return;
        }
        if let Some(change) = Change::between(before, &self.now) {
            self.undo.push(change);
            if self.undo.len() > UNDO_STEPS {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn undo(&mut self) -> bool {
        self.unmark();
        let Some(change) = self.undo.pop() else {
            return false;
        };
        change.take_back(&mut self.now);
        self.redo.push(change);
        self.rest();
        true
    }

    pub fn redo(&mut self) -> bool {
        self.unmark();
        let Some(change) = self.redo.pop() else {
            return false;
        };
        change.make_again(&mut self.now);
        self.undo.push(change);
        self.rest();
        true
    }

    fn rest(&mut self) {
        self.anchor = None;
        self.before_change = None;
        self.typing_word = false;
        self.after_marks = false;
        self.pieces = None;
    }

    pub fn mark(&mut self, text: &str) {
        self.unmark();
        let before = self.now.clone();
        self.now.cursor.at += self.insert_literally(text);
        self.marked = Some((before, text.into()));
    }

    pub fn unmark(&mut self) {
        if let Some((before, _)) = self.marked.take() {
            self.now = before;
        }
    }

    pub fn keep_marked(&mut self) -> bool {
        let Some((before, text)) = self.marked.take() else {
            return false;
        };
        self.now = before;
        self.type_text(&text);
        !text.is_empty()
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        let (_, text) = self.marked.as_ref()?;
        let end = self.now.cursor.at;
        Some(end - text.chars().count()..end)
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
        let cells = nodes.into_iter().map(|n| Cell::math(n, id, Hold::Free));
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
    node.show();
    node
}
