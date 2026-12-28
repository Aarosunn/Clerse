use super::new_parts::Light;
use super::*;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    TextAlign, Window, div,
};
use std::hash::{DefaultHasher, Hash, Hasher};

const TEXT_SIZE: f32 = 0.93;

const PAD_X: f32 = 0.75;
const PAD_Y: f32 = 0.45;
const SHORT: f32 = 9.;
const LONG_WORD: f32 = 14.;
const LEAST: f32 = 4.5;
const LONG: f32 = 45.;
const SLACK: f32 = 0.15;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TextWidth {
    pub line: f32,
    pub word: f32,
}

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
        grow: 1. + 50. * (line - basis) + line,
    }
}

#[derive(Default)]
struct Measured(Vec<(u64, TextWidth)>);

impl Measured {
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

struct Row {
    cells: Vec<Cell>,
    light: Option<Light>,
}

#[derive(IntoElement)]
pub(super) struct MdTable {
    id: SharedString,
    size: f32,
    agent: AgentLook,
    align: Vec<Align>,
    rows: Vec<Row>,
    growing: bool,
}

pub(super) fn md_table(
    id: SharedString,
    table: &Table,
    body_size: f32,
    agent: AgentLook,
    growing: bool,
    prose: impl Fn(&[Inline], f32) -> Prose,
    light: impl Fn() -> Option<Light>,
) -> MdTable {
    let Table {
        align,
        header,
        rows,
    } = table;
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
        Row {
            cells: (0..columns).map(cell).collect(),
            light: light(),
        }
    };
    MdTable {
        id,
        size,
        agent,
        align: align.clone(),
        rows: std::iter::once(row(header, true))
            .chain(rows.iter().map(|r| row(r, false)))
            .collect(),
        growing,
    }
}

impl MdTable {
    fn columns(&self, window: &mut Window, cx: &mut App) -> Vec<Column> {
        let whole = self.rows.len() - usize::from(self.growing && self.rows.len() > 1);
        let count = self.rows[0].cells.len();
        let measured = window.use_keyed_state(self.id.clone(), cx, |_, _| Measured::default());
        measured.update(cx, |measured, _| {
            let mut width = |r: usize, c: usize| {
                let cell = &self.rows[r].cells[c];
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
        let line = color(self.agent.grey(CHAT_LINE));
        let raised = color(self.agent.grey(CHAT_RAISED));
        let least: f32 = columns.iter().map(|c| c.least + 2. * PAD_X).sum();
        let last = self.rows.len() - 1;
        let rows = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(r, Row { cells, light })| {
                let cells = cells.into_iter().zip(&columns).enumerate();
                let row = div().relative().w_full().flex().children(light);
                let row = row.children(cells.map(|(c, (cell, at))| {
                    let mut el = div()
                        .debug_selector(move || format!("md-cell-{r}-{c}"))
                        .flex_basis(em(at.basis + 2. * PAD_X))
                        .min_w(em(at.least + 2. * PAD_X))
                        .px(em(PAD_X))
                        .py(em(PAD_Y))
                        .text_align(match self.align.get(c) {
                            None | Some(Align::Left) => TextAlign::Left,
                            Some(Align::Center) => TextAlign::Center,
                            Some(Align::Right) => TextAlign::Right,
                        })
                        .child(cell.prose);
                    el.style().flex_grow = Some(at.grow);
                    el
                }));
                let row = match r == last {
                    true => row,
                    false => row.border_b_1().border_color(line),
                };
                match r == 0 {
                    true => row.bg(raised),
                    false => row,
                }
            });
        let table = (div().w_full().min_w(em(least)).flex_none()).children(rows);
        let frame = div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(u(8.))
            .border_1()
            .border_color(line);
        sideways(self.id, frame, table)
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
        assert_eq!(of(&[(30., 12.)]).basis, 12. + SLACK);
        assert_eq!(of(&[(90., 90.)]).basis, LONG_WORD);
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
