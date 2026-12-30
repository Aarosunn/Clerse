mod engine;

use engine::Terminal;
pub use engine::{EngineError, Size};

pub fn screen_text(size: Size, printed: &[u8]) -> Result<String, EngineError> {
    let mut terminal = Terminal::new(size)?;
    terminal.write(printed);
    terminal.text()
}
