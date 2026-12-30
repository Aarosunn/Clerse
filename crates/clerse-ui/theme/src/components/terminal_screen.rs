use super::*;
use crate::motion::{self, IDLES_FOR};
use gpui::{
    App, BorderStyle, Bounds, ElementId, Font, FontFeatures, Hsla, IntoElement, ParentElement,
    Pixels, Point, RenderOnce, ShapedLine, SharedString, Size, StrikethroughStyle, Styled,
    TextAlign, TextRun, UnderlineStyle, Window, canvas, div, fill, live, outline, point, px, size,
    underline_y_offset,
};
use std::{
    cell::Cell,
    collections::HashMap,
    ops::Range,
    rc::Rc,
    sync::{Arc, LazyLock},
    time::Duration,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TerminalPiece {
    pub column: usize,
    pub columns: usize,
    pub text: SharedString,
    pub ink: u32,
    pub ground: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub struck: bool,
}

impl TerminalPiece {
    pub fn new(column: usize, columns: usize, text: impl Into<SharedString>) -> Self {
        TerminalPiece {
            column,
            columns,
            text: text.into(),
            ink: TERMINAL_TEXT,
            ground: None,
            bold: false,
            italic: false,
            underline: false,
            struck: false,
        }
    }
}

pub type TerminalRow = Rc<[TerminalPiece]>;

#[derive(Clone)]
pub struct TerminalLine {
    pub row: TerminalRow,
    pub selected: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalCell {
    pub column: usize,
    pub row: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalCursor {
    pub at: TerminalCell,
    pub shape: CursorShape,
    pub keys: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSize {
    pub columns: usize,
    pub rows: usize,
}

const CELL_W: f32 = TYPE_TERMINAL * MONO_ADVANCE;
const LEAST: TerminalSize = TerminalSize {
    columns: 8,
    rows: 2,
};
const ROUNDING: f32 = 0.01;
const STRUCK_ABOVE_LINE: f32 = 0.25;

#[derive(Clone, Copy, PartialEq)]
pub struct TerminalGrid {
    zoom: f32,
}

impl TerminalGrid {
    pub fn at(rem: Pixels) -> Self {
        TerminalGrid {
            zoom: f32::from(u(1.).to_pixels(rem)),
        }
    }

    pub fn fits(self, room: Size<Pixels>) -> TerminalSize {
        let count = |room: Pixels, pad: f32, cell: f32| {
            ((f32::from(room) / self.zoom - 2. * pad + ROUNDING) / cell) as usize
        };
        TerminalSize {
            columns: count(room.width, TERMINAL_PAD_X, CELL_W).max(LEAST.columns),
            rows: count(room.height, TERMINAL_PAD_Y, TERMINAL_ROW_H).max(LEAST.rows),
        }
    }

    pub fn cell_at(self, screen: TerminalSize, from_corner: Point<Pixels>) -> TerminalCell {
        let nth = |at: Pixels, pad: f32, cell: f32, count: usize| {
            (((f32::from(at) / self.zoom - pad) / cell) as usize).min(count.saturating_sub(1))
        };
        TerminalCell {
            column: nth(from_corner.x, TERMINAL_PAD_X, CELL_W, screen.columns),
            row: nth(from_corner.y, TERMINAL_PAD_Y, TERMINAL_ROW_H, screen.rows),
        }
    }

    fn px(self, design_px: f32) -> Pixels {
        px(design_px * self.zoom)
    }

    fn cells(self, corner: Point<Pixels>, row: usize, columns: Range<usize>) -> Bounds<Pixels> {
        let x = TERMINAL_PAD_X + columns.start as f32 * CELL_W;
        let y = TERMINAL_PAD_Y + row as f32 * TERMINAL_ROW_H;
        Bounds {
            origin: corner + point(self.px(x), self.px(y)),
            size: size(
                self.px(columns.len() as f32 * CELL_W),
                self.px(TERMINAL_ROW_H),
            ),
        }
    }

    fn rows_in(self, seen: Range<Pixels>, top: Pixels, rows: usize) -> Range<usize> {
        let to = |y: Pixels| (y - top - self.px(TERMINAL_PAD_Y)) / self.px(TERMINAL_ROW_H);
        let end = (to(seen.end).ceil() as usize).min(rows);
        (to(seen.start) as usize).min(end)..end
    }
}

struct Sign {
    columns: Range<usize>,
    line: ShapedLine,
    is_letters: bool,
}

struct LaidPiece {
    look: TerminalPiece,
    signs: Vec<Sign>,
}

type LaidRow = Rc<[LaidPiece]>;

#[cfg(test)]
thread_local! {
    static LAID_ROWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn laid_rows() -> usize {
    LAID_ROWS.get()
}

fn lay_row(row: &TerminalRow, grid: TerminalGrid, window: &Window) -> LaidRow {
    #[cfg(test)]
    LAID_ROWS.set(LAID_ROWS.get() + 1);
    let lay = |piece: &TerminalPiece| LaidPiece {
        look: piece.clone(),
        signs: lay_piece(piece, grid, window),
    };
    row.iter().map(lay).collect()
}

fn font_of(piece: &TerminalPiece) -> Font {
    static NO_LIGATURES: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![("liga".into(), 0), ("calt".into(), 0)])));
    let mut font = gpui::font(mono_font());
    font.features = NO_LIGATURES.clone();
    if piece.bold {
        font.weight = WEIGHT_MEDIUM;
    }
    font
}

fn shape(piece: &TerminalPiece, grid: TerminalGrid, window: &Window) -> ShapedLine {
    let run = TextRun {
        len: piece.text.len(),
        font: font_of(piece),
        color: ink_of(piece),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    (window.text_system()).shape_line(piece.text.clone(), grid.px(TYPE_TERMINAL), &[run], None)
}

fn ink_of(piece: &TerminalPiece) -> Hsla {
    let ink = color(piece.ink);
    if piece.italic {
        ink.opacity(TERMINAL_ITALIC_ALPHA)
    } else {
        ink
    }
}

fn width_that_fills<'a>(columns: usize, signs: impl Iterator<Item = &'a str>) -> fn(&str) -> usize {
    let whole: fn(&str) -> usize = |sign| sign.width();
    let by_code_point = |sign: &str| sign.chars().filter_map(UnicodeWidthChar::width).sum();
    if signs.map(whole).sum::<usize>() == columns {
        whole
    } else {
        by_code_point
    }
}

fn lay_piece(piece: &TerminalPiece, grid: TerminalGrid, window: &Window) -> Vec<Sign> {
    let line = shape(piece, grid, window);
    if piece.text.is_ascii() {
        let columns = piece.column..piece.column + piece.text.len();
        return vec![Sign {
            columns,
            line,
            is_letters: true,
        }];
    }
    let mut starts: Vec<usize> = (line.graphemes(&piece.text))
        .map(|(at, ..)| line.runs[at.run_ix].glyphs[at.glyph_ix].index)
        .collect();
    starts.sort_unstable();
    let ends = starts.iter().skip(1).copied().chain([piece.text.len()]);
    let is_letter = |sign: &Range<usize>| piece.text[sign.clone()].is_ascii();
    let signs: Vec<Range<usize>> = starts
        .iter()
        .copied()
        .zip(ends)
        .map(|(a, b)| a..b)
        .collect();
    let text = |sign: &Range<usize>| &piece.text[sign.clone()];
    let width = width_that_fills(piece.columns, signs.iter().map(text));
    let mut rest = line.cursor();
    let mut column = piece.column;
    (signs.chunk_by(|a, b| is_letter(a) && is_letter(b)))
        .map(|signs| {
            let is_letters = is_letter(&signs[0]);
            let from = column;
            column += signs.iter().map(|sign| width(text(sign))).sum::<usize>();
            Sign {
                columns: from..column,
                line: rest.take_until(signs[signs.len() - 1].end),
                is_letters,
            }
        })
        .collect()
}

impl Sign {
    fn at(self, column: usize) -> Sign {
        if !self.is_letters {
            return self;
        }
        let nth = column - self.columns.start;
        Sign {
            columns: column..column + 1,
            line: self.line.split_at(nth).1.split_at(1).0,
            is_letters: true,
        }
    }
}

fn sign_under(
    cell: TerminalCell,
    row: &TerminalRow,
    grid: TerminalGrid,
    window: &Window,
) -> Option<Sign> {
    let covers = |columns: Range<usize>| columns.contains(&cell.column);
    let piece = (row.iter()).find(|p| covers(p.column..p.column + p.columns))?;
    let dark = TerminalPiece {
        ink: TERMINAL_BG,
        italic: false,
        ..piece.clone()
    };
    let mut signs = lay_piece(&dark, grid, window).into_iter();
    let sign = signs.find(|sign| covers(sign.columns.clone()))?;
    Some(sign.at(cell.column))
}

#[derive(Clone, Copy)]
struct LetterBaseline {
    ascent: Pixels,
    descent: Pixels,
}

impl LetterBaseline {
    fn new(grid: TerminalGrid, window: &Window) -> Self {
        let line = shape(&TerminalPiece::new(0, 1, "0"), grid, window);
        LetterBaseline {
            ascent: line.ascent,
            descent: line.descent,
        }
    }

    fn paint(self, sign: &Sign, cells: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let line = &sign.line;
        let off = (self.ascent - self.descent - line.ascent + line.descent) / 2.;
        let before = if sign.is_letters {
            Pixels::ZERO
        } else {
            (cells.size.width - line.width()) / 2.
        };
        let at = cells.origin + point(before, off);
        if let Err(e) = line.paint(at, cells.size.height, TextAlign::Left, None, window, cx) {
            eprintln!("clerse-theme: a sign of the terminal could not be drawn: {e}");
        }
    }
}

#[derive(Default)]
struct KeptScreen {
    grid: Option<TerminalGrid>,
    rows: HashMap<TerminalRow, LaidRow>,
    cursor: Option<TerminalCursor>,
    blink: Rc<Cell<Blink>>,
}

#[derive(Clone, Copy, Default)]
struct Blink {
    since: f64,
    rests: bool,
}

impl Blink {
    fn step(self, now: f64, untouched: Duration) -> Blink {
        let rests = untouched >= IDLES_FOR;
        let woke = self.rests && !rests;
        let since = if woke { now } else { self.since };
        Blink { since, rests }
    }
}

impl KeptScreen {
    fn rows(
        &mut self,
        shown: &[TerminalLine],
        grid: TerminalGrid,
        window: &Window,
    ) -> Vec<LaidRow> {
        let mut before = std::mem::take(&mut self.rows);
        if self.grid.replace(grid) != Some(grid) {
            before.clear();
        }
        (shown.iter())
            .map(|TerminalLine { row, .. }| {
                let laid = (self.rows.get(row).cloned())
                    .or_else(|| before.remove(row))
                    .unwrap_or_else(|| lay_row(row, grid, window));
                self.rows.insert(row.clone(), laid.clone());
                laid
            })
            .collect()
    }

    fn blink_of(&mut self, cursor: Option<TerminalCursor>) -> Rc<Cell<Blink>> {
        if std::mem::replace(&mut self.cursor, cursor) != cursor {
            let since = motion::now_ms();
            self.blink.set(Blink {
                since,
                ..self.blink.get()
            });
        }
        self.blink.clone()
    }
}

#[derive(IntoElement)]
pub struct TerminalScreen {
    id: ElementId,
    lines: Vec<TerminalLine>,
    cursor: Option<TerminalCursor>,
}

pub fn terminal_screen(
    id: impl Into<ElementId>,
    lines: Vec<TerminalLine>,
    cursor: Option<TerminalCursor>,
) -> TerminalScreen {
    TerminalScreen {
        id: id.into(),
        lines,
        cursor,
    }
}

impl RenderOnce for TerminalScreen {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let TerminalScreen { id, lines, cursor } = self;
        let kept = window.use_keyed_state(id, cx, |_, _| KeptScreen::default());
        let grid = TerminalGrid::at(window.rem_size());
        let baseline = LetterBaseline::new(grid, window);
        let count = lines.len();
        let blink = kept.update(cx, |kept, _| kept.blink_of(cursor));
        let shown = cursor.filter(|cursor| cursor.at.row < count);
        let cursor = shown.map(|cursor| {
            let sign = sign_under(cursor.at, &lines[cursor.at.row].row, grid, window);
            cursor_box(cursor, blink, sign, grid, baseline)
        });
        let height = 2. * TERMINAL_PAD_Y + count as f32 * TERMINAL_ROW_H;
        let rows = canvas(
            move |bounds, window, cx| {
                let seen = window.content_mask().bounds;
                let shown = grid.rows_in(seen.top()..seen.bottom(), bounds.top(), count);
                let lines = &lines[shown.clone()];
                let laid = kept.update(cx, |kept, _| kept.rows(lines, grid, window));
                let selected = lines.iter().map(|line| line.selected.clone());
                shown
                    .zip(laid.into_iter().zip(selected))
                    .collect::<Vec<_>>()
            },
            move |bounds, shown, window, cx| {
                for (nth, (row, selected)) in shown {
                    for piece in row.iter() {
                        paint_piece(piece, nth, bounds.origin, grid, baseline, window, cx);
                    }
                    if !selected.is_empty() {
                        let selected = grid.cells(bounds.origin, nth, selected);
                        window.paint_quad(fill(selected, color_a(TERMINAL_SELECTION_A)));
                    }
                }
            },
        );
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(u(height))
            .overflow_hidden()
            .bg(color(TERMINAL_BG))
            .child(rows.absolute().size_full())
            .children(cursor)
    }
}

fn paint_piece(
    piece: &LaidPiece,
    row: usize,
    corner: Point<Pixels>,
    grid: TerminalGrid,
    baseline: LetterBaseline,
    window: &mut Window,
    cx: &mut App,
) {
    let look = &piece.look;
    let cells = grid.cells(corner, row, look.column..look.column + look.columns);
    if let Some(ground) = look.ground {
        window.paint_quad(fill(cells, color(ground)));
    }
    for sign in &piece.signs {
        let cells = grid.cells(corner, row, sign.columns.clone());
        baseline.paint(sign, cells, window, cx);
    }
    let LetterBaseline { ascent, descent } = baseline;
    let below = |y: Pixels| cells.origin + point(Pixels::ZERO, y);
    let (width, height) = (cells.size.width, cells.size.height);
    if look.underline {
        let style = UnderlineStyle {
            thickness: grid.px(1.),
            color: Some(ink_of(look)),
            wavy: false,
        };
        let at = below(underline_y_offset(height, ascent, descent));
        window.paint_underline(at, width, &style);
    }
    if look.struck {
        let style = StrikethroughStyle {
            thickness: grid.px(1.),
            color: Some(ink_of(look)),
        };
        let line = (height + ascent - descent) / 2.;
        let at = below(line - ascent * STRUCK_ABOVE_LINE);
        window.paint_strikethrough(at, width, &style);
    }
}

fn cursor_box(
    cursor: TerminalCursor,
    blink: Rc<Cell<Blink>>,
    sign: Option<Sign>,
    grid: TerminalGrid,
    baseline: LetterBaseline,
) -> gpui::Live {
    let TerminalCell { column, row } = cursor.at;
    let columns = (sign.as_ref()).map_or(column..column + 1, |sign| sign.columns.clone());
    let left = TERMINAL_PAD_X + columns.start as f32 * CELL_W;
    let width = columns.len() as f32 * CELL_W;
    live(move |cells, window, cx| {
        if !cursor.keys {
            let line = outline(cells, color(TERMINAL_DIM), BorderStyle::Solid);
            window.paint_quad(line.border_widths(grid.px(1.)));
            return;
        }
        let now = motion::now_ms();
        let step = blink.get().step(now, window.untouched_for());
        blink.set(step);
        if !motion::disabled() {
            if step.rests {
                window.animate_after_input();
            } else {
                window.request_animation_frame();
            }
        }
        if !step.rests && !motion::cursor_shows(now - step.since) {
            return;
        }
        let thin = grid.px(TERMINAL_CURSOR_W);
        let mut full = cells;
        match cursor.shape {
            CursorShape::Block => {}
            CursorShape::Bar => full.size.width = thin,
            CursorShape::Underline => {
                full.origin.y = cells.bottom() - thin;
                full.size.height = thin;
            }
        }
        window.paint_quad(fill(full, color(CREAM)));
        if let (CursorShape::Block, Some(sign)) = (cursor.shape, &sign) {
            baseline.paint(sign, cells, window, cx);
        }
    })
    .absolute()
    .left(u(left))
    .top(u(TERMINAL_PAD_Y + row as f32 * TERMINAL_ROW_H))
    .w(u(width))
    .h(u(TERMINAL_ROW_H))
}

#[cfg(test)]
mod tests;
