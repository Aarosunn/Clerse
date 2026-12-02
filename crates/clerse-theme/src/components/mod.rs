//! Component library. Plain builders and `RenderOnce` structs; no entities, no state: everything a
//! component shows comes in as an argument. All sizes go through [`tokens::u`] (rems) so components
//! zoom with the canvas; `px()` appears only for 1 px hairlines. Colours and fonts come from `tokens`.

mod basic;
mod composer;
mod content;
mod controls;
mod diff;
mod frame;
mod list;
mod markdown;
mod menu;
mod menu_organize;
mod menu_palette;
mod menu_settings;
mod menu_shell;
mod popover;
mod radial;
mod rail;
mod section_head;
mod sheet;
mod stack;
mod tab;
mod views_panel;
mod window;

pub use basic::*;
pub use composer::*;
pub use content::*;
pub use controls::*;
pub use diff::*;
pub use frame::*;
pub use list::*;
pub use markdown::*;
pub use menu::*;
pub use menu_organize::*;
pub use menu_palette::*;
pub use menu_settings::*;
pub use menu_shell::*;
pub use popover::*;
pub use radial::*;
pub use rail::*;
pub use section_head::*;
pub use sheet::*;
pub use stack::*;
pub use tab::*;
pub use views_panel::*;
pub use window::*;

use crate::tokens::*;
use gpui::{Div, FontWeight, Styled, div, relative};

/// A div that lays out text in the UI font: `size` in design px, `c` a token colour.
pub fn text(size: f32, c: u32) -> Div {
    div()
        .font_family(ui_font())
        .text_size(u(size))
        .line_height(relative(1.25))
        .text_color(color(c))
        .whitespace_nowrap()
}

/// Like [`text`] in Geist Mono (paths, times, commands, keycaps, numbers-as-data).
pub fn mono(size: f32, c: u32) -> Div {
    text(size, c).font_family(mono_font())
}

/// [`text`] at a given weight.
pub fn text_w(size: f32, c: u32, weight: FontWeight) -> Div {
    text(size, c).font_weight(weight)
}
