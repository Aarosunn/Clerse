mod card;
#[cfg(test)]
mod card_tests;
mod keys;
mod rows;
mod selecting;
#[cfg(test)]
mod tests;

pub use card::{CardIs, CardTells, KeptOutput, TerminalCardView};

use clerse_term::{Cursor, EngineError, Focus, KeyEvent, MouseEvent, Place, Taken, Terminal, Text};
use clerse_theme::components::{TerminalCursor, TerminalLine, TerminalRow, TerminalSize};
use rows::{engine_size, row_to_draw, theme_cursor};
use selecting::{Drag, Gap, below_a_still_view, select_between};
use std::{
    fmt,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

pub const CANNOT_SHOW: &str = "Clerse can't show anything new from this terminal.";

const HISTORY_BYTES: usize = 24_000_000;
const BYTES_AT_ONCE: usize = 16 * 1024;

pub struct ShownOutput<'a> {
    pub size: TerminalSize,
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Questions {
    Answer,
    LeaveUnanswered,
}

pub struct CardTerminal {
    engine: Option<Terminal>,
    size: TerminalSize,
    picture: Picture,
    drag: Option<Drag>,
}

#[derive(Default)]
struct Picture {
    rows: Vec<TerminalRow>,
    selected: Vec<Range<u16>>,
    cursor: Option<Cursor>,
    new_lines: Option<u64>,
}

impl CardTerminal {
    pub fn open(start: &[u8], shown: &[ShownOutput], size: TerminalSize) -> Self {
        let first_size = shown.first().map_or(size, |output| output.size);
        let engine = Terminal::new(engine_size(first_size), HISTORY_BYTES);
        let mut card = Self {
            engine: engine.map_err(|e| report(&e)).ok(),
            size: first_size,
            picture: Picture::default(),
            drag: None,
        };
        card.print(start, Questions::LeaveUnanswered);
        for output in shown {
            card.resize(output.size, Questions::LeaveUnanswered);
            card.print(output.bytes, Questions::LeaveUnanswered);
        }
        card.resize(size, Questions::LeaveUnanswered);
        card
    }

    pub fn print(&mut self, printed: &[u8], questions: Questions) -> Vec<u8> {
        self.print_for(Duration::MAX, printed, questions).1
    }

    pub fn print_for(
        &mut self,
        most: Duration,
        printed: &[u8],
        questions: Questions,
    ) -> (usize, Vec<u8>) {
        let view_stands_still = self.drag.is_some();
        let (taken, answers) = self.ask(|engine| {
            if view_stands_still {
                below_a_still_view(engine, |engine| write_for(engine, most, printed))
            } else {
                Ok(write_for(engine, most, printed))
            }
        });
        let line_ends = printed[..taken].iter().filter(|byte| **byte == b'\n');
        self.change(line_ends.count() as u64, |_| Ok(()));
        let taken = if self.engine.is_some() {
            taken
        } else {
            printed.len()
        };
        (taken, questions.answered_with(answers))
    }

    pub fn resize(&mut self, size: TerminalSize, questions: Questions) -> Vec<u8> {
        if size == self.size {
            return vec![];
        }
        self.size = size;
        self.drag = None;
        let answers = self.change(0, |engine| engine.resize(engine_size(size)));
        questions.answered_with(answers)
    }

    pub fn scroll(&mut self, rows: isize) {
        let Some(mut drag) = self.drag.take() else {
            self.change(0, |engine| engine.scroll(rows));
            return;
        };
        let moved = match &mut self.engine {
            Some(engine) => self.picture.scroll_row_by_row(engine, rows),
            None => Ok(0),
        };
        drag.from.row_in_sight -= self.or_stop(moved);
        self.drag = Some(drag);
        self.change(0, |_| Ok(()));
    }

    pub fn scroll_to_end(&mut self) {
        self.change(0, Terminal::scroll_to_end);
    }

    pub fn lines(&self) -> Vec<TerminalLine> {
        let line = |(row, selected): (&TerminalRow, &Range<u16>)| TerminalLine {
            row: row.clone(),
            selected: selected_text_of(row, selected),
        };
        let Picture { rows, selected, .. } = &self.picture;
        rows.iter().zip(selected).map(line).collect()
    }

    pub fn cursor(&self, has_the_keys: bool) -> Option<TerminalCursor> {
        let cursor = self.picture.cursor?;
        Some(theme_cursor(cursor, has_the_keys))
    }

    pub fn new_lines(&self) -> Option<u64> {
        self.picture.new_lines
    }

    pub fn size(&self) -> TerminalSize {
        self.size
    }

    pub fn shows_a_full_screen_program(&mut self) -> bool {
        self.ask(|engine| engine.is_on_alternate_screen())
    }

    pub fn key(&mut self, typed: &KeyEvent) -> Vec<u8> {
        self.ask(|engine| engine.key(typed))
    }

    pub fn text(&mut self, text: &Text) -> Vec<u8> {
        self.ask(|engine| engine.text(text))
    }

    pub fn paste(&mut self, text: &Text) -> Vec<u8> {
        self.ask(|engine| engine.paste(text))
    }

    pub fn focus(&mut self, focus: Focus) -> Vec<u8> {
        self.ask(|engine| engine.focus(focus))
    }

    pub fn mouse(&mut self, event: MouseEvent) -> Vec<u8> {
        self.ask(|engine| engine.mouse(event))
    }

    pub fn wants_mouse(&mut self) -> bool {
        self.ask(|engine| engine.wants_mouse())
    }

    pub fn begin_selecting(&mut self, from: Gap) {
        self.unselect();
        self.drag = Some(Drag {
            from,
            began_at_the_end: self.new_lines().is_none(),
        });
    }

    pub fn is_selecting(&self) -> bool {
        self.drag.is_some()
    }

    pub fn select_to(&mut self, to: Gap) {
        if let Some(from) = self.drag.as_ref().map(|drag| drag.from) {
            let columns = self.size.columns;
            self.change(0, |engine| select_between(engine, from, to, columns));
        }
    }

    pub fn end_selecting(&mut self) {
        let drag = self.drag.take();
        if drag.is_some_and(|drag| drag.began_at_the_end) && !self.has_selection() {
            self.scroll_to_end();
        }
    }

    pub fn select_word(&mut self, at: Place) {
        self.change(0, |engine| engine.select_word(at));
    }

    pub fn select_line(&mut self, at: Place) {
        self.change(0, |engine| engine.select_line(at));
    }

    pub fn unselect(&mut self) {
        self.change(0, |engine| {
            engine.unselect();
            Ok(())
        });
    }

    pub fn has_selection(&mut self) -> bool {
        self.selected_text().is_some()
    }

    pub fn selected_text(&mut self) -> Option<String> {
        self.ask(|engine| engine.selected_text())
    }

    pub fn take(&mut self, most_bytes: usize) -> Option<Taken> {
        self.ask(|engine| engine.take(most_bytes))
    }

    pub fn trouble(&self) -> Option<&'static str> {
        self.engine.is_none().then_some(CANNOT_SHOW)
    }

    fn change<T: Default>(
        &mut self,
        line_ends: u64,
        act: impl FnOnce(&mut Terminal) -> Result<T, EngineError>,
    ) -> T {
        let Some(engine) = &mut self.engine else {
            return T::default();
        };
        let picture = &mut self.picture;
        let done = act(engine).and_then(|done| picture.follow(engine, line_ends).map(|()| done));
        self.or_stop(done)
    }

    fn ask<T: Default>(
        &mut self,
        question: impl FnOnce(&mut Terminal) -> Result<T, EngineError>,
    ) -> T {
        let answer = self.engine.as_mut().map(question);
        answer.map_or_else(T::default, |answer| self.or_stop(answer))
    }

    fn or_stop<T: Default>(&mut self, done: Result<T, EngineError>) -> T {
        done.unwrap_or_else(|e| {
            report(&e);
            self.engine = None;
            T::default()
        })
    }
}

