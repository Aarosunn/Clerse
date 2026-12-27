use std::ops::Range;

use super::{Editor, State};
use crate::cursor::{Cursor, Step};

pub(super) struct Composing {
    before: State,
    anchor: Option<Cursor>,
    text: String,
    path: Vec<Step>,
    marked: Range<usize>,
}

impl Editor {
    pub fn mark(&mut self, text: &str, selected: Option<Range<usize>>) {
        self.unmark();
        let (before, anchor) = (self.now.clone(), self.anchor.clone());
        if self.delete_selection() {
            self.settle();
        }
        let Cursor { path, at } = self.now.cursor.clone();
        let len = self.insert_literally(text);
        let selected = selected.unwrap_or(len..len);
        let place = |inside: usize| Cursor {
            path: path.clone(),
            at: at + inside.min(len),
        };
        self.now.cursor = place(selected.end);
        self.anchor = (!selected.is_empty()).then(|| place(selected.start));
        self.composing = Some(Composing {
            before,
            anchor,
            text: text.into(),
            path,
            marked: at..at + len,
        });
    }

    pub fn unmark(&mut self) {
        if let Some(composing) = self.composing.take() {
            self.now = composing.before;
            self.anchor = composing.anchor;
        }
    }

    pub fn commit(&mut self, text: &str) {
        self.unmark();
        if !text.is_empty() {
            self.type_text(text);
        } else if self.selection().is_some() {
            self.backspace();
        }
    }

    pub fn keep_marked(&mut self) -> bool {
        let Some(composing) = &self.composing else {
            return false;
        };
        let text = composing.text.clone();
        self.commit(&text);
        !text.is_empty()
    }

    pub fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    pub fn marked(&self) -> Option<(Vec<Step>, Range<usize>)> {
        let composing = self.composing.as_ref()?;
        let marked = composing.marked.clone();
        (!marked.is_empty()).then(|| (composing.path.clone(), marked))
    }
}
