use std::ffi::{c_int, c_void};
use std::fmt;
use std::marker::PhantomData;
use std::ptr;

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
struct CountOfCells(c_int);

const COLUMNS: CountOfCells = CountOfCells(1);
const ROWS: CountOfCells = CountOfCells(2);

#[repr(C)]
struct Point {
    counted_from: c_int,
    at: PointValue,
}

const TOP_LEFT_OF_SCREEN: c_int = 0;

#[repr(C)]
union PointValue {
    cell: Cell,
    _padding: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Cell {
    column: u16,
    row: u32,
}

#[repr(C)]
struct CellRef<'t> {
    page: *mut c_void,
    column: u16,
    row: u16,
    terminal: PhantomData<&'t RawTerminal>,
}

#[repr(C)]
struct Selection<'t> {
    first: CellRef<'t>,
    last: CellRef<'t>,
    rectangle: bool,
}

const SELECTION: c_int = 4;

unsafe extern "C" {
    safe fn ghostty_terminal_new(
        allocator: Option<&'static RawAllocator>,
        terminal: &mut Option<&'static mut RawTerminal>,
        columns: u16,
        rows: u16,
    ) -> c_int;
    safe fn ghostty_terminal_free(terminal: Option<&'static mut RawTerminal>);
    safe fn ghostty_terminal_get(
        terminal: Option<&RawTerminal>,
        data: CountOfCells,
        count: &mut u16,
    ) -> c_int;
    safe fn ghostty_terminal_grid_ref<'t>(
        terminal: Option<&'t RawTerminal>,
        point: Point,
        cell: &mut CellRef<'t>,
    ) -> c_int;
    fn ghostty_terminal_vt_write(terminal: Option<&mut RawTerminal>, data: *const u8, len: usize);
    safe fn ghostty_formatter_terminal_new<'t>(
        allocator: Option<&'static RawAllocator>,
        formatter: &mut Option<&'t mut RawFormatter<'t>>,
        terminal: Option<&'t RawTerminal>,
    ) -> c_int;
    fn ghostty_formatter_set(
        formatter: Option<&mut RawFormatter<'_>>,
        option: c_int,
        value: *const c_void,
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
    pub(crate) fn new(size: Size) -> Result<Self, EngineError> {
        let mut terminal = Self(None);
        let Size { columns, rows } = size;
        check(ghostty_terminal_new(None, &mut terminal.0, columns, rows))?;
        Ok(terminal)
    }

    pub(crate) fn write(&mut self, printed: &[u8]) {
        let raw = self.0.as_deref_mut();
        // SAFETY: pointer and length are those of one slice, which is only read during the call.
        unsafe { ghostty_terminal_vt_write(raw, printed.as_ptr(), printed.len()) };
    }

    pub(crate) fn text(&self) -> Result<String, EngineError> {
        let mut text = vec![];
        let needed = match self.format_into(&mut text)? {
            (OUT_OF_SPACE, needed) => needed,
            (result, _) => return check(result).map(|()| String::new()),
        };
        text.resize(needed, 0);
        let (result, written) = self.format_into(&mut text)?;
        check(result)?;
        Ok(String::from_utf8_lossy(&text[..written]).into_owned())
    }

    fn format_into(&self, buffer: &mut [u8]) -> Result<(c_int, usize), EngineError> {
        let on_screen = self.on_screen()?;
        let mut formatter = None;
        let raw = self.0.as_deref();
        check(ghostty_formatter_terminal_new(None, &mut formatter, raw))?;
        let (selection, start) = ((&raw const on_screen).cast(), buffer.as_mut_ptr());
        let mut written_or_needed = 0;
        // SAFETY: the selection is of the formatter's terminal; `start` and the length are one slice's.
        let result = unsafe {
            match ghostty_formatter_set(formatter.as_deref_mut(), SELECTION, selection) {
                SUCCESS => ghostty_formatter_format_buf(
                    formatter.as_deref_mut(),
                    start,
                    buffer.len(),
                    &mut written_or_needed,
                ),
                error => error,
            }
        };
        ghostty_formatter_free(formatter);
        Ok((result, written_or_needed))
    }

    fn on_screen(&self) -> Result<Selection<'_>, EngineError> {
        let last_column = self.count(COLUMNS)? - 1;
        let last_row = u32::from(self.count(ROWS)?) - 1;
        Ok(Selection {
            first: self.cell_on_screen(Cell { column: 0, row: 0 })?,
            last: self.cell_on_screen(Cell {
                column: last_column,
                row: last_row,
            })?,
            rectangle: false,
        })
    }

    fn count(&self, what: CountOfCells) -> Result<u16, EngineError> {
        let mut count = 0;
        check(ghostty_terminal_get(self.0.as_deref(), what, &mut count))?;
        Ok(count)
    }

    fn cell_on_screen(&self, cell: Cell) -> Result<CellRef<'_>, EngineError> {
        let point = Point {
            counted_from: TOP_LEFT_OF_SCREEN,
            at: PointValue { cell },
        };
        let mut found = CellRef {
            page: ptr::null_mut(),
            column: 0,
            row: 0,
            terminal: PhantomData,
        };
        check(ghostty_terminal_grid_ref(
            self.0.as_deref(),
            point,
            &mut found,
        ))?;
        Ok(found)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        ghostty_terminal_free(self.0.take());
    }
}
