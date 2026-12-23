//! A table of a reply. Every cell shows all its text: it wraps, and a word longer than its column
//! breaks. The columns are as wide as what they say: a short one keeps its text on one line, the long
//! ones share the rest, more to the one with more text. So many columns that not even that fits: the
//! table scrolls sideways (Shift and the wheel), and the wheel alone still scrolls the chat.
//!
//! The rows are flex rows of the same bases, so their cells line up whatever the width, and nothing has
//! to be measured for one: a cell's text is measured once ([`Measured`]).

use super::*;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Text size relative to the body size.
const TEXT_SIZE: f32 = 0.93;

// Widths in text sizes.
/// Room beside the text, and above and below it.
const PAD_X: f32 = 0.75;
const PAD_Y: f32 = 0.45;
/// A column whose text is no wider keeps it on one line while there is room.
const SHORT: f32 = 9.;
/// The longest word (or piece of code) a column stays wide enough for.
const LONG_WORD: f32 = 14.;
/// Below this no column goes: the table scrolls.
const LEAST: f32 = 4.5;
/// A text wider than this asks for no more room: one very long cell does not take it all, and while a
/// reply comes the columns soon rest.
const LONG: f32 = 45.;
/// Added to a measured width, which may stand on another part of a pixel when it is laid out.
const SLACK: f32 = 0.15;

/// How wide a text is on one line, and the widest piece of it that no line breaks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TextWidth {
    pub line: f32,
    pub word: f32,
}

/// A column's width: `basis`, less down to `least` where there is no room, more by its part `grow` of
/// what is left over.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Column {
    least: f32,
    basis: f32,
    grow: f32,
}

fn column(texts: impl Iterator<Item = TextWidth>) -> Column {
    let widest = texts.fold(TextWidth::default(), |a, b| TextWidth {
        line: a.line.max(b.line),
        word: a.word.max(b.word),
    });
    let line = widest.line.min(LONG) + SLACK;
    let basis = line.min((widest.word + SLACK).clamp(SHORT, LONG_WORD));
    Column {
        least: basis.min(LEAST),
        basis,
        // The short ones take a little, so that a table of only those fills its frame too. Together it
        // has to be 1 at least, or some room is left over.
        grow: 1. + 50. * (line - basis) + line,
    }
}

/// The widths of the texts of a table, by their place in it, each with what it was measured from.
#[derive(Default)]
struct Measured(Vec<(u64, TextWidth)>);

impl Measured {
    /// The width of text `i`, measured by `measure` if it is another one than in the last frame.
    fn get(&mut self, i: usize, of: u64, measure: impl FnOnce() -> TextWidth) -> TextWidth {
        if self.0.len() <= i {
            self.0.resize(i + 1, Default::default());
        }
        if self.0[i].0 != of {
            self.0[i] = (of, measure());
        }
        self.0[i].1
    }
}

struct Cell {
    prose: Prose,
    hash: u64,
}

#[derive(IntoElement)]
pub(super) struct MdTable {
    id: SharedString,
    size: f32,
    /// The header, then the rows; each as long as the longest.
    rows: Vec<Vec<Cell>>,
    /// Its last row still comes in.
    growing: bool,
}

/// `id`: like no other table's of the text. `prose`: a cell of these runs in this text size.
pub(super) fn md_table(
    id: SharedString,
    header: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    body_size: f32,
    growing: bool,
    prose: impl Fn(&[Inline], f32) -> Prose,
) -> MdTable {
    let size = body_size * TEXT_SIZE;
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let columns = columns.max(header.len());
    let row = |cells: &[Vec<Inline>], head: bool| {
        let cell = |c: usize| {
            let inlines = cells.get(c).map_or(&[][..], Vec::as_slice);
            let mut hash = DefaultHasher::new();
            (inlines, head).hash(&mut hash);
            let text = prose(inlines, size);
            Cell {
                prose: match head {
                    true => text.weight(WEIGHT_SEMIBOLD).color(TEXT),
                    false => text,
                },
                hash: hash.finish(),
            }
        };
        (0..columns).map(cell).collect()
    };
    MdTable {
        id,
        size,
        rows: std::iter::once(row(header, true))
            .chain(rows.iter().map(|r| row(r, false)))
            .collect(),
        growing,
    }
}

