//! The clickable wrapper of a menu row.

use super::*;
use gpui::{Div, ElementId, InteractiveElement, Stateful, Styled, div};

/// The wrapper that makes a menu row clickable: pointer cursor and a one-step-lighter fill on
/// hover (the row's own fill, when it has one, stays on top). Add `.on_click(..)` and the row as
/// the child. At rest it is invisible: full width, no fill, no padding.
pub fn hit(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex_none()
        .rounded(u(8.))
        .cursor_pointer()
        .hover(|s| s.bg(color(MENU_HOVER)))
}

/// Hover fill of a menu row on the card (`MENU_CARD`): one step lighter, the grey pill.
pub const MENU_HOVER: u32 = PILL;
