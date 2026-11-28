//! Clerse design system: colour and size tokens, bundled fonts, shape painters.
//!
//! Source of truth is `design/HANDOFF.md`. Rule: no colour or font literal anywhere else in the
//! workspace UI code; everything comes from `tokens`. Sizes go through `tokens::u` (rems) so the
//! canvas can zoom by overriding the rem size.

pub mod components;
pub mod fonts;
pub mod gallery;
pub mod icons;
pub mod mark;
// Generated coordinates: some happen to read like pi fractions, which clippy takes for constants.
#[allow(clippy::approx_constant)]
pub mod mark_data;
pub mod motion;
pub mod shapes;
pub mod tokens;

pub use icons::{Assets, Icon, icon};
/// Call once at startup, before opening a window: registers the bundled fonts. The app must also be
/// built with `Application::new().with_assets(clerse_theme::Assets)` so icons (`svg()`) resolve.
pub fn init(cx: &mut gpui::App) {
    fonts::register(cx);
}
