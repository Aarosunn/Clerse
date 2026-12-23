use super::*;
use gpui::{Div, ElementId, InteractiveElement, Stateful, Styled, div};

/// The clickable box of a menu row: put the row in it and add `.on_click(..)`.
pub fn hit(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex_none()
        .rounded(u(8.))
        .cursor_pointer()
        .hover(|s| s.bg(color(MENU_HOVER)))
}

pub const MENU_HOVER: u32 = PILL;
