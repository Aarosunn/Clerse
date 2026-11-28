//! menu-1: Home (main card) and the workspace details (side card).
use super::shell::{btn, chip_of, icon_of};
use super::table::ws_table;
use crate::menu::*;
use crate::views::fit;
use crate::views::window::dot_state;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div};

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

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

fn pickup(p: &Pickup) -> Div {
    let mut body = prose(TYPE_PICKUP_BODY).color(TEXT_SECONDARY).plain_code();
    for s in &p.body {
        body = if s.code {
            body.code(s.text.clone())
        } else {
            body.text(s.text.clone())
        };
    }
    div().flex_1().min_w_0().child(menu_pickup_card(
        &p.workspace,
        &p.collection,
        dot_state(p.dot),
        &p.title,
        body,
        &p.status,
        &p.time,
    ))
}

/// Narrowest pick-up card; fewer cards show rather than squash.
const PICKUP_MIN: f32 = 240.;
const PICKUP_GAP: f32 = 12.;

/// `w`: the card's inner width.
pub fn main(h: &Home, w: f32) -> AnyElement {
    let cards = fit::cards_that_fit(w, h.pickups.len(), PICKUP_MIN, PICKUP_GAP);
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(page_title(&h.title))
        .child(
            // Chips wrap to a second row rather than run out of the card.
            div()
                .mt(u(16.))
                .flex()
                .flex_wrap()
                .gap(u(8.))
                .children(h.filters.iter().map(chip_of)),
        )
        .children((!h.pickups.is_empty()).then(|| {
            div()
                .mt(u(22.))
                .mb(u(10.))
                .child(text(13.2, TEXT_HINT).child(sh(&h.pickup_label)))
        }))
        .child(
            div()
                .flex()
                .gap(u(PICKUP_GAP))
                .children(h.pickups.iter().take(cards).map(pickup)),
        )
        .child(div().mt(u(24.)).mb(u(5.)).child(head(&h.table_head)))
        .child(ws_table(&h.table, h.table.checkbox, w))
        .into_any_element()
}

/// A 34 px row of the side card: text-edge aligned, hairline under every row but the last.
fn side_row_box(last: bool) -> Div {
    let d = div().w_full().h(u(34.)).flex().items_center().gap(u(8.));
    if last {
        d
    } else {
        d.border_b_1().border_color(color(ROW_DIVIDER))
    }
}

fn thread(t: &ThreadRow, last: bool) -> Div {
    let waiting = t.dot == crate::scene::Dot::Waiting;
    side_row_box(last)
        .child(
            div()
                .w(u(10.))
                .flex()
                .justify_center()
                .child(dot(dot_state(t.dot))),
        )
        .child(text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM).child(sh(&t.name)))
        .child(div().flex_1())
        .child(
            mono(
                TYPE_MONO_SMALL,
                if waiting { ACCENT_TEXT } else { TEXT_HINT },
            )
            .child(sh(&t.right)),
        )
}

fn file_row(f: &FileRow, last: bool) -> Div {
    let meta: AnyElement = match &f.meta {
        RowMeta::None => div().into_any_element(),
        RowMeta::Text(t) => mono(TYPE_MONO_SMALL, TEXT_HINT)
            .child(sh(t))
            .into_any_element(),
        RowMeta::Delta(a, d) => div()
            .flex()
            .gap(u(7.))
            .child(mono(11.6, SUCCESS).child(sh(&format!("+{a}"))))
            .child(mono(11.6, DANGER).child(sh(&format!("\u{2212}{d}"))))
            .into_any_element(),
    };
    side_row_box(last)
        .child(
            div()
                .mr(u(2.))
                .child(icon(icon_of(f.glyph), u(15.), color(TEXT_HINT))),
        )
        .child(text(TYPE_LABEL, TEXT).child(sh(&f.name)))
        .child(div().flex_1())
        .child(meta)
}

pub fn side(w: &WorkspaceCard) -> AnyElement {
    let tabs: Vec<&str> = w.tabs.items.iter().map(String::as_str).collect();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .px(u(24.))
                .pt(u(21.))
                .pb(u(10.))
                .flex()
                .gap(u(12.))
                .child(div().pt(u(3.)).child(icon(
                    Icon::FolderClosed,
                    u(18.),
                    color(TEXT_SECONDARY),
                )))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .child(text_w(20., TEXT, WEIGHT_SEMIBOLD).child(sh(&w.title)))
                        .child(mono(TYPE_MONO_SMALL, TEXT_HINT).child(sh(&w.path))),
                ),
        )
        .child(tabs_row(&tabs, w.tabs.selected).px(u(24.)))
        .child(
            div()
                .px(u(24.))
                .pt(u(15.))
                .flex_1()
                .flex()
                .flex_col()
                .child(head(&w.recent_head))
                .child(div().h(u(3.)))
                .children(
                    w.recent
                        .iter()
                        .enumerate()
                        .map(|(i, t)| thread(t, i + 1 == w.recent.len())),
                )
                .child(div().h(u(14.)))
                .children(w.details.iter().map(|k| kv(&k.key, &k.value, k.mono)))
                .child(div().h(u(15.)))
                .child(head(&w.latest_head))
                .child(div().h(u(4.)))
                .children(
                    w.latest
                        .iter()
                        .enumerate()
                        .map(|(i, f)| file_row(f, i + 1 == w.latest.len())),
                ),
        )
        .child(
            div()
                .px(u(24.))
                .pb(u(16.))
                .flex()
                .gap(u(8.))
                .children(w.footer.iter().map(btn)),
        )
        .into_any_element()
}

/// Key / value row of the details list; the mono value (a path) is secondary grey.
fn kv(key: &str, value: &str, mono_value: bool) -> Div {
    let v = if mono_value {
        mono(TYPE_MONO_SMALL, TEXT_SECONDARY)
    } else {
        text(TYPE_LABEL, TEXT)
    };
    div()
        .w_full()
        .h(u(27.))
        .flex()
        .items_center()
        .child(text(TYPE_LABEL, TEXT_HINT).w(u(104.)).child(sh(key)))
        .child(v.child(sh(value)))
}

/// Underline tabs like `underline_tabs`, with the brighter rule of the menu mockups.
fn tabs_row(items: &[&str], selected: usize) -> Div {
    div()
        .w_full()
        .flex()
        .gap(u(24.))
        .border_b_1()
        .border_color(color(STATUS_RULE))
        .children(items.iter().enumerate().map(|(i, t)| {
            let on = i == selected;
            div()
                .h(u(34.))
                .flex()
                .items_center()
                .border_b_2()
                .border_color(if on {
                    color(TEXT)
                } else {
                    gpui::transparent_black()
                })
                .child(text(TYPE_LABEL, if on { TEXT } else { TEXT_HINT }).child(sh(t)))
        }))
}
