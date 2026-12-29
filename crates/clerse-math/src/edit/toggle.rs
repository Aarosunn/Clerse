use std::ops::Range;

use super::{Editor, State};
use crate::cursor::Cursor;
use crate::doc::{Cell, FORMULA, Hold, literal_spans, touches};
use crate::node::Node;
use crate::rules::{self, Guess, Sign};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Math,
}

pub(super) struct Switched {
    before: State,
    after: State,
}

pub fn can_be_math(chars: &[char], range: &Range<usize>) -> bool {
    let chosen = &chars[range.clone()];
    let is_blank = chosen.iter().all(|c| c.is_whitespace());
    let has_barrier = chosen.iter().any(|c| matches!(c, '\n' | '`'));
    if is_blank || has_barrier {
        return false;
    }
    let literal = literal_spans(chars);
    !touches(&literal, range) && keeps_literal(chars, range, &literal)
}

fn keeps_literal(chars: &[char], range: &Range<usize>, literal: &[Range<usize>]) -> bool {
    let mut after = chars.to_vec();
    after.splice(range.clone(), [FORMULA]);
    let gone = range.len() - 1;
    let moved = |at: usize| if at < range.end { at } else { at - gone };
    let kept = literal
        .iter()
        .map(|span| moved(span.start)..moved(span.end));
    literal_spans(&after).into_iter().eq(kept)
}

impl Editor {
    pub fn toggle(&mut self) {
        if self.is_composing() {
            return;
        }
        let is_selected = self.selection().is_some();
        let switched = self.switched.take();
        let last = switched.filter(|last| !is_selected && last.after == self.now);
        if let Some(Switched { before, after }) = last {
            self.edit(|e| e.now = before.clone());
            self.switched = Some(Switched {
                before: after,
                after: before,
            });
        } else if let Some(range) = self.range_to_toggle()
            && self.turns_into(&range).is_some()
        {
            self.switch(range, is_selected);
        }
    }

    fn switch(&mut self, range: Range<usize>, is_caret_behind: bool) {
        let before = self.now.clone();
        self.edit(|e| {
            if is_caret_behind {
                e.now.cursor = Cursor::top(range.end);
            }
            e.toggle_range(range);
            e.settle();
        });
        let after = self.now.clone();
        self.switched = Some(Switched { before, after });
    }

    pub fn selection_turns_into(&self) -> Option<Kind> {
        if self.is_composing() {
            return None;
        }
        self.selection()?;
        self.turns_into(&self.range_to_toggle()?)
    }

    fn turns_into(&self, range: &Range<usize>) -> Option<Kind> {
        let doc = &self.now.doc;
        if doc.cells[range.clone()].iter().any(|c| c.math.is_some()) {
            return Some(Kind::Text);
        }
        can_be_math(&doc.chars(), range).then_some(Kind::Math)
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
        if !can_be_math(&doc.chars(), &range) {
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
        let literal = doc.literal();
        let mut opened: Vec<usize> = vec![];
        let mut out = vec![];
        for (at, cell) in doc.cells.iter().enumerate() {
            match cell.text_char() {
                Some('\n') => opened.clear(),
                Some('(') => opened.push(at),
                Some(')') => {
                    let Some(open) = opened.pop() else { continue };
                    let is_typed = doc.cells[open..=at].iter().all(|c| c.hold == Hold::Free);
                    let is_literal = touches(&literal, &(open..at));
                    let inner = open + 1..at;
                    if is_typed
                        && !is_literal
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
        self.switch(range, true);
    }
}
