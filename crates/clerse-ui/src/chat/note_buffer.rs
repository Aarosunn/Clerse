//! The text, caret, selection and undo history of a note editor. Pure: no gpui, so every
//! editing rule is unit-tested here (`note_editor` draws it and feeds it keys).
//! Offsets are UTF-8 bytes; the caret and the anchor stand between two characters (`text_pos`).

use std::ops::Range;

use super::text_pos::{ceil_boundary, fit, floor_boundary, next_boundary, prev_boundary};

/// Undo steps kept per note.
const HISTORY: usize = 200;

#[derive(Clone, PartialEq, Debug)]
struct Snapshot {
    text: String,
    cursor: usize,
}

/// An IME composition in progress: where its preedit sits in the text, and the text before it
/// began (what undo goes back to once it is committed).
struct Composition {
    /// The preedit's bytes; `None` while the IME shows an empty preedit.
    marked: Option<Range<usize>>,
    before: Snapshot,
}

#[derive(Default)]
pub struct NoteBuffer {
    text: String,
    cursor: usize,
    /// The other end of the selection; equal to `cursor` when nothing is selected.
    anchor: usize,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// Where the last edit left the caret if it was one typed character, so a run of typing is
    /// one undo step.
    typing_end: Option<usize>,
    /// The most characters the text may hold (a field, not a page): insertions are cut to fit.
    limit: Option<usize>,
    composing: Option<Composition>,
}

