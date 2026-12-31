#[cfg(test)]
mod card_tests;
mod rows;
#[cfg(test)]
mod tests;

use clerse_term::{Cursor, EngineError, Terminal};
use clerse_theme::components::{TerminalCursor, TerminalLine, TerminalRow, TerminalSize};
use rows::{engine_size, row_to_draw, theme_cursor};
use std::{fmt, rc::Rc};

pub const CANNOT_SHOW: &str = "Clerse can't show anything new from this terminal.";

const HISTORY_BYTES: usize = 24_000_000;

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
}

#[derive(Default)]
struct Picture {
    rows: Vec<TerminalRow>,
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
        let line_ends = printed.iter().filter(|byte| **byte == b'\n').count();
        let answers = self.change(line_ends as u64, |engine| Ok(engine.write(printed)));
        questions.answered_with(answers)
    }

    pub fn resize(&mut self, size: TerminalSize, questions: Questions) -> Vec<u8> {
        if size == self.size {
            return vec![];
        }
        self.size = size;
        let answers = self.change(0, |engine| engine.resize(engine_size(size)));
        questions.answered_with(answers)
    }

    pub fn scroll(&mut self, rows: isize) {
        self.change(0, |engine| engine.scroll(rows));
    }

    pub fn scroll_to_end(&mut self) {
        self.change(0, Terminal::scroll_to_end);
    }

    pub fn lines(&self) -> Vec<TerminalLine> {
        let line = |row: &TerminalRow| TerminalLine {
            row: row.clone(),
            selected: 0..0,
        };
        self.picture.rows.iter().map(line).collect()
    }

    pub fn cursor(&self, has_the_keys: bool) -> Option<TerminalCursor> {
        let cursor = self.picture.cursor?;
        Some(theme_cursor(cursor, has_the_keys))
    }

    pub fn new_lines(&self) -> Option<u64> {
        self.picture.new_lines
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
        let (screen, changed) = engine.look()?;
        self.rows
            .resize_with(screen.rows.len(), || Rc::from(vec![]));
        for nth in changed.into_iter().map(usize::from) {
            let row = row_to_draw(&screen.rows[nth]);
            if self.rows[nth] != row {
                self.rows[nth] = row;
            }
        }
        self.cursor = screen.cursor;
        self.new_lines = if is_above_the_end(engine)? {
            Some(self.new_lines.map_or(0, |before| before + line_ends))
        } else {
            None
        };
        Ok(())
    }
}

fn is_above_the_end(just_looked_at: &mut Terminal) -> Result<bool, EngineError> {
    just_looked_at.scroll(1)?;
    let (_, moved) = just_looked_at.look()?;
    let is_above = !moved.is_empty();
    if is_above {
        just_looked_at.scroll(-1)?;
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
