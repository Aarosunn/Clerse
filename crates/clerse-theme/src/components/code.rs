//! File cards: numbered code lines and the empty "Drop a file" card.

use super::*;
use gpui::{
    AnyElement, App, Div, FontWeight, MouseButton, ParentElement, SharedString, Styled, Window,
    div, prelude::*,
};
use std::rc::Rc;

/// One numbered line of a file card (`.tp-body div`): the number right-aligned in a 26 px gutter,
/// then the line as coloured runs `(text, token colour)`.
pub fn code_row(n: u32, runs: Vec<(SharedString, u32)>) -> Div {
    mono(CODE_SIZE, CODE_TEXT)
        .line_height(gpui::relative(CODE_LINE))
        // A line never wraps (the page's `white-space: pre`): a long one runs on past the card.
        .whitespace_nowrap()
        .flex_none()
        .px(u(CODE_PAD_X))
        .flex()
        .gap(u(CODE_GAP))
        .child(
            mono(CODE_SIZE, TEXT_FAINT)
                .line_height(gpui::relative(CODE_LINE))
                .flex_none()
                .w(u(CODE_NUM_W))
                .flex()
                .justify_end()
                .child(SharedString::from(n.to_string())),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .children(runs.into_iter().map(|(t, c)| {
                    mono(CODE_SIZE, c)
                        .line_height(gpui::relative(CODE_LINE))
                        .child(SharedString::from(t.replace(' ', "\u{a0}")))
                })),
        )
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
