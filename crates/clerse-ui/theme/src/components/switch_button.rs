use gpui::{
    Div, InteractiveElement, MouseButton, ParentElement, Stateful, StatefulInteractiveElement,
    Styled, div, relative,
};

use super::*;

const TIP: &str = "Turn into math or back to text (Ctrl+Shift+M)";

pub fn switch_button(name: &'static str) -> Stateful<Div> {
    div()
        .id("switch-math")
        .debug_selector(|| "switch-math".into())
        .px(u(8.))
        .py(u(3.))
        .rounded(u(6.))
        .bg(color(WINDOW_RAISED))
        .border_1()
        .border_color(color(WINDOW_HAIRLINE))
        .cursor_pointer()
        .hover(|s| s.bg(color(hover_fill(WINDOW_RAISED))))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .tooltip(text_tip(TIP))
        .child(text(TYPE_META, TEXT).line_height(relative(1.3)).child(name))
}