impl NoteBuffer {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            cursor: text.len(),
            anchor: text.len(),
            ..Self::default()
        }
    }

    /// A buffer of at most `max` characters (`text` is cut to fit).
    pub fn limited(text: &str, max: usize) -> Self {
        Self {
            limit: Some(max),
            ..Self::new(fit(text, max))
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    /// The selected bytes (empty range at the caret when nothing is selected).
    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }
    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }
    /// The uncommitted IME preedit, if one is shown.
    pub fn marked(&self) -> Option<Range<usize>> {
        self.composing.as_ref().and_then(|c| c.marked.clone())
    }

    /// Replace the text from outside (the daemon's copy changed): the caret stays where it was,
    /// clamped, and the undo history is dropped (its snapshots are of other text).
    pub fn reset(&mut self, text: &str) {
        let at = floor_boundary(text, self.cursor);
        *self = Self {
            cursor: at,
            anchor: at,
            limit: self.limit,
            ..Self::new(text)
        };
    }

    /// Put the caret at `to`; `select` keeps the anchor (extends the selection).
    pub fn move_to(&mut self, to: usize, select: bool) {
        self.settle();
        self.cursor = floor_boundary(&self.text, to);
        if !select {
            self.anchor = self.cursor;
        }
        self.typing_end = None;
    }

    pub fn select_all(&mut self) {
        self.settle();
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    /// Left: collapse a selection to its start, else one character back.
    pub fn left(&mut self, select: bool) {
        let to = match (select, self.selection()) {
            (false, r) if !r.is_empty() => r.start,
            _ => prev_boundary(&self.text, self.cursor),
        };
        self.move_to(to, select);
    }
    /// Right: collapse a selection to its end, else one character forward.
    pub fn right(&mut self, select: bool) {
        let to = match (select, self.selection()) {
            (false, r) if !r.is_empty() => r.end,
            _ => next_boundary(&self.text, self.cursor),
        };
        self.move_to(to, select);
    }
    /// Start of the caret's line (after the last newline before it).
    pub fn home(&mut self, select: bool) {
        let to = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1);
        self.move_to(to, select);
    }
    /// End of the caret's line (before the next newline).
    pub fn end(&mut self, select: bool) {
        let to = self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |i| self.cursor + i);
        self.move_to(to, select);
    }

    /// Replace `range` (the selection when `None`) with `text`; the caret goes after it.
    /// One undo step, except that typed characters in a row share one. Mid-composition, the
    /// preedit is kept as typed text and the step goes back to the text before it.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        let composed = self.composing.take().map(|c| c.before);
        let range = range.unwrap_or_else(|| self.selection());
        let text = self.fit(&range, text);
        let typed = text.chars().count() == 1 && text != "\n" && range.is_empty();
        let joins = typed && self.typing_end == Some(range.start);
        match composed {
            Some(before) => self.push_undo(before),
            None if !joins => self.push_undo(self.snapshot()),
            None => self.redo.clear(),
        }
        self.text.replace_range(range.clone(), text);
        self.cursor = ceil_boundary(&self.text, range.start + text.len());
        self.anchor = self.cursor;
        self.typing_end = typed.then_some(self.cursor);
    }

    /// Show uncommitted IME preedit `text` in `range` (the current preedit, else the selection,
    /// when `None`), without an undo step: the first preedit of a composition remembers the text
    /// before it. `sel` is an optional UTF-8 selection range relative to `text`.
    pub fn replace_preedit(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
    ) {
        let range = range
            .or_else(|| self.marked())
            .unwrap_or_else(|| self.selection());
        let text = self.fit(&range, text);
        let before = match self.composing.take() {
            Some(c) => c.before,
            None => self.snapshot(),
        };
        self.text.replace_range(range.clone(), text);
        self.composing = Some(Composition {
            marked: (!text.is_empty()).then(|| range.start..range.start + text.len()),
            before,
        });
        let base = range.start;
        match sel {
            Some(s) => {
                self.anchor = floor_boundary(&self.text, base + s.start.min(text.len()));
                self.cursor = floor_boundary(&self.text, base + s.end.min(text.len()));
            }
            None => {
                self.cursor = ceil_boundary(&self.text, base + text.len());
                self.anchor = self.cursor;
            }
        }
        self.typing_end = None;
    }

    /// The IME commits `text` in `range` (the preedit, else the selection, when `None`): one undo
    /// step back to the text before the composition. Returns whether the text changed (a
    /// cancelled composition commits nothing, and is no step).
    pub fn commit(&mut self, range: Option<Range<usize>>, text: &str) -> bool {
        let range = range
            .or_else(|| self.marked())
            .unwrap_or_else(|| self.selection());
        let Some(c) = self.composing.take() else {
            let was = self.text.clone();
            self.replace(Some(range), text);
            return self.text != was;
        };
        let text = self.fit(&range, text);
        self.text.replace_range(range.clone(), text);
        self.cursor = ceil_boundary(&self.text, range.start + text.len());
        self.anchor = self.cursor;
        self.typing_end = None;
        if self.text == c.before.text {
            return false;
        }
        self.push_undo(c.before);
        true
    }

    /// End a composition, keeping the preedit as typed text (one undo step back to the text
    /// before it). Returns whether that changed the text, which then needs saving.
    pub fn settle(&mut self) -> bool {
        let Some(c) = self.composing.take() else {
            return false;
        };
        if c.before.text == self.text {
            return false;
        }
        self.push_undo(c.before);
        self.typing_end = None;
        true
    }

    /// Backspace: the selection, or the character before the caret. Returns whether anything changed.
    pub fn backspace(&mut self) -> bool {
        let r = self.selection();
        let r = if r.is_empty() {
            prev_boundary(&self.text, r.start)..r.start
        } else {
            r
        };
        if r.is_empty() {
            return self.settle();
        }
        self.replace(Some(r), "");
        true
    }
    /// Delete: the selection, or the character after the caret. Returns whether anything changed.
    pub fn delete(&mut self) -> bool {
        let r = self.selection();
        let r = if r.is_empty() {
            r.start..next_boundary(&self.text, r.start)
        } else {
            r
        };
        if r.is_empty() {
            return self.settle();
        }
        self.replace(Some(r), "");
        true
    }

    /// Undo one step; false when there is none. A composition in progress is dropped first: its
    /// preedit was never saved, so dropping it alone is not a step.
    pub fn undo(&mut self) -> bool {
        self.drop_preedit();
        let Some(s) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.snapshot());
        self.restore(s);
        true
    }
    pub fn redo(&mut self) -> bool {
        self.drop_preedit();
        let Some(s) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.snapshot());
        self.restore(s);
        true
    }

    /// `text` cut to the room the limit leaves once `range` is gone (all of it without a limit).
    fn fit<'a>(&self, range: &Range<usize>, text: &'a str) -> &'a str {
        let Some(max) = self.limit else { return text };
        let kept = self.text.chars().count() - self.text[range.clone()].chars().count();
        let room = max.saturating_sub(kept);
        fit(text, room)
    }

    /// Put back the text from before a composition in progress.
    fn drop_preedit(&mut self) {
        if let Some(c) = self.composing.take() {
            self.restore(c.before);
        }
    }

    /// A new undo step back to `s`; it ends the redo line.
    fn push_undo(&mut self, s: Snapshot) {
        self.undo.push(s);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        }
    }
    fn restore(&mut self, s: Snapshot) {
        self.text = s.text;
        self.cursor = s.cursor;
        self.anchor = s.cursor;
        self.typing_end = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(b: &mut NoteBuffer, s: &str) {
        for c in s.chars() {
            b.replace(None, &c.to_string());
        }
    }

    #[test]
    fn typing_inserts_at_the_caret_and_a_selection_is_replaced() {
        let mut b = NoteBuffer::new("ab");
        b.move_to(1, false);
        typed(&mut b, "XY");
        assert_eq!((b.text(), b.cursor()), ("aXYb", 3));
        b.move_to(1, false);
        b.move_to(3, true);
        assert_eq!(b.selected_text(), "XY");
        b.replace(None, "-");
        assert_eq!((b.text(), b.cursor()), ("a-b", 2));
    }

    #[test]
    fn a_limited_buffer_cuts_what_does_not_fit_and_counts_chars_not_bytes() {
        let mut b = NoteBuffer::limited("ab", 4);
        typed(&mut b, "éé😀");
        assert_eq!(b.text(), "abéé", "typing stops at the limit");
        b.replace(None, "xyz");
        assert_eq!(b.text(), "abéé", "a paste past the limit adds nothing");
        b.move_to(1, false);
        b.move_to(4, true);
        b.replace(None, "1234");
        assert_eq!(b.text(), "a12é", "a selection's room is given back");
        b.reset("hello world");
        b.replace(None, "!");
        assert_eq!(
            b.text(),
            "hello world",
            "a reset keeps the limit (the text itself is the daemon's)"
        );
        assert_eq!(NoteBuffer::limited("abcdef", 3).text(), "abc");
    }

    #[test]
    fn arrows_move_by_char_and_collapse_a_selection_to_its_edge() {
        let mut b = NoteBuffer::new("aé😀");
        b.left(false);
        assert_eq!(b.cursor(), 3, "before the emoji, not inside it");
        b.left(true);
        assert_eq!(b.selected_text(), "é");
        b.left(false);
        assert_eq!(b.cursor(), 1, "collapsed to the start of the selection");
        b.right(true);
        b.right(false);
        assert_eq!(b.cursor(), 3, "collapsed to the end");
    }

    #[test]
    fn a_character_of_several_parts_is_never_cut() {
        for whole in [
            "e\u{301}",
            "👍🏽",
            "🇩🇪",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        ] {
            let end = 1 + whole.len();
            let mut b = NoteBuffer::new(&format!("a{whole}b"));
            b.left(false);
            assert_eq!(b.cursor(), end);
            b.left(true);
            assert_eq!(b.selected_text(), whole);
            b.left(false);
            b.right(false);
            assert_eq!(b.cursor(), end);
            for inside in 2..end {
                b.move_to(inside, false);
                assert_eq!(b.cursor(), 1, "{whole} from {inside}");
            }
            assert!(b.delete());
            assert_eq!(b.text(), "ab", "Delete of {whole}");
            b.undo();
            b.move_to(end, false);
            assert!(b.backspace());
            assert_eq!(b.text(), "ab", "Backspace of {whole}");
            assert_eq!(NoteBuffer::limited(whole, 1).text(), "");
        }
    }

    /// Two halves that come together are one character, and the caret is not inside it.
    #[test]
    fn the_caret_goes_behind_a_character_that_an_edit_makes() {
        let mut b = NoteBuffer::new("🇩x🇪");
        b.move_to(5, false);
        b.backspace();
        assert_eq!((b.text(), b.cursor()), ("🇩🇪", 8));
        let mut b = NoteBuffer::new("🇪");
        b.move_to(0, false);
        b.commit(None, "🇩");
        assert_eq!((b.text(), b.cursor()), ("🇩🇪", 8));
        b.backspace();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn home_and_end_stay_on_the_caret_line() {
        let mut b = NoteBuffer::new("one\ntwo\nthree");
        b.move_to(6, false);
        b.home(false);
        assert_eq!(b.cursor(), 4);
        b.end(true);
        assert_eq!(b.selected_text(), "two");
        b.move_to(0, false);
        b.home(false);
        assert_eq!(b.cursor(), 0);
    }

    #[test]
    fn backspace_and_delete_remove_a_char_or_the_selection() {
        let mut b = NoteBuffer::new("aé😀b");
        b.move_to(7, false);
        b.backspace();
        assert_eq!(b.text(), "aéb", "the whole emoji");
        b.move_to(1, false);
        b.delete();
        assert_eq!(b.text(), "ab");
        b.select_all();
        b.delete();
        assert_eq!((b.text(), b.cursor()), ("", 0));
        b.backspace();
        b.delete();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn undo_takes_back_a_run_of_typing_in_one_step_and_redo_replays_it() {
        let mut b = NoteBuffer::new("");
        typed(&mut b, "abc");
        b.replace(None, "\n");
        typed(&mut b, "de");
        assert!(b.undo());
        assert_eq!(b.text(), "abc\n", "the typing after the newline");
        assert!(b.undo());
        assert_eq!(b.text(), "abc");
        assert!(b.undo());
        assert_eq!((b.text(), b.cursor()), ("", 0));
        assert!(!b.undo());
        assert!(b.redo());
        assert_eq!(b.text(), "abc");
        // A new edit ends the redo line.
        typed(&mut b, "x");
        assert!(!b.redo());
    }

    #[test]
    fn moving_the_caret_starts_a_new_undo_step() {
        let mut b = NoteBuffer::new("");
        typed(&mut b, "ab");
        b.move_to(0, false);
        typed(&mut b, "c");
        assert!(b.undo());
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn a_reset_from_outside_keeps_the_caret_in_range_and_drops_history() {
        let mut b = NoteBuffer::new("hello");
        typed(&mut b, "!");
        b.reset("hé");
        assert_eq!(b.text(), "hé");
        assert_eq!(b.cursor(), 3, "clamped to the end");
        assert!(!b.undo());
        b.move_to(2, false);
        b.reset("h");
        assert_eq!(b.cursor(), 1);
    }

    #[test]
    fn noop_backspace_and_delete_return_false() {
        let mut b = NoteBuffer::new("ab");
        b.move_to(0, false);
        assert!(!b.backspace(), "backspace at offset 0 is a no-op");
        assert!(b.delete(), "delete at offset 0 removes 'a'");
        assert_eq!(b.text(), "b");
        b.move_to(1, false);
        assert!(!b.delete(), "delete at end is a no-op");
        assert!(b.backspace(), "backspace at end removes 'b'");
        assert_eq!(b.text(), "");
        assert!(!b.backspace());
    }

    #[test]
    fn replace_preedit_does_not_push_undo_and_applies_selection() {
        let mut b = NoteBuffer::new("hi");
        b.replace_preedit(None, "かん", Some(0..3));
        assert_eq!(b.text(), "hiかん");
        assert_eq!(b.selection(), 2..5);
        assert!(!b.undo(), "preedit must not push an undo snapshot");
    }

    #[test]
    fn a_composition_is_one_undo_step_back_to_the_text_before_it() {
        let mut b = NoteBuffer::new("hi");
        b.replace_preedit(None, "k", None);
        b.replace_preedit(None, "ka", None);
        assert_eq!(b.marked(), Some(2..4));
        b.commit(None, "か");
        assert_eq!((b.text(), b.marked()), ("hiか", None));
        typed(&mut b, "!");
        assert!(b.undo());
        assert_eq!(b.text(), "hiか", "typing after a commit is its own step");
        assert!(b.undo());
        assert_eq!(b.text(), "hi");

        // Settling keeps the preedit as text; a composition that changed nothing is no step.
        b.replace_preedit(None, "ka", None);
        assert!(b.settle());
        assert_eq!(b.text(), "hika");
        b.replace_preedit(None, "x", None);
        b.replace_preedit(None, "", None);
        assert!(!b.settle());
        assert!(b.undo());
        assert_eq!(b.text(), "hi");

        // Undo mid-composition only drops the unsaved preedit.
        b.replace_preedit(None, "ka", None);
        assert!(!b.undo());
        assert_eq!(b.text(), "hi");
    }

    #[test]
    fn an_ime_commit_is_cut_to_the_limit() {
        let mut b = NoteBuffer::limited("abc", 4);
        b.replace_preedit(None, "x", None);
        b.commit(None, "xyz");
        assert_eq!(b.text(), "abcx");
        // Without a composition too.
        let mut b = NoteBuffer::limited("abc", 4);
        b.commit(None, "xyz");
        assert_eq!(b.text(), "abcx");
    }

    #[test]
    fn a_cancelled_composition_is_no_edit_and_keeps_the_redo_line() {
        let mut b = NoteBuffer::new("hi");
        typed(&mut b, "!");
        assert!(b.undo());
        b.replace_preedit(None, "ka", None);
        assert!(!b.commit(None, ""), "the IME cancelled: nothing changed");
        assert_eq!(b.text(), "hi");
        assert!(b.redo(), "no step was pushed, so redo is still there");
        assert_eq!(b.text(), "hi!");
        assert!(
            b.commit(None, "?"),
            "a commit without a composition is an edit"
        );
    }

    #[test]
    fn an_edit_mid_composition_is_one_undo_step_back_to_before_it() {
        for edit in [
            NoteBuffer::backspace as fn(&mut NoteBuffer) -> bool,
            NoteBuffer::delete,
            |b: &mut NoteBuffer| {
                b.replace(None, "\n");
                true
            },
        ] {
            let mut b = NoteBuffer::new("hi");
            // The preedit goes in the middle, so Delete has a char after it.
            b.move_to(1, false);
            b.replace_preedit(None, "ka", None);
            let before = b.text().to_owned();
            assert!(edit(&mut b), "after {before}");
            assert!(b.undo());
            assert_eq!(b.text(), "hi", "not the raw preedit");
            assert!(!b.undo());
        }
    }
}
