use super::name_field::CARET_W;
use super::*;
use gpui::{Div, ParentElement, SharedString, Styled, div, prelude::FluentBuilder};

const SIZE: (f32, f32) = (60., 34.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typing {
    Idle,
    Over,
    On,
}

pub fn number_field(number: impl Into<SharedString>, typing: Typing, bad: bool) -> Div {
    let line = match typing {
        _ if bad => DANGER,
        Typing::Idle => CONTROL_BORDER,
        Typing::Over | Typing::On => NAME_FIELD_RING,
    };
    let caret = div()
        .w(u(CARET_W))
        .mr(u(-CARET_W))
        .h(u(17.))
        .flex_none()
        .bg(color(ACCENT_TEXT));
    div()
        .flex_none()
        .w(u(SIZE.0))
        .h(u(SIZE.1))
        .rounded(u(8.))
        .border_1()
        .border_color(color(line))
        .when(typing != Typing::Idle, |d| d.bg(color(NAME_FIELD_FILL)))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(
            mono(TYPE_LABEL, TEXT)
                .flex_none()
                .when(typing == Typing::Over, |d| d.bg(color_a(TITLE_SELECTION_A)))
                .child(number.into()),
        )
        .children((typing == Typing::On).then_some(caret))
}
