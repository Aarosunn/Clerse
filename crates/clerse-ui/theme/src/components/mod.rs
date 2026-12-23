//! Component library. Plain builders and `RenderOnce` structs; no entities, no state: everything a
//! component shows comes in as an argument. All sizes go through [`tokens::u`] (rems) so components
//! zoom with the canvas; `px()` appears only for 1 px hairlines. Colours and fonts come from `tokens`.

mod about;
mod agent_look;
mod attempts;
mod basic;
mod blocks;
mod btw_list;
mod chat_switcher;
mod choice;
mod code;
mod composer;
mod content;
mod context_panel;
mod controls;
mod diff;
mod frame;
mod hit_zones;
mod image_view;
mod left_popup;
mod list;
mod long_rows;
mod markdown;
mod md_table;
mod menu;
mod menu_shell;
mod message_actions;
mod mode_pill;
mod model_picker;
mod name_field;
mod path_text;
mod permission;
mod plan;
mod popover;
mod radial;
mod rail;
mod scrollbar;
mod section;
mod sheet;
mod shell;
mod side_list;
mod side_mark;
mod stack;
mod suggest;
mod tab;
mod tab_row;
mod thin_scroll;
mod tools_panel;
mod tooltip;
mod trail;
mod views_list;
mod views_window;
mod whole_text;
mod window;
mod window_head;

pub use about::*;
pub use agent_look::*;
pub use attempts::*;
pub use basic::*;
pub use blocks::*;
pub use btw_list::*;
pub use chat_switcher::*;
pub use choice::*;
pub use code::*;
pub use composer::*;
pub use content::*;
pub use context_panel::*;
pub use controls::*;
pub use diff::*;
pub use frame::*;
pub use hit_zones::*;
pub use image_view::*;
pub use left_popup::*;
pub use list::*;
pub use long_rows::*;
pub use markdown::*;
pub use menu::*;
pub use menu_shell::*;
pub use message_actions::*;
pub use mode_pill::*;
pub use model_picker::*;
pub use name_field::*;
pub use permission::*;
pub use plan::*;
pub use popover::*;
pub use radial::*;
pub use rail::*;
pub use scrollbar::*;
pub use section::*;
pub use sheet::*;
pub use shell::*;
pub use side_list::*;
pub use side_mark::*;
pub use stack::*;
pub use suggest::*;
pub use tab::*;
pub use tab_row::*;
pub use thin_scroll::*;
pub use tools_panel::*;
pub use tooltip::*;
pub use trail::*;
pub use views_list::*;
pub use views_window::*;
pub use window::*;

use crate::tokens::*;
use gpui::{Div, FontWeight, Styled, div, relative};

/// The height of a line of text, a multiple of its size.
const LINE: f32 = 1.25;

/// A div that lays out text in the UI font: `size` in design px, `c` a token colour.
pub fn text(size: f32, c: u32) -> Div {
    div()
        .font_family(ui_font())
        .text_size(u(size))
        .line_height(relative(LINE))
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
