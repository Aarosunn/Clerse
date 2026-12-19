//! The inline permission card: its options, timeout label, and the reply box.

use super::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

/// One decision of a permission card.
pub struct PermOption {
    pub key: SharedString,
    pub label: SharedString,
    pub kind: ButtonKind,
    /// Unused since the gate review (every option label is TEXT_SECONDARY); remove with the next API pass.
    pub muted: bool,
}

/// "Allow Claude to run this command?": title with the time left, the command, then the options.
/// The options are drawn only: the keys answer.
pub fn permission_card(
    title: &str,
    command: &str,
    time_left: &str,
    options: Vec<PermOption>,
    preview: Option<AnyElement>,
) -> Div {
    let buttons = options
        .into_iter()
        .map(|o| button(o.label, o.kind).key(o.key).into_any_element())
        .collect();
    permission_card_with(title, command, time_left, buttons, preview)
}

/// Whether a permission card's countdown is urgent (red at 10 s or less, M34).
pub fn perm_timeout_soon(seconds_left: u32) -> bool {
    seconds_left <= 10
}

/// The permission card's countdown label (M34, artifact `times out in Ns`).
pub fn perm_timeout_label(seconds_left: u32) -> String {
    format!("times out in {seconds_left}s")
}

/// [`permission_card`] with the caller's own option buttons (the canvas card's can be clicked).
pub fn permission_card_with(
    title: &str,
    command: &str,
    time_left: &str,
    buttons: Vec<AnyElement>,
    preview: Option<AnyElement>,
) -> Div {
    permission_card_with_soon(title, command, time_left, false, buttons, preview)
}

/// Compact inline keycap + label button for a permission card (UX `.tperm-keys button`).
pub fn perm_key_button(
    id: impl Into<ElementId>,
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (kbg, kfg) = if primary {
        (ACCENT, WINDOW)
    } else {
        (PILL, TEXT)
    };
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap(u(5.))
        .pl(u(3.))
        .pr(u(7.))
        .py(u(3.))
        .rounded(u(7.))
        .cursor_pointer()
        .hover(|s| s.bg(color(WINDOW)))
        .on_click(on_click)
        .child(
            div()
                .min_w(u(19.))
                .h(u(19.))
                .px(u(4.))
                .rounded(u(5.))
                .bg(color(kbg))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    mono(TYPE_META, kfg)
                        .font_weight(WEIGHT_SEMIBOLD)
                        .child(key.into()),
                ),
        )
        .child(
            text(TYPE_META, TEXT_SECONDARY)
                .whitespace_nowrap()
                .child(label.into()),
        )
}

/// Inline header row of a permission card (UX `.tperm-q`): `"Claude wants to run <cmd>"` + countdown.
fn perm_header(title: &str, command: &str, time_left: &str, soon: bool) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_x(u(6.))
                .gap_y(u(3.))
                .child(
                    text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM)
                        .whitespace_nowrap()
                        .child(SharedString::from(title.to_string())),
                )
                .when(!command.is_empty(), |d| {
                    d.child(
                        mono(TYPE_META, TEXT)
                            .px(u(6.))
                            .py(u(2.))
                            .rounded(u(4.))
                            .bg(color(WINDOW))
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(command.to_string())),
                    )
                }),
        )
        .when(!time_left.is_empty(), |d| {
            d.child(
                mono(TYPE_META, if soon { DANGER } else { TEXT_HINT })
                    .flex_none()
                    .whitespace_nowrap()
                    .child(SharedString::from(time_left.to_string())),
            )
        })
}

/// [`permission_card_with`] with an urgent flag that colours the countdown red (M34).
pub fn permission_card_with_soon(
    title: &str,
    command: &str,
    time_left: &str,
    soon: bool,
    buttons: Vec<AnyElement>,
    preview: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .px(u(13.))
        .py(u(11.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .rounded(u(9.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(perm_header(title, command, time_left, soon))
        .children(preview)
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_x(u(6.))
                .gap_y(u(4.))
                .children(buttons),
        )
}

/// [`permission_card_with_soon`] with the inline deny-reason box open instead of the option buttons (M36).
#[allow(clippy::too_many_arguments)]
pub fn permission_card_reply(
    title: &str,
    command: &str,
    time_left: &str,
    soon: bool,
    preview: Option<AnyElement>,
    input: AnyElement,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
    on_send: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let reply_box = div()
        .debug_selector(|| "perm-reply-box".into())
        .flex()
        .flex_col()
        .gap(u(8.))
        .child(
            div()
                .px(u(11.))
                .py(u(8.))
                .rounded(u(8.))
                .bg(color(WINDOW))
                .border_1()
                .border_color(color(ACCENT_OUTLINE))
                .font_family(ui_font())
                .text_size(u(TYPE_BODY))
                .text_color(color(TEXT))
                .child(input),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(
                    text(TYPE_KEYCAP, TEXT_HINT)
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child("Enter sends the reply and denies \u{b7} Esc backs out"),
                )
                .child(
                    button("Back", ButtonKind::Secondary)
                        .on_click("perm-reply-back", move |_, w, cx| on_back(w, cx)),
                )
                .child(
                    button("Send and deny", ButtonKind::Warm)
                        .on_click("perm-reply-send", move |_, w, cx| on_send(w, cx)),
                ),
        );
    div()
        .w_full()
        .px(u(13.))
        .py(u(11.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .rounded(u(9.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(perm_header(title, command, time_left, soon))
        .children(preview)
        .child(reply_box)
}
