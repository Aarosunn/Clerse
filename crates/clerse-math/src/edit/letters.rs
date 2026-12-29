use std::ops::Range;

use super::{Editor, State};
use crate::doc::{Cell, Doc};
use crate::node::Node;

impl Editor {
    pub(super) fn is_behind_letters(&self) -> bool {
        self.now.cursor.path.is_empty() || self.is_at_every_end()
    }

    pub(super) fn add_letter(&mut self, before: &State, key: char) {
        for run in self.runs_beside_cursor() {
            let letters = self.letters_after(before, &run, |typed| typed.push(key));
            if let Some(letters) = letters {
                self.now.doc.keep_letters(&run, letters);
            }
        }
    }

    pub(super) fn take_letter(&mut self, before: &State) {
        for run in self.runs_beside_cursor() {
            if self.now.doc.letters_of(&run).is_some() {
                continue;
            }
            let letters = self.letters_after(before, &run, |typed| {
                typed.pop();
            });
            let gives_run = |letters: &String| {
                let mut trial = Self::default();
                trial.type_text(letters);
                is_same(&trial.now.doc.cells, &self.now.doc.cells[run.clone()])
            };
            if let Some(letters) = letters.filter(gives_run) {
                self.now.doc.keep_letters(&run, letters);
            }
        }
    }

    fn runs_beside_cursor(&self) -> Vec<Range<usize>> {
        let doc = &self.now.doc;
        let caret = end_of_cursor(&self.now);
        let line = doc.line_of(caret);
        let is_math = |at: &usize| doc.cells[*at].math.is_some();
        let before = (line.start..caret).rev().find(is_math);
        let after = (caret..line.end).find(is_math);
        let runs = before.into_iter().chain(after);
        runs.map(|at| doc.run_of(at)).collect()
    }

    fn letters_after(
        &self,
        before: &State,
        run: &Range<usize>,
        change: impl Fn(&mut String),
    ) -> Option<String> {
        let (old, new) = (&before.doc, &self.now.doc);
        let cut = end_of_cursor(before);
        let caret = end_of_cursor(&self.now);
        let from = run.start.min(cut).min(caret);
        let to = run.end.max(caret);
        let behind = new.cells.len() - to;
        let old_to = old
            .cells
            .len()
            .checked_sub(behind)
            .filter(|to| cut <= *to)?;
        let mut letters = letters_in(old, from..cut)?;
        change(&mut letters);
        letters.push_str(&letters_in(old, cut..old_to)?);
        let text = |range: Range<usize>| -> Option<String> {
            new.cells[range].iter().map(Cell::text_char).collect()
        };
        let letters = letters.strip_prefix(&text(from..run.start)?)?;
        Some(letters.strip_suffix(&text(run.end..to)?)?.into())
    }
}

fn end_of_cursor(state: &State) -> usize {
    let cursor = &state.cursor;
    cursor.top_index() + usize::from(!cursor.path.is_empty())
}

fn is_same(a: &[Cell], b: &[Cell]) -> bool {
    a.iter().map(|c| &c.node).eq(b.iter().map(|c| &c.node))
}

fn letters_in(doc: &Doc, range: Range<usize>) -> Option<String> {
    let mut out = String::new();
    let mut at = range.start;
    while at < range.end {
        let run = doc.run_of(at);
        let is_whole = run.start == at && run.end <= range.end;
        if doc.cells[at].math.is_some()
            && is_whole
            && let Some(letters) = doc.written(&run)
        {
            out.push_str(letters);
            at = run.end;
            continue;
        }
        match &doc.cells[at].node {
            Node::Char(c) => out.push(*c),
            Node::Sym(sym) => out.push_str(sym.typed),
            _ => return None,
        }
        at += 1;
    }
    Some(out)
}
