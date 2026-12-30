use std::ffi::c_int;
use std::fmt;
use std::marker::PhantomData;

#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct EngineError(c_int);

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the terminal engine gave GhosttyResult {}", self.0)
    }
}

impl std::error::Error for EngineError {}

const SUCCESS: c_int = 0;
const OUT_OF_SPACE: c_int = -3;

type OnOneThread = PhantomData<*mut u8>;

#[repr(C)]
struct RawTerminal([u8; 0], OnOneThread);

#[repr(C)]
struct RawFormatter<'t>([u8; 0], OnOneThread, PhantomData<&'t RawTerminal>);

#[repr(C)]
struct RawAllocator([u8; 0], OnOneThread);

#[repr(transparent)]
struct OptionOfSize(c_int);

const SCROLLBACK_MAX_BYTES: OptionOfSize = OptionOfSize(28);

unsafe extern "C" {
    safe fn ghostty_terminal_new(
        allocator: Option<&'static RawAllocator>,
        terminal: &mut Option<&'static mut RawTerminal>,
        columns: u16,
        rows: u16,
    ) -> c_int;
    safe fn ghostty_terminal_free(terminal: Option<&'static mut RawTerminal>);
    safe fn ghostty_terminal_set(
        terminal: Option<&mut RawTerminal>,
        option: OptionOfSize,
        value: &usize,
    ) -> c_int;
    fn ghostty_terminal_vt_write(terminal: Option<&mut RawTerminal>, data: *const u8, len: usize);
    safe fn ghostty_formatter_terminal_new<'t>(
        allocator: Option<&'static RawAllocator>,
        formatter: &mut Option<&'t mut RawFormatter<'t>>,
        terminal: Option<&'t RawTerminal>,
    ) -> c_int;
    fn ghostty_formatter_format_buf(
        formatter: Option<&mut RawFormatter<'_>>,
        buffer: *mut u8,
        len: usize,
        written_or_needed: &mut usize,
    ) -> c_int;
    safe fn ghostty_formatter_free<'t>(formatter: Option<&'t mut RawFormatter<'t>>);
}

fn check(result: c_int) -> Result<(), EngineError> {
    match result {
        SUCCESS => Ok(()),
        error => Err(EngineError(error)),
    }
}

pub(crate) struct Terminal(Option<&'static mut RawTerminal>);

impl Terminal {
    pub(crate) fn without_scrollback(size: Size) -> Result<Self, EngineError> {
        let mut terminal = Self(None);
        let Size { columns, rows } = size;
        check(ghostty_terminal_new(None, &mut terminal.0, columns, rows))?;
        let raw = terminal.0.as_deref_mut();
        check(ghostty_terminal_set(raw, SCROLLBACK_MAX_BYTES, &0))?;
        Ok(terminal)
    }

    pub(crate) fn write(&mut self, printed: &[u8]) {
        let raw = self.0.as_deref_mut();
        // SAFETY: pointer and length are those of one slice, which is only read during the call.
        unsafe { ghostty_terminal_vt_write(raw, printed.as_ptr(), printed.len()) };
    }

    pub(crate) fn text(&self) -> Result<String, EngineError> {
        let mut formatter = None;
        let raw = self.0.as_deref();
        check(ghostty_formatter_terminal_new(None, &mut formatter, raw))?;
        let text = formatted(formatter.as_deref_mut());
        ghostty_formatter_free(formatter);
        text
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        ghostty_terminal_free(self.0.take());
    }
}

fn formatted(mut formatter: Option<&mut RawFormatter<'_>>) -> Result<String, EngineError> {
    let mut text = vec![];
    let needed = match format_into(formatter.as_deref_mut(), &mut text) {
        (OUT_OF_SPACE, needed) => needed,
        (result, _) => return check(result).map(|()| String::new()),
    };
    text.resize(needed, 0);
    let (result, written) = format_into(formatter, &mut text);
    check(result)?;
    Ok(String::from_utf8_lossy(&text[..written]).into_owned())
}

fn format_into(formatter: Option<&mut RawFormatter<'_>>, buffer: &mut [u8]) -> (c_int, usize) {
    let (start, len) = (buffer.as_mut_ptr(), buffer.len());
    let mut written_or_needed = 0;
    // SAFETY: pointer and length are those of one slice, which is only written during the call.
    let result =
        unsafe { ghostty_formatter_format_buf(formatter, start, len, &mut written_or_needed) };
    (result, written_or_needed)
}
