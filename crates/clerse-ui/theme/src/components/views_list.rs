//! The Views list's body (the left popup naming every View of a chat).

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div,
};
use std::rc::Rc;

/// One row of the Views list: the View's name and state word, and its dot and name's look.
pub struct ViewsRow {
    pub name: SharedString,
    pub state: SharedString,
    /// The dot is lit (an open View).
    pub lit: bool,
    /// The name is dimmed (a closed View).
    pub dim: bool,
}

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The body of the Views list's left popup (artifact `.vlib`: `.cside-head`, `.vl-list`,
/// `.vl-r`): a "Views" tag and a close x, then one row per View (dot, name, state); a click on a
/// row calls `on_row` with its index. `empty` shows instead of rows when there are none.
pub fn views_list(
    rows: Vec<ViewsRow>,
    empty: &'static str,
    on_row: RowHandler,
    on_close: PanelHandler,
) -> Div {
    let head = list_head("Views", "views-close", "Close the Views list", on_close);
    let none = rows.is_empty();
    let list = rows.into_iter().enumerate().map(|(i, r)| {
        let on = on_row.clone();
        div()
            .id(("views-row", i))
            .debug_selector(move || format!("views-row-{i}"))
            .flex()
            .items_center()
            .gap(u(9.))
            .px(u(8.))
            .py(u(7.))
            .rounded(u(8.))
            .cursor_pointer()
            .hover(|s| s.bg(color(WINDOW_RAISED)))
            .child(
                div()
                    .flex_none()
                    .size(u(8.))
                    .rounded_full()
                    .bg(color(if r.lit {
                        VIEWS_DOT_OPEN
                    } else {
                        VIEWS_DOT_IDLE
                    })),
            )
            .child(
                text_w(
                    VIEWS_ROW_TEXT,
                    if r.dim { TEXT_PLACEHOLDER } else { TEXT },
                    WEIGHT_SEMIBOLD,
                )
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(r.name),
            )
            .child(text(TYPE_META, TEXT_PLACEHOLDER).flex_none().child(r.state))
            .on_click(move |_, w, cx| on(i, w, cx))
    });
    div()
        .flex()
        .flex_col()
        .gap(u(LEFT_POPUP_GAP))
        .child(head)
        .child(super::scroll_list(
            "views-list-thumb",
            div(),
            div()
                .id("views-list")
                .flex()
                .flex_col()
                .gap(u(2.))
                .min_h_0()
                .overflow_y_scroll()
                .children(list)
                .when(none, |d| {
                    d.child(
                        text(TYPE_LABEL, TEXT_PLACEHOLDER)
                            .whitespace_normal()
                            .px(u(8.))
                            .py(u(10.))
                            .child(empty),
                    )
                }),
        ))
}

/// The head of a list in the left popup: its tag and a close x, `id` for tests.
pub(super) fn list_head(
    tag: &'static str,
    id: &'static str,
    tip: &'static str,
    on_close: PanelHandler,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(10.))
        .child(
            text_w(TYPE_LEFT_POPUP_TAG, TEXT, WEIGHT_BOLD)
                .flex_1()
                .child(tag),
        )
        .child(
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex()
                .items_center()
                .justify_center()
                .size(u(22.))
                .rounded(u(5.))
                .cursor_pointer()
                .group(id)
                .hover(|s| s.bg(color(LEFT_POPUP_X_HOVER)))
                .child(
                    icon(Icon::X, u(14.), color(TEXT_PLACEHOLDER))
                        .group_hover(id, |s| s.text_color(color(TEXT))),
                )
                .tooltip(text_tip(tip))
                .on_click(move |_, w, cx| on_close(w, cx)),
        )
}
