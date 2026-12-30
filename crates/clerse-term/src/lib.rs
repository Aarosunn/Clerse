//! What a shell prints, read by Ghostty's terminal engine.

mod engine;

pub use engine::{EngineError, Size};

pub fn screen_text(_size: Size, _printed: &[u8]) -> Result<String, EngineError> {
    Ok(String::new())
}
