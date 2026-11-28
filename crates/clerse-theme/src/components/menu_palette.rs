//! Palette overlay (misc-5) pieces sampled from the mockup: panel border, input row with chip and
//! `esc` keycap, and the settings sheet shadow (misc-7). Colours sampled from the mockups.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{IntoElement, ParentElement, SharedString, Styled, div};

pub const PALETTE_BORDER: u32 = 0x3A3836;
pub const PALETTE_DIVIDER: u32 = 0x2C2B2A;
pub const PALETTE_CHIP_FILL: u32 = 0x2D2C2A;
pub const PALETTE_CHIP_BORDER: u32 = 0x3E3C39;
/// Text on the accent cursor row (mockup samples).
pub const ON_ACCENT_LABEL: u32 = 0xF7EEEA;
pub const ON_ACCENT_MATCH: u32 = 0xFFFFFF;
pub const ON_ACCENT_HINT: u32 = 0xD9C0B8;
pub const ON_ACCENT_KEY: u32 = 0xE8DBD7;

/// Palette panel with the mockup's border.
pub fn palette_panel_m(width: f32) -> Div {
    div()
        .w(u(width))
        .flex()
        .flex_col()
        .rounded(u(14.))
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(PALETTE_BORDER))
        .shadow(window_shadow())
        .overflow_hidden()
}

/// Input row: context chip, text slot, 30 x 15.5 `esc` keycap.
pub fn palette_input_row_m(chip_icon: Icon, chip: &str, slot: impl IntoElement) -> Div {
    div()
        .h(u(58.))
        .pl(u(10.))
        .pr(u(16.))
        .flex()
        .items_center()
        .gap(u(14.))
        .border_b_1()
        .border_color(color(PALETTE_DIVIDER))
        .child(
            div()
                .flex_none()
                .h(u(28.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(7.))
                .rounded(u(7.))
                .bg(color(PALETTE_CHIP_FILL))
                .border_1()
                .border_color(color(PALETTE_CHIP_BORDER))
                .child(icon(chip_icon, u(13.), color(TEXT_SECONDARY)))
                .child(
                    text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(chip.to_string())),
                ),
        )
        .child(div().flex_1().min_w_0().child(slot))
        .child(
            mono(11., TEXT_HINT)
                .w(u(30.))
                .h(u(15.5))
                .mt(u(5.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(4.5))
                .border_1()
                .border_color(color(KEYCAP_BORDER))
                .child("esc"),
        )
}

/// Soft shadow of the settings sheet: ~30 px blur, 50% black, slight drop.
pub fn sheet_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(0x00000080),
        offset: gpui::point(gpui::px(0.), gpui::px(8.)),
        blur_radius: gpui::px(30.),
        spread_radius: gpui::px(0.),
    }]
}

/// Keycap on the accent cursor row: light outline, light label.
pub fn kbd_on_accent(label: impl Into<SharedString>) -> Div {
    mono(TYPE_KEYCAP, ON_ACCENT_KEY)
        .h(u(18.))
        .min_w(u(18.))
        .px(u(4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(4.5))
        .flex_none()
        .border_1()
        .border_color(color(TEXT_SECONDARY))
        .child(label.into())
}
