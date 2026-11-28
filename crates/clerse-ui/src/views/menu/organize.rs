//! menu-4: organize. `main` is the selection bar over the workspace table, `side` the Move panel.

use clerse_theme::{
    components::{self as ui, ButtonKind, RowKind},
    icons::{Icon, icon},
    tokens::*,
};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div};

use super::table::ws_table;
use crate::menu::{Btn, BtnStyle, MovePanel, Organize};

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

fn kind(b: &Btn) -> ButtonKind {
    match b.style {
        BtnStyle::Raised => ButtonKind::Raised,
        BtnStyle::Ghost => ButtonKind::Ghost,
        BtnStyle::Danger => ButtonKind::Danger,
    }
}

pub fn main(o: &Organize) -> AnyElement {
    let s = &o.selection;
    let actions = s
        .actions
        .iter()
        .map(|b| (b.key.as_str(), b.label.as_str(), kind(b)))
        .collect();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(ui::organize_bar(
            s.count,
            actions,
            (&s.trailing.keys, &s.trailing.label),
        ))
        .child(
            div()
                .mt(u(21.))
                .mb(u(7.))
                .flex()
                .items_baseline()
                .gap(u(10.))
                .child(ui::text_w(19.5, TEXT, WEIGHT_SEMIBOLD).child(sh(&o.head.label)))
                .child(
                    ui::text(TYPE_BODY, TEXT_FAINT).child(sh(&o
                        .head
                        .count
                        .unwrap_or(0)
                        .to_string())),
                ),
        )
        .child(ws_table(&o.table, true))
        .into_any_element()
}

fn label(t: &str) -> gpui::Div {
    ui::text(TYPE_LABEL, TEXT_HINT).px(u(6.)).child(sh(t))
}

pub fn side(m: &MovePanel) -> AnyElement {
    let field = div()
        .mt(u(14.))
        .w_full()
        .h(u(41.))
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(8.))
        .rounded(u(10.))
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .child(icon(Icon::Search, u(15.), color(TEXT_HINT)))
        .children(m.filter.caret.then(|| {
            div()
                .w(u(2.))
                .h(u(16.))
                .flex_none()
                .rounded_full()
                .bg(color(ACCENT_TEXT))
        }))
        .child(
            ui::text(TYPE_BODY, TEXT_HINT)
                .flex_1()
                .child(sh(&m.filter.placeholder)),
        )
        .child(ui::kbd(sh(&m.filter.key)));
    let collection = |c: &crate::menu::CollectionRow| {
        let cur = c.cursor;
        div().w_full().h(u(38.)).flex().items_center().child(
            ui::list_row(if cur { RowKind::Cursor } else { RowKind::Bare })
                .height(36.)
                .child(ui::any(icon(
                    Icon::Folder,
                    u(15.),
                    color(if cur { TEXT } else { TEXT_HINT }),
                )))
                .child(ui::any(
                    ui::text(TYPE_BODY, if cur { TEXT } else { TEXT_SECONDARY }).child(sh(&c.name)),
                ))
                .child(ui::any(div().flex_1()))
                .child(ui::any(
                    ui::mono(TYPE_META, if cur { TEXT } else { TEXT_HINT })
                        .child(sh(&c.count.to_string())),
                )),
        )
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .px(u(24.))
        .pt(u(18.))
        .pb(u(20.))
        .child(ui::text_w(18., TEXT, WEIGHT_SEMIBOLD).child(sh(&m.title)))
        .child(
            div()
                .mt(u(5.))
                .flex()
                .flex_col()
                .gap(u(0.))
                .children(m.items.iter().map(|(n, c)| {
                    div()
                        .h(u(20.))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(icon(Icon::Folder, u(15.), color(TEXT_HINT)))
                        .child(ui::text(TYPE_LABEL, TEXT_SECONDARY).child(sh(n)))
                        .child(div().flex_1())
                        .child(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(c)))
                })),
        )
        .child(field)
        .child(
            div()
                .mt(u(20.))
                .mb(u(6.))
                .child(label(&m.collections_label)),
        )
        .children(m.collections.iter().map(collection))
        .child(
            div().w_full().h(u(38.)).flex().items_center().child(
                ui::list_row(RowKind::Bare)
                    .height(36.)
                    .child(ui::any(icon(Icon::Plus, u(15.), color(TEXT_HINT))))
                    .child(ui::any(
                        ui::text(TYPE_BODY, TEXT_SECONDARY).child(sh(&m.new_collection)),
                    )),
            ),
        )
        .child(
            div()
                .mt(u(18.))
                .mb(u(6.))
                .flex()
                .items_baseline()
                .gap(u(8.))
                .child(label(&m.after_head.label))
                .child(
                    ui::mono(TYPE_MONO_TINY, TEXT_FAINT).child(sh(&m
                        .after_head
                        .count
                        .unwrap_or(0)
                        .to_string())),
                ),
        )
        .children(m.after.iter().map(|a| {
            div()
                .w_full()
                .h(u(34.))
                .mx(u(4.))
                .px(u(6.))
                .flex()
                .items_center()
                .gap(u(10.))
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .child(icon(Icon::Folder, u(15.), color(TEXT_HINT)))
                .child(ui::text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM).child(sh(&a.name)))
                .child(div().flex_1())
                .child(ui::mono(TYPE_META, TEXT_HINT).child(sh(&a.note)))
        }))
        .child(div().flex_1())
        .child(
            div().flex().items_center().gap(u(12.)).children(
                m.footer
                    .iter()
                    .map(|b| ui::button(b.label.clone(), kind(b)).key(b.key.clone())),
            ),
        )
        .into_any_element()
}
