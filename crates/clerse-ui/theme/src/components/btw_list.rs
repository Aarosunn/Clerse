use super::*;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use std::rc::Rc;

pub struct BtwRow {
    pub id: i64,
    pub question: SharedString,
    pub answer: SharedString,
    pub full: Vec<Block>,
    pub figures: Option<DrawFigure>,
    pub age: SharedString,
    pub open: bool,
    pub has_branch: bool,
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtwAction {
    Toggle,
    Pin,
    Branch,
    Delete,
    GoToBranch,
}

pub type BtwHandler = Rc<dyn Fn(usize, BtwAction, &mut Window, &mut App)>;

pub fn btw_history_list(
    rows: Vec<BtwRow>,
    empty: &'static str,
    agent: AgentLook,
    on: BtwHandler,
) -> impl IntoElement {
    let none = rows.is_empty();
    let list = div()
        .id("btw-history-list")
        .flex()
        .flex_col()
        .gap(u(2.))
        .min_h_0()
        .min_w_0()
        .overflow_y_scroll()
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(i, r)| row(i, r, agent, &on)),
        )
        .when(none, |d| {
            d.child(
                text(TYPE_LABEL, TEXT_PLACEHOLDER)
                    .px(u(8.))
                    .py(u(10.))
                    .whitespace_normal()
                    .child(empty),
            )
        });
    scroll_list("btw-history-thumb", div(), list)
}

fn row(i: usize, r: BtwRow, agent: AgentLook, on: &BtwHandler) -> AnyElement {
    let id = r.id;
    let send = |a: BtwAction| {
        let on = on.clone();
        move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            on(i, a, w, cx);
        }
    };
    let tag = r.has_branch.then(|| {
        text(HISTORY_TAG_FONT, HISTORY_TAG_TEXT)
            .id(ElementId::NamedInteger("btw-tag".into(), id as u64))
            .debug_selector(move || format!("btw-tag-{id}"))
            .font_weight(WEIGHT_SEMIBOLD)
            .mt(u(7.))
            .mr(u(6.))
            .px(u(7.))
            .py(u(2.))
            .rounded(u(5.))
            .bg(color(HISTORY_TAG))
            .cursor_pointer()
            .hover(|s| s.bg(color(HISTORY_TAG_HOVER)))
            .tooltip(text_tip("Go to the branch made from this btw"))
            .on_click(send(BtwAction::GoToBranch))
            .child("→ branch")
    });
    let head = div()
        .flex()
        .min_w_0()
        .items_start()
        .gap(u(6.))
        .rounded(u(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(color(agent.grey(HISTORY_ROW_HOVER))))
        .id(ElementId::NamedInteger("btw-row".into(), id as u64))
        .debug_selector(move || format!("btw-row-{id}"))
        .on_click(send(BtwAction::Toggle))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(u(8.))
                .py(u(7.))
                .child(
                    text_w(VIEWS_ROW_TEXT, TEXT, WEIGHT_SEMIBOLD)
                        .mb(u(2.))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(r.question),
                )
                .when(!r.open, |d| {
                    d.child(
                        text(TYPE_LABEL, HISTORY_ANSWER)
                            .mb(u(2.))
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(r.answer),
                    )
                })
                .child(text(TYPE_META, TEXT_PLACEHOLDER).child(r.age)),
        )
        .children(tag);
    let detail = r.open.then(|| {
        let act = |label: &'static str, key: &'static str, a: BtwAction, danger: bool| {
            text_w(
                TYPE_BTW_ACTION,
                if danger { HISTORY_DELETE } else { TEXT },
                WEIGHT_SEMIBOLD,
            )
            .id(ElementId::NamedInteger(key.into(), id as u64))
            .debug_selector(move || key.to_string())
            .px(u(10.))
            .py(u(4.))
            .rounded(u(7.))
            .bg(color(agent.grey(CHAT_RAISED)))
            .cursor_pointer()
            .hover(move |s| s.bg(color(agent.grey(HISTORY_ACTION_HOVER))))
            .on_click(send(a))
            .child(label)
        };
        div()
            .px(u(10.))
            .pt(u(2.))
            .pb(u(10.))
            .child(
                div().mb(u(8.)).child(
                    markdown(&r.full, VIEWS_ROW_TEXT)
                        .agent(agent)
                        .color(BTW_ANSWER)
                        .line(1.5)
                        .growing(!r.done)
                        .figures(r.figures)
                        .id(ElementId::NamedInteger("btw-full".into(), id as u64)),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(6.))
                    .when(r.done, |d| {
                        d.child(act("Pin as note", "btw-pin-note", BtwAction::Pin, false))
                            .child(act(
                                "Turn into branch",
                                "btw-turn-branch",
                                BtwAction::Branch,
                                false,
                            ))
                    })
                    .child(act("Delete", "btw-delete", BtwAction::Delete, true)),
            )
    });
    div()
        .min_w_0()
        .rounded(u(8.))
        .when(r.open, |d| d.bg(color(agent.grey(HISTORY_ROW_OPEN))))
        .child(head)
        .children(detail)
        .into_any_element()
}
