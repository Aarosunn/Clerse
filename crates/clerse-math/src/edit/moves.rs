use std::ops::Range;

use super::{Editor, Piece};
use crate::cursor::{Cursor, Step, places, selected, step};
use crate::node::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Left,
    Right,
    LineStart,
    LineEnd,
    Start,
    End,
}

impl Editor {
    pub fn go(&mut self, go: Go, select: bool) {
        self.keep_marked();
        let from = self.now.cursor.clone();
        if !select && let Some((path, range)) = self.selection() {
            let at = match go {
                Go::Left => Some(range.start),
                Go::Right => Some(range.end),
                _ => None,
            };
            if let Some(at) = at {
                self.place(Cursor { path, at }, false);
                return;
            }
        }
        let doc = &self.now.doc;
        let line = doc.line_of(from.top_index());
        let to = match go {
            Go::Left => step(doc, &from, -1),
            Go::Right => step(doc, &from, 1),
            Go::LineStart => Some(Cursor::top(line.start)),
            Go::LineEnd => Some(Cursor::top(line.end)),
            Go::Start => Some(Cursor::top(0)),
            Go::End => Some(Cursor::top(doc.cells.len())),
        };
        let pieces = self.pieces.take_if(|_| go == Go::Right && !select);
        self.place(to.unwrap_or(from), select);
        if let Some(mut pieces) = pieces {
            pieces.list.push(Piece::Right);
            self.pieces = Some(pieces);
        }
    }

    pub fn place(&mut self, to: Cursor, select: bool) {
        if self.keep_marked() && places(&self.now.doc).iter().all(|p| p.cursor != to) {
            return;
        }
        let from = std::mem::replace(&mut self.now.cursor, to);
        self.before_change = None;
        self.typing_word = false;
        self.after_marks = false;
        self.pieces = None;
        self.anchor = if select {
            Some(self.anchor.take().unwrap_or(from))
        } else {
            None
        };
    }

    pub fn select_all(&mut self) {
        self.go(Go::Start, false);
        self.go(Go::End, true);
    }

    pub fn selection(&self) -> Option<(Vec<Step>, Range<usize>)> {
        let (path, mut range) = selected(self.anchor.as_ref()?, &self.now.cursor);
        if range.is_empty() {
            return None;
        }
        let is_script = |at| matches!(self.now.doc.node_at(&path, at), Some(Node::Script { .. }));
        let is_joined = |at: usize| {
            let cells = &self.now.doc.cells;
            at > 0 && (!path.is_empty() || cells[at - 1].math == cells[at].math)
        };
        while is_script(range.start) && is_joined(range.start) {
            range.start -= 1;
        }
        while is_script(range.end) && is_joined(range.end) {
            range.end += 1;
        }
        Some((path, range))
    }
}
