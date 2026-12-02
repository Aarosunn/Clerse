//! The Views panel and text tooltips.

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div,
};
use std::rc::Rc;

/// One row of the Views panel: name, state word, and whether it is open (lit dot).
pub struct ViewsRow {
    pub name: SharedString,
    pub state: &'static str,
    pub open: bool,
}

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The Views panel (V010 §4 collection): a "Views" head with Tile and a close x, then one row per
/// View of the chat (dot, name, state); a click on a row opens that View.
pub fn views_panel(
    rows: Vec<ViewsRow>,
    on_row: RowHandler,
    on_tile: PanelHandler,
    on_close: PanelHandler,
) -> gpui::Stateful<Div> {
    let head = div()
        .flex()
        .items_center()
        .gap(u(10.))
        .child(
            div()
                .flex_1()
                .child(text_w(15., TEXT, WEIGHT_MEDIUM).child("Views")),
        )
        .child(
            div()
                .id("views-tile")
                .debug_selector(|| "views-tile".to_string())
                .px(u(10.))
                .py(u(3.))
                .rounded(u(7.))
                .bg(color(WINDOW_RAISED))
                .hover(|s| s.bg(color(hover_fill(WINDOW_RAISED))))
                .cursor_pointer()
                .child(text(TYPE_LABEL, TEXT).child("Tile"))
                .tooltip(text_tip_below("Tile the open Views beside the chat (g)"))
                .on_click(move |_, w, cx| on_tile(w, cx)),
        )
        .child(
            div()
                .id("views-close")
                .debug_selector(|| "views-close".to_string())
                .cursor_pointer()
                .group("views-close")
                .child(
                    icon(Icon::X, u(14.), color(TEXT_HINT))
                        .group_hover("views-close", |s| s.text_color(color(TEXT))),
                )
                .on_click(move |_, w, cx| on_close(w, cx)),
        );
    let empty = rows.is_empty();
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
                    .bg(color(if r.open {
                        VIEWS_DOT_OPEN
                    } else {
                        VIEWS_DOT_IDLE
                    })),
            )
            .child(
                text_w(
                    TYPE_BODY,
                    if r.state == "closed" { TEXT_HINT } else { TEXT },
                    WEIGHT_MEDIUM,
                )
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(r.name),
            )
            .child(text(TYPE_LABEL, TEXT_HINT).flex_none().child(r.state))
            .on_click(move |_, w, cx| on(i, w, cx))
    });
    div()
        .id("views-panel")
        .debug_selector(|| "views-panel".to_string())
        .w(u(VIEWS_PANEL_W))
        .flex()
        .flex_col()
        .gap(u(10.))
        .px(u(16.))
        .py(u(14.))
        .bg(color(WINDOW))
        .border_2()
        .border_color(color(WINDOW_HAIRLINE))
        .rounded(u(18.))
        .shadow(window_shadow())
        // A click inside never reaches the canvas behind it.
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(head)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .children(list)
                .when(empty, |d| {
                    d.child(
                        text(TYPE_LABEL, TEXT_HINT)
                            .child("No Views yet: click a file in a tool line"),
                    )
                }),
        )
}

/// A hover tooltip that shows `text` in full (a View tab's title cut by its ellipsis).
pub fn text_tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    tip(text.into(), 0.)
}

/// [`text_tip`] dropped below the pointer's row (gpui opens tips at the pointer), so it does not
/// cover the controls beside a button on that row (the Views panel's x, Verify B v4).
fn text_tip_below(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    tip(text.into(), 24.)
}

fn tip(text: SharedString, drop: f32) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    move |_, cx| {
        let t = text.clone();
        gpui::AppContext::new(cx, |_| TextTip(t, drop)).into()
    }
}

/// Text, and how far below the pointer it starts (design px).
struct TextTip(SharedString, f32);

impl gpui::Render for TextTip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().pt(u(self.1)).child(
            div()
                .debug_selector(|| "text-tip".to_string())
                .px(u(8.))
                .py(u(4.))
                .rounded(u(6.))
                .bg(color(WINDOW_RAISED))
                .border_1()
                .border_color(color(WINDOW_HAIRLINE))
                .child(text(TYPE_LABEL, TEXT).child(self.0.clone())),
        )
    }
}
