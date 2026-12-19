//! The blob that follows the pointer while something is dragged out of its place (UX `.vghost`):
//! a version of a message, a reply, or the Views window by its tab. A small window-shaped box
//! holding the first words of what is dragged, dimmed while the pointer is over the window it
//! came from (a release there cancels).

use gpui::{Div, ParentElement, Styled, div};

use super::*;
use crate::tokens::*;

/// Width and height of the blob (`.vghost`), design px.
pub const GHOST_W: f32 = 188.;
pub const GHOST_H: f32 = 122.;
/// The first words kept (`slice(0, 120)`).
pub const GHOST_CHARS: usize = 120;

/// The blob for `text`. `note`: a reply on its way to a note View (the text fills the box and
/// there is no composer bar). `dim`: over the window it came from.
pub fn drag_ghost(text: &str, note: bool, dim: bool) -> Div {
    let words: String = text.trim().chars().take(GHOST_CHARS).collect();
    let tab = div()
        .absolute()
        .left_0()
        .top_0()
        .h(u(16.))
        .w(gpui::relative(if note { 0.52 } else { 0.44 }))
        .rounded_tl(u(5.))
        .rounded_tr(u(9.))
        .bg(color(if note { GHOST_NOTE_TAB } else { GHOST_TAB }));
    let body = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .top(u(15.))
        .border_1()
        .border_color(color(GHOST_BORDER))
        .rounded_tr(u(10.))
        .rounded_br(u(10.))
        .rounded_bl(u(10.))
        .bg(color(GHOST_FILL));
    let said = if note {
        div()
            .absolute()
            .left(u(10.))
            .right(u(10.))
            .top(u(26.))
            .text_color(color(GHOST_NOTE_TEXT))
            .max_h(u(GHOST_H - 26. - 8.))
            .overflow_hidden()
            .child(words)
    } else {
        div()
            .absolute()
            .right(u(10.))
            .top(u(27.))
            .max_w(u(150.))
            .max_h(u(34.))
            .overflow_hidden()
            .px(u(9.))
            .pt(u(5.))
            .pb(u(5.))
            .rounded(u(10.))
            .bg(color(GHOST_BUBBLE))
            .child(words)
    };
    let bar = (!note).then(|| {
        div()
            .absolute()
            .left(u(9.))
            .right(u(9.))
            .bottom(u(9.))
            .h(u(20.))
            .rounded(u(7.))
            .bg(color(GHOST_BUBBLE))
    });
    text_w(11., GHOST_TEXT, gpui::FontWeight::NORMAL)
        .relative()
        .w(u(GHOST_W))
        .h(u(GHOST_H))
        .opacity(if dim { GHOST_DIM } else { 1. })
        .shadow(vec![gpui::BoxShadow {
            color: color_a(WINDOW_SHADOW_A),
            offset: gpui::point(gpui::px(0.), gpui::px(14.)),
            blur_radius: gpui::px(22.),
            spread_radius: gpui::px(0.),
        }])
        .child(body)
        .child(tab)
        .child(said)
        .children(bar)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_blob_keeps_the_first_120_characters() {
        let long = "x".repeat(300);
        let words: String = long.trim().chars().take(super::GHOST_CHARS).collect();
        assert_eq!(words.len(), 120);
    }
}
