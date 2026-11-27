//! Modal surfaces over the canvas: scrim, palette-style panel with one input row and key hints
//! (misc-5), and a plain key-help sheet.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{IntoElement, ParentElement, SharedString, Styled, div};

/// Dims everything behind a modal; fill the window with it.
pub fn scrim() -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(color_a(SCRIM_A))
}

/// The palette panel (misc-5): `width` design px, centred by the caller.
pub fn palette_panel(width: f32) -> Div {
    div()
        .w(u(width))
        .flex()
        .flex_col()
        .rounded(u(14.))
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .shadow(window_shadow())
        .overflow_hidden()
}

/// The input row: a context chip (icon + label), the text slot, an `esc` keycap.
pub fn palette_input_row(chip_icon: Icon, chip: &str, slot: impl IntoElement) -> Div {
    div()
        .h(u(58.))
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .border_b_1()
        .border_color(color(WINDOW_HAIRLINE))
        .child(
            div()
                .flex_none()
                .h(u(28.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(7.))
                .rounded(u(7.))
                .bg(color(CONTROL_FILL))
                .border_1()
                .border_color(color(CONTROL_BORDER))
                .child(icon(chip_icon, u(13.), color(TEXT_SECONDARY)))
                .child(
                    text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(chip.to_string())),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(ui_font())
                .text_size(u(TYPE_CONTROL_LARGE + 2.))
                .text_color(color(TEXT))
                .child(slot),
        )
        .child(kbd("esc"))
}

/// Footer of key hints: (keycap, what it does) pairs, left to right.
pub fn palette_footer(hints: &[(&str, &str)]) -> Div {
    div()
        .h(u(36.))
        .px(u(16.))
        .flex()
        .items_center()
        .gap(u(18.))
        .border_t_1()
        .border_color(color(WINDOW_HAIRLINE))
        .children(hints.iter().map(|(k, what)| {
            div()
                .flex()
                .items_center()
                .gap(u(7.))
                .child(kbd(SharedString::from(k.to_string())))
                .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(what.to_string())))
        }))
}

/// One key-help row: keycaps, then what they do.
pub fn help_row(keys: &str, what: &str) -> Div {
    div()
        .h(u(26.))
        .px(u(18.))
        .flex()
        .items_center()
        .gap(u(14.))
        .child(
            div().w(u(120.)).flex_none().flex().gap(u(4.)).children(
                keys.split(' ')
                    .map(|k| kbd(SharedString::from(k.to_string()))),
            ),
        )
        .child(text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(what.to_string())))
}

/// Section label inside a sheet ("Thread", "Canvas").
pub fn sheet_label(t: &str) -> Div {
    text(TYPE_META, TEXT_HINT)
        .px(u(18.))
        .pt(u(10.))
        .pb(u(4.))
        .child(SharedString::from(t.to_string()))
}
