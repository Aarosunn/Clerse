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
#[expect(clippy::approx_constant, reason = "generated outline points")]
pub mod mark_data;
mod mark_look;
pub mod motion;
pub mod shapes;
pub mod sprig;
pub mod tokens;

pub use icons::{Assets, Icon, icon};
pub fn init(cx: &mut gpui::App) {
    fonts::register(cx);
}
