//! Home (main card): the location's title, the list's head and the list.
use super::Tx;
use super::sh;
use super::table::{button_of, ws_table};
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, ParentElement, Styled, div, relative,
};

/// Section label with its faint count: "All canvases 13".
pub fn head(h: &Head) -> Div {
    let mut d = div().flex().items_baseline().gap(u(8.)).child(
        text(TYPE_LIST_HEAD, TEXT_HINT)
            .line_height(relative(HUB_LINE_HEIGHT))
            .child(sh(&h.label)),
    );
    if let Some(n) = h.count {
        d = d.child(mono(TYPE_MONO_SMALL, TEXT_FAINT).child(sh(&n.to_string())));
    }
    if let Some(u_) = &h.unit {
        d = d.child(text(TYPE_META, TEXT_FAINT).child(sh(u_)));
    }
    d
}

/// The title: "Recent", "Archive", or a collection's name after its folder (menu.js: 22 px
/// folder, 12 px gap).
fn title(h: &Home) -> Div {
    let t = page_title(&h.title);
    if !h.folder {
        return t;
    }
    div()
        .flex()
        .items_center()
        .gap(u(12.))
        .child(icon(Icon::FolderClosed, u(22.), color(TEXT_SECONDARY)))
        .child(t)
}

/// `w`: the card's inner width.
pub fn main(h: &Home, w: f32, tx: &Tx) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(title(h).debug_selector(|| "hub-title".into()))
        .children(h.notice.as_ref().map(|n| {
            hub_notice(&n.message, n.sub.as_deref(), button_of(n, Some(tx)))
                .mt(u(20.))
                .debug_selector(|| "hub-notice".into())
        }))
        // menu.js sets the head's top margin to 28 inline (the stylesheet's 24 is overridden).
        .child(div().mt(u(28.)).mb(u(5.)).child(head(&h.table_head)))
        .child(ws_table(&h.table, h.empty.as_ref(), w, Some(tx)))
        .into_any_element()
}
