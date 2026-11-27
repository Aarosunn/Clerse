//! Clerse design system: colour and size tokens, bundled fonts, shape painters.
//!
//! Source of truth is `design/HANDOFF.md`. Rule: no colour or font literal anywhere else in the
//! workspace UI code; everything comes from `tokens`. Sizes go through `tokens::u` (rems) so the
//! canvas can zoom by overriding the rem size.

pub mod fonts;
pub mod shapes;
pub mod tokens;

/// Call once at startup, before opening a window: registers the bundled fonts.
pub fn init(cx: &mut gpui::App) {
    fonts::register(cx);
}
