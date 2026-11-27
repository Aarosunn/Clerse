//! Section with a secondary label part (canvas-4 lanes: "Main thread  from turn 2").

use super::*;
use gpui::{ParentElement, SharedString};

/// Like [`section`], plus `detail` drawn after the label and count in hint grey. Fill the parent;
/// its last child should be [`section_fill`].
/// `dot_state` goes before the label (board columns); `inset` moves the head right (lanes leave
/// room for gutter lines).
pub fn section_with_detail(
    label: &str,
    count: Option<u32>,
    detail: Option<&str>,
    dot_state: DotState,
    inset: f32,
) -> Div {
    let mut head = div()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(17.))
        .mb(u(9.))
        .pl(u(6. + inset))
        .pr(u(6.))
        .children((dot_state != DotState::None).then(|| dot(dot_state)))
        .child(text(TYPE_LABEL + 0.5, TEXT_SECONDARY).child(SharedString::from(label.to_string())));
    if let Some(n) = count {
        head = head.child(mono(TYPE_META, TEXT_FAINT).child(SharedString::from(n.to_string())));
    }
    if let Some(d) = detail {
        head = head.child(text(TYPE_META, TEXT_FAINT).child(SharedString::from(d.to_string())));
    }
    div().flex().flex_col().child(head)
}
