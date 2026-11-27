//! Section with a secondary label part (canvas-4 lanes: "Main thread  from turn 2").

use super::*;
use gpui::{ParentElement, SharedString};

/// Like [`section`], plus `detail` drawn after the label and count in hint grey. Fill the parent;
/// its last child should be [`section_fill`].
pub fn section_with_detail(label: &str, count: Option<u32>, detail: Option<&str>) -> Div {
    let mut head = div()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(17.))
        .mb(u(9.))
        .px(u(6.))
        .child(text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(label.to_string())));
    if let Some(n) = count {
        head = head.child(mono(TYPE_META, TEXT_HINT).child(SharedString::from(n.to_string())));
    }
    if let Some(d) = detail {
        head = head.child(text(TYPE_META, TEXT_HINT).child(SharedString::from(d.to_string())));
    }
    div().flex().flex_col().child(head)
}
