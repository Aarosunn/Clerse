//! C16: the btw history list inside the btw left popup (artifact `.cside-hl`, `.hl-w`, `.hl-r`,
//! `.hl-e`, `.hl-br`, `.hl-d`, `.hl-a`, `.hl-none`; index.html 509-534, `btwDraw` 2593-2608).
//!
//! A row is the question (bold), the answer in one line and its age; a click opens it in place
//! (the one-liner gives way to the whole answer and three actions). A btw that already has a
//! branch carries a sage "→ branch" tag. Which row is open, and what the actions do, are the
//! caller's: this only draws and reports the click as a [`BtwAction`].

use super::*;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use std::rc::Rc;

/// One btw row.
pub struct BtwRow {
    /// The btw's id: names the row's debug selectors.
    pub id: i64,
    pub question: SharedString,
    /// The answer cut to one line (shown while the row is shut).
    pub answer: SharedString,
    /// The whole answer (shown once it is open).
    pub full: Vec<Block>,
    pub age: SharedString,
    pub open: bool,
    /// This btw has a branch: the tag jumps to it.
    pub has_branch: bool,
    /// Its answer is complete: Pin and Turn into branch make sense.
    pub done: bool,
}

/// What a click on a row did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtwAction {
    /// The row itself: open it, or shut it when it was open.
    Toggle,
    /// "Pin as note".
    Pin,
    /// "Turn into branch".
    Branch,
    /// "Delete".
    Delete,
    /// The "→ branch" tag: go to the branch made from this btw.
    GoToBranch,
}

/// Called with the clicked row's index and the action.
pub type BtwHandler = Rc<dyn Fn(usize, BtwAction, &mut Window, &mut App)>;

/// The list, or `empty` when there are no rows.
pub fn btw_history_list(
    rows: Vec<BtwRow>,
    empty: &'static str,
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
        .children(rows.into_iter().enumerate().map(|(i, r)| row(i, r, &on)))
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

fn row(i: usize, r: BtwRow, on: &BtwHandler) -> AnyElement {
    let id = r.id;
    let send = |a: BtwAction| {
        let on = on.clone();
        move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            on(i, a, w, cx)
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
        .hover(|s| s.bg(color(HISTORY_ROW_HOVER)))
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
                // Open, the whole answer below replaces the one-liner.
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
            .bg(color(WINDOW_RAISED))
            .cursor_pointer()
            .hover(|s| s.bg(color(HISTORY_ACTION_HOVER)))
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
                        .color(BTW_ANSWER)
                        .line(1.5)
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
        .when(r.open, |d| d.bg(color(HISTORY_ROW_OPEN)))
        .child(head)
        .children(detail)
        .into_any_element()
}
