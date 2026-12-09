//! A chat's description row (`.cdesc`, `artifact/index.html:5156-5168`): one line above the
//! messages, or, while it is being written, the field with its bar.

use std::rc::Rc;

use gpui::{AnyElement, App, Div, FontWeight, MouseButton, SharedString, Window, div, prelude::*};

use super::{text, text_w};
use crate::tokens::*;

/// What the form's button does when pressed.
pub type OnHand = Rc<dyn Fn(&mut Window, &mut App)>;

/// The read-only row: `label` clamped to one line (its newlines read as spaces, an ellipsis cuts
/// it), then the small `note` ("by Claude"). `empty`: the label is the invitation, dim and
/// underlined (the artifact's dotted underline; gpui draws a solid one). The caller makes it
/// clickable.
pub fn about_row(label: impl Into<SharedString>, empty: bool, note: Option<&str>) -> Div {
    let label: SharedString = label.into();
    let label = if label.contains('\n') {
        SharedString::from(label.replace('\n', " "))
    } else {
        label
    };
    let label = text(ABOUT_SIZE, if empty { TEXT_HINT } else { TEXT_PLACEHOLDER })
        .line_height(gpui::relative(ABOUT_LINE))
        .whitespace_nowrap()
        .line_clamp(1)
        .debug_selector(|| "about-text".to_string())
        .min_w_0()
        .flex_1()
        .overflow_hidden()
        .text_ellipsis()
        .cursor_pointer()
        .hover(|s| s.text_color(color(TEXT_SECONDARY)))
        .when(empty, |d| d.underline())
        .child(label);
    let row = div()
        .flex_none()
        .flex()
        .items_end()
        .gap(u(8.))
        .px(u(ABOUT_PAD_X))
        .pt(u(ABOUT_PAD_TOP))
        .child(label);
    match note {
        Some(n) => row.child(
            text(ABOUT_NOTE_SIZE, TEXT_HINT)
                .debug_selector(|| "about-note".to_string())
                .flex_none()
                .child(SharedString::from(n.to_string())),
        ),
        None => row,
    }
}

/// The row while it is written: the `editor` in its field, and under it the bar with the keys
/// (`keys`) and the "Let Claude write it" button.
pub fn about_form(editor: AnyElement, keys: &str, hand: &str, on_hand: OnHand) -> Div {
    let field = div()
        .w_full()
        .px(u(9.))
        .py(u(6.))
        .rounded(u(8.))
        .bg(color(ABOUT_FIELD_BG))
        .border_1()
        .border_color(color(TEXT_FAINT))
        .child(editor);
    let button = text_w(ABOUT_NOTE_SIZE, TEXT_SECONDARY, FontWeight::MEDIUM)
        .debug_selector(|| "about-hand".to_string())
        .line_height(gpui::relative(1.))
        .px(u(8.))
        .py(u(4.))
        .rounded(u(6.))
        .cursor_pointer()
        .hover(|s| s.bg(color(WINDOW_RAISED)))
        // Mouse down, not click: the field loses focus on the press, which would save the text
        // before the click arrived; the press is the request.
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_hand(w, cx);
        })
        .child(SharedString::from(hand.to_string()));
    let bar = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(10.))
        .child(text(ABOUT_NOTE_SIZE, TEXT_HINT).child(SharedString::from(keys.to_string())))
        .child(button);
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(u(6.))
        .px(u(ABOUT_PAD_X))
        .pt(u(ABOUT_PAD_TOP))
        .debug_selector(|| "about-form".to_string())
        .child(field)
        .child(bar)
}

/// The editor's least height: two rows of the row's type.
pub fn about_field_min_h() -> f32 {
    ABOUT_FIELD_ROWS * ABOUT_SIZE * ABOUT_LINE
}

/// The editor's most height, past which it scrolls: a few rows of the row's type.
pub fn about_field_max_h() -> f32 {
    ABOUT_FIELD_MAX_ROWS * ABOUT_SIZE * ABOUT_LINE
}