impl Questions {
    fn answered_with(self, answers: Vec<u8>) -> Vec<u8> {
        match self {
            Self::Answer => answers,
            Self::LeaveUnanswered => vec![],
        }
    }
}

impl Picture {
    fn follow(&mut self, engine: &mut Terminal, line_ends: u64) -> Result<(), EngineError> {
        self.look(engine)?;
        self.selected = engine.selected_columns()?;
        self.new_lines = if is_above_the_end(engine)? {
            Some(self.new_lines.map_or(0, |before| before + line_ends))
        } else {
            None
        };
        Ok(())
    }

    fn look(&mut self, engine: &mut Terminal) -> Result<bool, EngineError> {
        let (screen, changed) = engine.look()?;
        self.rows
            .resize_with(screen.rows.len(), || Rc::from(vec![]));
        for nth in changed.iter().copied().map(usize::from) {
            let row = row_to_draw(&screen.rows[nth]);
            if self.rows[nth] != row {
                self.rows[nth] = row;
            }
        }
        self.cursor = screen.cursor;
        Ok(!changed.is_empty())
    }

    fn scroll_row_by_row(
        &mut self,
        engine: &mut Terminal,
        rows: isize,
    ) -> Result<isize, EngineError> {
        for moved in 0..rows.abs() {
            engine.scroll(rows.signum())?;
            if !self.look(engine)? {
                return Ok(moved * rows.signum());
            }
        }
        Ok(rows)
    }
}

fn selected_text_of(row: &TerminalRow, selected: &Range<u16>) -> Range<usize> {
    let (start, end) = (selected.start.into(), selected.end.into());
    let text_ends = row.last().map_or(0, |piece| piece.column + piece.columns);
    let least = if selected.is_empty() { 0 } else { 1 };
    start..text_ends.max(start + least).min(end)
}

fn write_for(engine: &mut Terminal, most: Duration, printed: &[u8]) -> (usize, Vec<u8>) {
    let (begins, mut taken, mut answers) = (Instant::now(), 0, vec![]);
    for slice in printed.chunks(BYTES_AT_ONCE) {
        if taken > 0 && begins.elapsed() >= most {
            break;
        }
        answers.extend(engine.write(slice));
        taken += slice.len();
    }
    (taken, answers)
}

fn is_above_the_end(just_looked_at: &mut Terminal) -> Result<bool, EngineError> {
    just_looked_at.scroll(1)?;
    let (_, moved) = just_looked_at.look()?;
    let is_above = !moved.is_empty();
    if is_above {
        just_looked_at.scroll(-1)?;
        just_looked_at.look()?;
    }
    Ok(is_above)
}

fn report(error: &EngineError) {
    eprintln!("clerse: a terminal cannot be shown any further: {error}");
}

impl fmt::Debug for CardTerminal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CardTerminal")
            .field("size", &self.size)
            .field("new_lines", &self.new_lines())
            .field("trouble", &self.trouble())
            .finish_non_exhaustive()
    }
}
