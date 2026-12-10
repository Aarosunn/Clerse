//! The Views list's body and text tooltips.

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div,
};
use std::rc::Rc;

/// One row of the Views list: the View's name and state word, and its dot and name's look.
pub struct ViewsRow {
    pub name: SharedString,
    pub state: &'static str,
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
    let head = div()
        .flex()
        .items_center()
        .gap(u(10.))
        .child(
            text_w(TYPE_LEFT_POPUP_TAG, TEXT, WEIGHT_BOLD)
                .flex_1()
                .child("Views"),
        )
        .child(
            div()
                .id("views-close")
                .debug_selector(|| "views-close".to_string())
                .flex()
                .items_center()
                .justify_center()
                .size(u(22.))
                .rounded(u(5.))
                .cursor_pointer()
                .group("views-close")
                .hover(|s| s.bg(color(LEFT_POPUP_X_HOVER)))
                .child(
                    icon(Icon::X, u(14.), color(TEXT_PLACEHOLDER))
                        .group_hover("views-close", |s| s.text_color(color(TEXT))),
                )
                .tooltip(text_tip("Close the Views list"))
                .on_click(move |_, w, cx| on_close(w, cx)),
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
        .child(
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
                            .px(u(8.))
                            .py(u(10.))
                            .child(empty),
                    )
                }),
        )
}

/// A hover tooltip that shows `text` in full (a View tab's title cut by its ellipsis, a close
/// button's name).
pub fn text_tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| {
        let t = text.clone();
        gpui::AppContext::new(cx, |_| TextTip(t)).into()
    }
}

struct TextTip(SharedString);

impl gpui::Render for TextTip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "text-tip".to_string())
            .px(u(8.))
            .py(u(4.))
            .rounded(u(6.))
            .bg(color(WINDOW_RAISED))
            .border_1()
            .border_color(color(WINDOW_HAIRLINE))
            .child({
                let t = self.0.clone();
                // Tests find a tip by its text (`text-tip: <text>`).
                text(TYPE_LABEL, TEXT)
                    .debug_selector(move || format!("text-tip: {t}"))
                    .child(self.0.clone())
            })
    }
}
