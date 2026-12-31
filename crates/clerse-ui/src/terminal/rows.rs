use clerse_term::{Cell, Color, Cursor, CursorShape, Row, Size, Style, Width};
use clerse_theme::components::{
    self as theme, TerminalCell, TerminalCursor, TerminalPiece, TerminalRow, TerminalSize,
};
use clerse_theme::tokens::{TERMINAL_BG, TERMINAL_TEXT, terminal_colour};

pub(super) fn engine_size(size: TerminalSize) -> Size {
    let count = |cells: usize| u16::try_from(cells).unwrap_or(u16::MAX);
    Size {
        columns: count(size.columns),
        rows: count(size.rows),
    }
}

pub(super) fn theme_cursor(cursor: Cursor, has_the_keys: bool) -> TerminalCursor {
    TerminalCursor {
        at: TerminalCell {
            column: cursor.column.into(),
            row: cursor.row.into(),
        },
        shape: match cursor.shape {
            CursorShape::Block => theme::CursorShape::Block,
            CursorShape::Bar => theme::CursorShape::Bar,
            CursorShape::Underline => theme::CursorShape::Underline,
        },
        keys: has_the_keys,
    }
}

pub(super) fn row_to_draw(row: &Row) -> TerminalRow {
    let shown = row.cells.iter().rposition(shows).map_or(0, |last| last + 1);
    let mut column = 0;
    (row.cells[..shown])
        .chunk_by(|a, b| Look::of(a.style) == Look::of(b.style))
        .map(|cells| {
            let start = column;
            column += cells.len();
            Look::of(cells[0].style).piece(start, cells)
        })
        .collect()
}

fn shows(cell: &Cell) -> bool {
    let look = Look::of(cell.style);
    let is_blank = cell.width == Width::One && cell.text.trim_matches(' ').is_empty();
    !is_blank || look.ground.is_some() || look.underline || look.struck
}

#[derive(PartialEq)]
struct Look {
    ink: u32,
    ground: Option<u32>,
    bold: bool,
    italic: bool,
    underline: bool,
    struck: bool,
}

impl Look {
    fn of(style: Style) -> Self {
        let (text, background) = (colour(style.text), colour(style.background));
        let text = text.unwrap_or(TERMINAL_TEXT);
        let (ink, ground) = if style.inverse {
            (background.unwrap_or(TERMINAL_BG), Some(text))
        } else {
            (text, background)
        };
        Look {
            ink,
            ground,
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            struck: style.strikethrough,
        }
    }

    fn piece(self, column: usize, cells: &[Cell]) -> TerminalPiece {
        TerminalPiece {
            column,
            columns: cells.len(),
            text: cells.iter().map(sign).collect::<String>().into(),
            ink: self.ink,
            ground: self.ground,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            struck: self.struck,
        }
    }
}

fn sign(cell: &Cell) -> &str {
    match cell.width {
        Width::CoveredByTheCellBefore => "",
        _ if cell.text.is_empty() => " ",
        _ => &cell.text,
    }
}

fn colour(color: Color) -> Option<u32> {
    match color {
        Color::Default => None,
        Color::Palette(n) => Some(terminal_colour(n)),
        Color::Rgb([r, g, b]) => Some(u32::from_be_bytes([0, r, g, b])),
    }
}
