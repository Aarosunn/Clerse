//! Menu list rows, sidebar rows and the status line.

use super::*;
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Stateful, Styled, Window, div,
};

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

/// How a [`ListRow`] looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Hairline divider below, nothing else.
    Plain,
    /// No divider, no fill (sidebar items).
    Bare,
    /// The cursor: solid accent, near-white text. One per screen.
    Cursor,
    /// Marked with `space`: 2 px left bar, warm tint.
    Marked,
    /// Current sidebar item: a grey pill, not orange.
    Current,
}

/// A row of cells: `child(...)` each cell. `indent` indents a branch thread under its parent.
#[derive(IntoElement)]
pub struct ListRow {
    kind: RowKind,
    height: f32,
    indent: u32,
    children: Vec<AnyElement>,
}

pub fn list_row(kind: RowKind) -> ListRow {
    ListRow {
        kind,
        height: 40.,
        indent: 0,
        children: vec![],
    }
}

impl ListRow {
    pub fn indent(mut self, levels: u32) -> Self {
        self.indent = levels;
        self
    }
    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }
}

impl ParentElement for ListRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ListRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let base = text(TYPE_LABEL, TEXT_SECONDARY)
            .w_full()
            .h(u(self.height))
            .pl(u(14. + 18. * self.indent as f32))
            .pr(u(14.))
            .flex()
            .items_center()
            .gap(u(12.))
            .flex_none();
        match self.kind {
            RowKind::Plain => base
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .children(self.children),
            RowKind::Bare => base.children(self.children),
            RowKind::Cursor => base
                .rounded(u(8.))
                .bg(color(ACCENT))
                .text_color(color(TEXT))
                .children(self.children),
            RowKind::Marked => base
                .bg(color(MARKED_TINT))
                .border_l(u(2.))
                .border_color(color(ACCENT_OUTLINE))
                .pl(u(12. + 18. * self.indent as f32))
                .children(self.children),
            RowKind::Current => base
                .rounded(u(8.))
                .bg(color(PILL))
                .text_color(color(TEXT))
                .children(self.children),
        }
    }
}

/// Status line: location, position, sort, then key hints at the right. Each hint is
/// `(keys, action)`; `keys` may hold several space-separated keys ("j k", "y a n").
pub fn status_line(location: &str, position: &str, sort: &str, hints: &[(&str, &str)]) -> Div {
    let hint = |(k, a): &(&str, &str)| {
        div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(
                div().flex().items_center().gap(u(3.)).children(
                    k.split_whitespace()
                        .map(|k| kbd(SharedString::from(k.to_string()))),
                ),
            )
            .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(a.to_string())))
    };
    div()
        .w_full()
        .h(u(36.))
        .px(u(20.))
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(color(STATUS_RULE))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(16.))
                .child(
                    text_w(TYPE_META, TEXT, WEIGHT_MEDIUM)
                        .child(SharedString::from(location.to_string())),
                )
                .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(position.to_string())))
                .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(sort.to_string()))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(18.))
                .children(hints.iter().map(hint)),
        )
}
