use super::*;
use gpui::{
    App, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div,
};
use std::rc::Rc;

pub struct ViewsRow {
    pub name: SharedString,
    pub state: SharedString,
    pub lit: bool,
    pub dim: bool,
}

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub fn views_list(
    rows: Vec<ViewsRow>,
    empty: &'static str,
    agent: AgentLook,
    on_row: RowHandler,
    on_close: PanelHandler,
) -> Div {
    let head = list_head(
        "Views",
        "views-close",
        "Close the Views list",
        agent,
        on_close,
    );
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
            .hover(move |s| s.bg(color(agent.grey(CHAT_RAISED))))
            .child(
                div()
                    .flex_none()
                    .size(u(8.))
                    .rounded_full()
                    .bg(color(if r.lit {
                        VIEWS_DOT_OPEN
                    } else {
                        agent.grey(VIEWS_DOT_IDLE)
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
        .child(list_rows("views-list", list, none.then_some(empty)))
}

pub(super) fn list_rows(
    id: &'static str,
    rows: impl IntoIterator<Item = impl gpui::IntoElement>,
    none: Option<&'static str>,
) -> impl gpui::IntoElement {
    let none = none.map(|word| {
        text(TYPE_LABEL, TEXT_PLACEHOLDER)
            .whitespace_normal()
            .px(u(8.))
            .py(u(10.))
            .child(word)
    });
    let list = div()
        .id(id)
        .flex()
        .flex_col()
        .gap(u(2.))
        .min_h_0()
        .overflow_y_scroll()
        .children(rows)
        .children(none);
    super::scroll_list(gpui::SharedString::from(format!("{id}-thumb")), div(), list)
}

pub(super) fn list_head(
    tag: &'static str,
    id: &'static str,
    tip: &'static str,
    agent: AgentLook,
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
                .hover(move |s| s.bg(color(agent.grey(LEFT_POPUP_X_HOVER))))
                .child(close_x(TEXT_PLACEHOLDER, id))
                .tooltip(text_tip(tip))
                .on_click(move |_, w, cx| on_close(w, cx)),
        )
}
