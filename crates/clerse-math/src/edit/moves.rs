use std::ops::Range;

use super::Editor;
use crate::cursor::{Cursor, Step, selected, step};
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
        self.place(to.unwrap_or(from), select);
    }

    pub fn place(&mut self, to: Cursor, select: bool) {
        let from = std::mem::replace(&mut self.now.cursor, to);
        self.before_change = None;
        self.typing_word = false;
        self.anchor = if select {
            Some(self.anchor.take().unwrap_or(from))
        } else {
            None
        };
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Cursor::top(0));
        self.now.cursor = Cursor::top(self.now.doc.cells.len());
    }

    pub fn selection(&self) -> Option<(Vec<Step>, Range<usize>)> {
        let (path, mut range) = selected(self.anchor.as_ref()?, &self.now.cursor);
        if range.is_empty() {
            return None;
        }
        let is_script = |at| matches!(self.now.doc.node_at(&path, at), Some(Node::Script { .. }));
        while range.start > 0 && is_script(range.start) {
            range.start -= 1;
        }
        while is_script(range.end) {
            range.end += 1;
        }
        Some((path, range))
    }
}
