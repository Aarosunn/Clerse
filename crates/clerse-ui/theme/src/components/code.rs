//! File cards: numbered code lines and the empty "Drop a file" card.

use super::*;
use gpui::{
    AnyElement, App, Div, ElementId, ExternalPaths, FontStyle, FontWeight, HighlightStyle,
    MouseButton, ParentElement, SharedString, Styled, StyledText, Window, div, prelude::*,
};
use std::rc::Rc;

/// A stretch of a line in one colour.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeRun {
    pub text: SharedString,
    pub color: u32,
    pub italic: bool,
    pub bold: bool,
}

impl CodeRun {
    pub fn new(text: impl Into<SharedString>, color: u32) -> CodeRun {
        CodeRun {
            text: text.into(),
            color,
            italic: false,
            bold: false,
        }
    }
}

/// A line as one piece of text, so that it wraps as a whole where its parent lets it (spaces
/// are kept). `fade`: how much of the text's opacity is taken away.
pub fn code_text(runs: &[CodeRun], fade: f32) -> StyledText {
    let mut line = String::new();
    let mut marks = Vec::with_capacity(runs.len());
    for r in runs {
        let from = line.len();
        line.push_str(&r.text);
        marks.push((
            from..line.len(),
            HighlightStyle {
                color: Some(color(r.color)),
                font_style: r.italic.then_some(FontStyle::Italic),
                font_weight: r.bold.then_some(FontWeight::SEMIBOLD),
                fade_out: (fade > 0.).then_some(fade),
                ..Default::default()
            },
        ));
    }
    StyledText::new(line).with_highlights(marks)
}

/// The lines of a text, coloured one at a time when they are drawn ([`LongRows`]).
pub trait Lines: 'static {
    fn count(&self) -> usize;
    fn text(&self, i: usize) -> &str;
    /// The text cut into coloured runs; empty draws it plain.
    fn runs(&self, i: usize) -> Vec<CodeRun>;
    /// Whether these are the lines of `was`, in the same colours. Asked in every frame.
    fn same(&self, was: &Self) -> bool;
}

/// The lines of a file card under their numbers ([`code_row`]), the first of which is `first`.
pub fn code_rows<L: Lines>(
    id: impl Into<ElementId>,
    first: u32,
    lines: L,
) -> LongRows<CodeRows<L>> {
    long_rows(id, CodeRows { first, lines })
}

/// See [`code_rows`].
pub struct CodeRows<L> {
    first: u32,
    lines: L,
}

impl<L: Lines> RowSource for CodeRows<L> {
    fn count(&self) -> usize {
        self.lines.count()
    }
    fn same(&self, was: &Self) -> bool {
        self.first == was.first && self.lines.same(&was.lines)
    }
    fn height(&self, _: usize, _: f32, text: &mut RowText) -> f32 {
        text.u(CODE_SIZE) * CODE_LINE
    }
    fn width(&self, text: &mut RowText) -> f32 {
        let widest = (0..self.count()).map(|i| text.width(self.lines.text(i), CODE_SIZE));
        let widest = widest.fold(0., f32::max);
        text.u(2. * CODE_PAD_X + CODE_NUM_W + CODE_GAP) + widest
    }
    fn row(&self, i: usize) -> AnyElement {
        code_row(self.first + i as u32, &self.lines.runs(i)).into_any_element()
    }
}

/// The lines of an output card ([`output_row`]).
pub fn output_rows<L: Lines>(id: impl Into<ElementId>, lines: L) -> LongRows<OutputRows<L>> {
    long_rows(id, OutputRows(lines))
}

/// See [`output_rows`].
pub struct OutputRows<L>(L);

impl<L: Lines> RowSource for OutputRows<L> {
    fn count(&self) -> usize {
        self.0.count()
    }
    fn same(&self, was: &Self) -> bool {
        self.0.same(&was.0)
    }
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        let lines = text.lines(self.0.text(i), CODE_SIZE, width);
        lines as f32 * text.u(CODE_SIZE) * CODE_LINE
    }
    fn row(&self, i: usize) -> AnyElement {
        output_row(&self.0.runs(i)).into_any_element()
    }
}

/// One numbered line of a file card (`.tp-body div`): the number right-aligned in a 26 px gutter,
/// then the line, which does not wrap.
pub fn code_row(n: u32, runs: &[CodeRun]) -> Div {
    mono(CODE_SIZE, CODE_TEXT)
        .line_height(gpui::relative(CODE_LINE))
        .flex_none()
        .px(u(CODE_PAD_X))
        .flex()
        .gap(u(CODE_GAP))
        .child(
            mono(CODE_SIZE, CODE_NUM)
                .line_height(gpui::relative(CODE_LINE))
                .flex_none()
                .w(u(CODE_NUM_W))
                .flex()
                .justify_end()
                .child(SharedString::from(n.to_string())),
        )
        .child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .child(code_text(runs, 0.)),
        )
}

/// One line of an output card (`.sp-pre`): it wraps at the card's edge.
pub fn output_row(runs: &[CodeRun]) -> Div {
    mono(CODE_SIZE, CODE_TEXT)
        .line_height(gpui::relative(CODE_LINE))
        .w_full()
        .min_h(u(CODE_SIZE * CODE_LINE))
        .flex_none()
        .whitespace_normal()
        .child(code_text(runs, 0.))
}

/// What the Choose button does.
pub type ChooseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// An empty image or file card (`.tv-blank`): a panel with `words` ("Drop an image") over a
/// Choose button.
pub fn blank_card(id: usize, words: &str, on_choose: ChooseHandler) -> AnyElement {
    let choose = div()
        .id(("blank-choose", id))
        .debug_selector(move || format!("blank-choose-{id}"))
        .px(u(12.))
        .py(u(5.))
        .rounded(u(7.))
        .bg(color(IMAGE_BAR_BTN))
        .hover(|s| s.bg(color(IMAGE_BAR_BTN_HOVER)))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_choose(w, cx);
        })
        .child(text_w(13., TEXT, FontWeight::NORMAL).child("Choose\u{2026}"));
    div()
        .size_full()
        .p_0()
        .child(
            div()
                .min_h(u(BLANK_MIN_H))
                .mx(u(16.))
                .my(u(12.))
                .rounded(u(10.))
                .bg(color(BLANK_BG))
                // A file held over the card lights the drop panel (`.tview.drop .tv-blank`).
                .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(color(BLANK_DROP_BG)))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(u(12.))
                .child(text(13., IMAGE_BAR_TEXT).child(SharedString::from(words.to_string())))
                .child(choose),
        )
        .into_any_element()
}
