mod engine;
mod screen;

use engine::Terminal as Engine;
pub use engine::{EngineError, Size};
pub use screen::{Cell, Color, Command, Cursor, CursorShape, Row, Screen, Style, Width};

pub fn screen_text(size: Size, printed: &[u8]) -> Result<String, EngineError> {
    let mut terminal = Engine::without_scrollback(size)?;
    terminal.write(printed);
    terminal.text()
}

#[derive(Default)]
pub struct Terminal(Screen);

impl Terminal {
    pub fn new(size: Size, _history_bytes: usize) -> Result<Self, EngineError> {
        screen_text(size, b"").map(|_| Self::default())
    }

    pub fn write(&mut self, _printed: &[u8]) -> Vec<u8> {
        vec![]
    }

    pub fn resize(&mut self, _size: Size) -> Result<Vec<u8>, EngineError> {
        Ok(vec![])
    }

    pub fn scroll(&mut self, _rows: isize) -> Result<(), EngineError> {
        Ok(())
    }

    pub fn scroll_to_end(&mut self) -> Result<(), EngineError> {
        Ok(())
    }

    pub fn look(&mut self) -> Result<(&Screen, Vec<u16>), EngineError> {
        Ok((&self.0, vec![]))
    }

    pub fn last_command(&self) -> Result<Option<Command>, EngineError> {
        Ok(None)
    }
}
