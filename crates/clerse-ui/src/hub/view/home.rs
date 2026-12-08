//! menu-1: Home (main card).
use super::Tx;
use super::sh;
use super::table::ws_table;
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use gpui::{AnyElement, Div, IntoElement, ParentElement, Styled, div};

/// Section label with its faint count: "All workspaces 13".
pub fn head(h: &Head) -> Div {
    let mut d = div()
        .flex()
        .items_baseline()
        .gap(u(8.))
        .child(text(13.2, TEXT_HINT).child(sh(&h.label)));
    if let Some(n) = h.count {
        d = d.child(mono(TYPE_MONO_SMALL, TEXT_FAINT).child(sh(&n.to_string())));
    }
    if let Some(u_) = &h.unit {
        d = d.child(text(TYPE_META, TEXT_FAINT).child(sh(u_)));
    }
    d
}

/// `w`: the card's inner width.
pub fn main(h: &Home, w: f32, tx: &Tx) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(page_title(&h.title))
        .child(div().mt(u(24.)).mb(u(5.)).child(head(&h.table_head)))
        .child(ws_table(&h.table, h.table.checkbox, w, Some(tx)))
        .into_any_element()
}
