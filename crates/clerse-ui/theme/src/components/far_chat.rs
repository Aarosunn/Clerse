use super::rail::{CHAT_DOT, chat_dot};
use super::*;
use gpui::{
    ElementId, InteractiveElement, ParentElement, SharedString, Stateful, Styled, div,
    prelude::FluentBuilder, px, relative,
};

const LINE: f32 = 1.2;
const GAP: f32 = 3.;
const PAD: f32 = 10.;
const DOT_GAP: f32 = 6.;
const NAME_LINES: usize = 2;
const GROUP: &str = "chat-name";

/// What a whole chat shows when its text is too small to read.
pub fn far_chat(chat: &RailChat, tab: f32, radius: f32) -> Stateful<Div> {
    let number = chat.number;
    let edge = (div().absolute().left_0().right_0().bottom_0())
        .top(px(tab))
        .rounded(px(radius))
        .border_1()
        .border_color(color(FAR_EDGE))
        .invisible()
        .group_hover(GROUP, gpui::Styled::visible);
    let dot = chat_dot(chat.dot).map(|(word, dot)| {
        div()
            .debug_selector(move || format!("chat-name-{number}-{word}"))
            .absolute()
            .left(relative(1.))
            .ml(u(DOT_GAP))
            .top(relative(0.5))
            .mt(u(-CHAT_DOT / 2.))
            .size(u(CHAT_DOT))
            .child(dot)
    });
    let digit = text_w(TYPE_FAR_NUMBER, TEXT, WEIGHT_MEDIUM)
        .line_height(relative(LINE))
        .relative()
        .child(SharedString::from(number.to_string()))
        .children(dot);
    let name = text_w(TYPE_FAR_NAME, TEXT, WEIGHT_SEMIBOLD)
        .line_height(relative(LINE))
        .max_w_full()
        .whitespace_normal()
        .text_center()
        .line_clamp(NAME_LINES)
        .text_ellipsis()
        .child(chat.name.clone());
    let repo = text(TYPE_META, FAR_REPO)
        .line_height(relative(LINE))
        .max_w_full()
        .truncate()
        .child(chat.repo.clone());
    div()
        .id(ElementId::from(("chat-name", chat.id as usize)))
        .debug_selector(move || format!("chat-name-{number}"))
        .group(GROUP)
        .relative()
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(u(GAP))
        .p(u(PAD))
        .child(edge)
        .child(digit)
        .child(name)
        .when(!chat.repo.is_empty(), |d| d.child(repo))
}
