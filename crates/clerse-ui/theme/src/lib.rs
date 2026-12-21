//! Clerse design system: colour and size tokens, bundled fonts, shape painters.
//!
//! Source of truth for values is `tokens` (first taken from the 2026-11-27 design handoff and the
//! early mockups, which are in git history at tag `pre-restructure-2026-12-20`; the visual source
//! is now `docs/artifact/`). Rule: no colour or font literal anywhere else in the workspace UI
//! code; everything comes from `tokens`. Sizes go through `tokens::u` (rems) so the canvas can
//! zoom by overriding the rem size.
//!
//! Design rules:
//! - Accent: solid accent appears once per screen, on the one selected thing; anything else that
//!   needs emphasis uses a lighter grey, an outline or a small mark.
//! - Type: Geist for the interface, Geist Mono for paths, times, commands and code.
//! - Avoid (tried and rejected): orange fills or large frame-coloured shelves, glows and gradient
//!   highlights, dashed lines or circles at line ends, free bezier connections (boxy lines with
//!   rounded corners instead), terminal / traffic-light looks, two controls for one job, numbers
//!   that don't help a decision, canvas styling inside the Hub.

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