impl MdTable {
    /// The columns, from every row but one that still comes in: with that they would move at each word
    /// of it, and so they move once, when it is whole.
    fn columns(&self, window: &mut Window, cx: &mut App) -> Vec<Column> {
        let whole = self.rows.len() - usize::from(self.growing && self.rows.len() > 1);
        let count = self.rows[0].len();
        let measured = window.use_keyed_state(self.id.clone(), cx, |_, _| Measured::default());
        measured.update(cx, |measured, _| {
            let mut width = |r: usize, c: usize| {
                let cell = &self.rows[r][c];
                measured.get(r * count + c, cell.hash, || cell.prose.width(window))
            };
            (0..count)
                .map(|c| column((0..whole).map(|r| width(r, c))))
                .collect()
        })
    }
}

impl RenderOnce for MdTable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let columns = self.columns(window, cx);
        let em = |n: f32| u(n * self.size);
        let least: f32 = columns.iter().map(|c| c.least + 2. * PAD_X).sum();
        let last = self.rows.len() - 1;
        let rows = self.rows.into_iter().enumerate().map(|(r, cells)| {
            let cells = cells.into_iter().zip(&columns).enumerate();
            let row = div().w_full().flex().children(cells.map(|(c, (cell, at))| {
                let mut el = div()
                    .debug_selector(move || format!("md-cell-{r}-{c}"))
                    .flex_basis(em(at.basis + 2. * PAD_X))
                    .min_w(em(at.least + 2. * PAD_X))
                    .px(em(PAD_X))
                    .py(em(PAD_Y))
                    .child(cell.prose);
                el.style().flex_grow = Some(at.grow);
                el
            }));
            let row = match r == last {
                true => row,
                false => row.border_b_1().border_color(color(WINDOW_HAIRLINE)),
            };
            match r == 0 {
                true => row.bg(color(WINDOW_RAISED)),
                false => row,
            }
        });
        let table = div().w_full().min_w(em(least)).children(rows);
        let mut scroller = div().id(self.id).w_full().overflow_x_scroll().child(table);
        // Else the wheel would go sideways here, and draw the table anew where it cannot.
        scroller.style().restrict_scroll_to_axis = Some(true);
        div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(u(8.))
            .border_1()
            .border_color(color(WINDOW_HAIRLINE))
            .child(scroller)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(texts: &[(f32, f32)]) -> Column {
        column(texts.iter().map(|&(line, word)| TextWidth { line, word }))
    }

    #[test]
    fn a_short_column_is_as_wide_as_its_text_and_a_long_one_asks_for_the_rest() {
        let short = of(&[(3., 3.), (6., 6.)]);
        assert_eq!((short.basis, short.least), (6. + SLACK, LEAST));
        let (long, longer) = (of(&[(20., 5.)]), of(&[(30., 5.)]));
        assert_eq!((long.basis, longer.basis), (SHORT, SHORT));
        assert!(longer.grow > 1.5 * long.grow && long.grow > 50. * short.grow);
        assert!(of(&[]).grow >= 1.);
        // A long word has its room, up to a point.
        assert_eq!(of(&[(30., 12.)]).basis, 12. + SLACK);
        assert_eq!(of(&[(90., 90.)]).basis, LONG_WORD);
        // More text than that changes nothing.
        assert_eq!(of(&[(90., 5.)]), of(&[(400., 5.)]));
        let number = of(&[(1., 1.)]);
        assert_eq!((number.least, number.basis), (1. + SLACK, 1. + SLACK));
    }

    #[test]
    fn a_text_is_measured_once() {
        let (mut measured, mut times) = (Measured::default(), 0);
        for (i, of) in [(0, 7), (3, 9), (0, 7), (3, 9), (3, 8), (0, 7)] {
            measured.get(i, of, || {
                times += 1;
                TextWidth::default()
            });
        }
        assert_eq!(times, 3);
    }
}
