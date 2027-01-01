mod about;
mod agent_look;
mod agent_talk;
mod answer_places;
mod attempts;
mod basic;
mod blocks;
mod btw_list;
mod bulge;
mod chat_switcher;
mod choice;
mod code;
mod command_steps;
mod composer;
mod content;
mod context_panel;
mod controls;
mod copies;
mod copy_foot;
mod diff;
mod drawn_texts;
mod error_words;
mod far_chat;
mod figure_block;
mod folders;
mod formula;
mod frame;
mod hit_zones;
mod image_view;
mod later;
mod left_popup;
mod link;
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
mod new_parts;
mod number_field;
mod outside;
mod over_words;
mod path_text;
mod perm_command;
mod perm_steps;
mod permission;
mod pill_bar;
mod plan;
mod popover;
mod qr;
mod radial;
mod rail;
mod remote;
mod reply_formula;
mod scrollbar;
mod section;
mod section_grips;
mod sheet;
mod shell;
mod side_list;
mod side_mark;
mod stack;
mod suggest;
mod switch_button;
mod tab;
mod tab_row;
mod terminal_card;
mod terminal_screen;
mod text_panel;
mod thin_scroll;
mod toggle;
mod tools_panel;
mod tooltip;
mod trail;
mod views_list;
mod views_window;
mod waits;
mod whole_text;
mod window;
mod window_head;

pub use about::*;
pub use agent_look::*;
pub use agent_talk::*;
pub use attempts::*;
pub use basic::*;
pub use blocks::*;
pub use btw_list::*;
pub use bulge::*;
pub use chat_switcher::*;
pub use choice::*;
pub use code::*;
pub use command_steps::*;
pub use composer::*;
pub use content::*;
pub use context_panel::*;
pub use controls::*;
pub use copies::*;
pub use copy_foot::*;
pub use diff::*;
pub use drawn_texts::*;
pub use far_chat::*;
pub use figure_block::*;
pub use folders::*;
pub use formula::*;
pub use frame::*;
pub use hit_zones::*;
pub use image_view::*;
pub use later::*;
pub use left_popup::*;
pub use link::*;
pub use list::*;
pub use long_rows::*;
pub use markdown::*;
pub use menu::*;
pub use menu_shell::*;
pub use message_actions::*;
pub use mode_pill::*;
pub use model_picker::*;
pub use name_field::*;
pub use new_parts::*;
pub use number_field::*;
pub use outside::*;
pub use perm_command::*;
pub use perm_steps::*;
pub use permission::*;
pub use pill_bar::*;
pub use plan::*;
pub use popover::*;
pub use qr::Qr;
pub use radial::*;
pub use rail::*;
pub use remote::*;
pub use reply_formula::*;
pub use scrollbar::*;
pub use section::*;
pub use section_grips::*;
pub use sheet::*;
pub use shell::*;
pub use side_list::*;
pub use side_mark::*;
pub use stack::*;
pub use suggest::*;
pub use switch_button::*;
pub use tab::*;
pub use tab_row::*;
pub use terminal_card::*;
pub use terminal_screen::*;
pub use text_panel::*;
pub use thin_scroll::*;
pub use toggle::*;
pub use tools_panel::*;
pub use tooltip::*;
pub use trail::*;
pub use views_list::*;
pub use views_window::*;
pub use waits::*;
pub use window::*;
pub use window_head::TextShown;

use crate::tokens::*;
pub use answer_places::NotesPlace;
use answer_places::{AnswerRow, clear_of_answers};
use gpui::{Div, FontWeight, Styled, div, relative};

const LINE: f32 = 1.25;

pub fn text(size: f32, c: u32) -> Div {
    div()
        .font_family(ui_font())
        .text_size(u(size))
        .line_height(relative(LINE))
        .text_color(color(c))
        .whitespace_nowrap()
}

pub fn mono(size: f32, c: u32) -> Div {
    text(size, c).font_family(mono_font())
}

pub fn text_w(size: f32, c: u32, weight: FontWeight) -> Div {
    text(size, c).font_weight(weight)
}
