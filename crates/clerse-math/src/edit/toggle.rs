use std::ops::Range;

use super::Editor;
use crate::cursor::Cursor;
use crate::doc::{Cell, Hold, touches};
use crate::node::Node;
use crate::rules::{self, Guess, Sign};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Math,
}

impl Editor {
    pub fn toggle(&mut self) {
        self.edit(|e| {
            if let Some(range) = e.range_to_toggle() {
                e.toggle_range(range);
                e.settle();
            }
        });
    }

    pub fn selection_turns_into(&self) -> Option<Kind> {
        self.selection()?;
        let range = self.range_to_toggle()?;
        let doc = &self.now.doc;
        if doc.cells[range.clone()].iter().any(|c| c.math.is_some()) {
            return Some(Kind::Text);
        }
        self.can_be_math(&range).then_some(Kind::Math)
    }

    fn range_to_toggle(&self) -> Option<Range<usize>> {
        let top = self.now.cursor.top_index();
        let is_nested = !self.now.cursor.path.is_empty();
        let mut range = match self.selection() {
            Some((path, range)) if path.is_empty() => range,
            Some((path, _)) => path[0].node..path[0].node + 1,
            None if is_nested => top..top + 1,
            None => self.phrase(top)?,
        };
        let cells = &self.now.doc.cells;
        while range.len() > 1 && cells[range.start].text_char() == Some(' ') {
            range.start += 1;
        }
        while range.len() > 1 && cells[range.end - 1].text_char() == Some(' ') {
            range.end -= 1;
        }
        Some(range)
    }

    fn can_be_math(&self, range: &Range<usize>) -> bool {
        let doc = &self.now.doc;
        let chars = || doc.cells[range.clone()].iter().map(Cell::text_char);
        let is_blank = chars().all(|c| c.is_some_and(char::is_whitespace));
        !is_blank && !chars().any(|c| matches!(c, Some('\n' | '`'))) && !touches(&doc.code(), range)
    }

    fn phrase(&self, at: usize) -> Option<Range<usize>> {
        let cells = &self.now.doc.cells;
        let is_math = |i: usize| cells.get(i).is_some_and(|c| c.math.is_some());
        if let Some(i) = [at.wrapping_sub(1), at].into_iter().find(|&i| is_math(i)) {
            return Some(self.now.doc.run_of(i));
        }
        if let Some(chosen) = self.chosen_text(at) {
            return Some(chosen);
        }
        let line = self.now.doc.line_of(at);
        let sign = |c: &Cell| c.text_char().map_or(Sign::Solid, Sign::Ch);
        let signs: Vec<Sign> = cells[line.clone()].iter().map(sign).collect();
        let found = rules::phrase_at(&signs, at - line.start)?;
        let range = found.start + line.start..found.end + line.start;
        let first_math = range.clone().find(|&i| is_math(i));
        first_math.map_or(Some(range), |i| Some(self.now.doc.run_of(i)))
    }

    fn chosen_text(&self, at: usize) -> Option<Range<usize>> {
        let cells = &self.now.doc.cells;
        let char_at = |i: usize| cells.get(i).and_then(Cell::text_char);
        let is_chosen =
            |i: usize| char_at(i).is_some_and(|c| c != '\n') && cells[i].hold == Hold::Chosen;
        let is_part = |i: usize| {
            is_chosen(i)
                || (char_at(i) == Some(' ') && i > 0 && is_chosen(i - 1) && is_chosen(i + 1))
        };
        let found = [at.wrapping_sub(1), at]
            .into_iter()
            .find(|&i| is_chosen(i))?;
        let start = (0..found).rev().take_while(|&i| is_part(i)).last();
        let end = (found..cells.len()).take_while(|&i| is_part(i)).last();
        let is_word = |i: &usize| char_at(*i).is_some_and(|c| !c.is_whitespace());
        let end = end.map_or(found + 1, |i| i + 1);
        let more = (end..cells.len()).take_while(is_word).count();
        Some(start.unwrap_or(found)..end + more)
    }

    fn toggle_range(&mut self, mut range: Range<usize>) {
        let doc = &self.now.doc;
        let has_math = doc.cells[range.clone()].iter().any(|c| c.math.is_some());
        if has_math {
            for run in doc.runs().into_iter().rev() {
                if run.start < range.end && range.start < run.end {
                    self.formula_to_text(run, Hold::Chosen);
                }
            }
            return;
        }
        if !self.can_be_math(&range) {
            return;
        }
        for cell in &mut self.now.doc.cells[range.clone()] {
            cell.hold = Hold::Free;
        }
        if !self.now.cursor.path.is_empty() || self.now.cursor.at < range.end {
            self.now.cursor = Cursor::top(range.end);
        }
        let id = self.now.doc.new_id();
        let len = self.now.doc.cells.len();
        self.convert(range.clone(), id);
        range.end -= len - self.now.doc.cells.len();
        for cell in &mut self.now.doc.cells[range.clone()] {
            cell.hold = Hold::Chosen;
        }
        if range.len() == 1
            && let Node::Fence(fence) = &mut self.now.doc.cells[range.start].node
            && fence.close.is_some()
            && !matches!(fence.body[..], [] | [Node::Char(_)])
        {
            fence.only_marks_math = true;
        }
    }

    pub fn unsure(&self) -> Vec<Range<usize>> {
        let doc = &self.now.doc;
        let code = doc.code();
        let mut opened: Vec<usize> = vec![];
        let mut out = vec![];
        for (at, cell) in doc.cells.iter().enumerate() {
            match cell.text_char() {
                Some('\n') => opened.clear(),
                Some('(') => opened.push(at),
                Some(')') => {
                    let Some(open) = opened.pop() else { continue };
                    let is_typed = doc.cells[open..=at].iter().all(|c| c.hold == Hold::Free);
                    let is_code = touches(&code, &(open..at));
                    let inner = open + 1..at;
                    if is_typed
                        && !is_code
                        && rules::guess(&self.signs(inner, true)) == Guess::Unsure
                    {
                        out.push(open..at + 1);
                    }
                }
                _ => {}
            }
        }
        out
    }

    pub fn toggle_at(&mut self, range: Range<usize>) {
        if self.keep_marked() && !self.unsure().contains(&range) {
            return;
        }
        self.edit(|e| {
            e.now.cursor = Cursor::top(range.end);
            e.toggle_range(range);
            e.settle();
        });
    }
}
