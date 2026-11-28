//! misc-7: the settings sheet (Permissions page). The root dims menu-1 and places this
//! 1120 x 848 sheet; in misc-7 it sits at x 240, y 84 of 1600 x 1000.
use super::shell::icon_of;
use crate::menu::*;
use crate::views::fit;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div,
};

pub const SIZE: (f32, f32) = (1120., 848.);

fn nav_icon(g: Glyph) -> Icon {
    match g {
        Glyph::Info => Icon::Info,
        Glyph::PanelTop => Icon::AppWindow,
        Glyph::Workflow => Icon::Flow,
        g => icon_of(g),
    }
}

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// 38 px search field (the theme's `search_field` is the 42 px top-bar one).
fn search(placeholder: &str) -> Div {
    div()
        .w(u(211.))
        .h(u(38.))
        .px(u(11.5))
        .flex()
        .items_center()
        .gap(u(10.5))
        .rounded(u(10.))
        .cursor_text()
        .bg(color(SELECTION_BAR))
        .border_1()
        .border_color(color(SHEET_SEARCH_BORDER))
        .child(icon(Icon::Search, u(15.), color(TEXT_HINT)))
        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(placeholder)))
}

fn left(s: &Settings) -> Div {
    div()
        .w(u(236.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(u(2.))
        .px(u(14.))
        .pt(u(19.))
        .bg(color(SHEET_SIDE))
        .border_r_1()
        .border_color(color(STATUS_RULE))
        .child(div().pb(u(11.)).child(search(&s.search_placeholder)))
        .children(s.nav.iter().map(|n| {
            let (kind, ic) = if n.current {
                (RowKind::Current, TEXT)
            } else {
                (RowKind::Bare, TEXT_HINT)
            };
            let c = if n.current { TEXT } else { TEXT_SECONDARY };
            list_row(kind)
                .height(36.)
                .child(any(icon(nav_icon(n.glyph), u(15.), color(ic))))
                .child(any(text(13.75, c).child(sh(&n.label))))
        }))
}

/// A hairline-bordered card of `(mono name, dim right)` rows ending in an "Add" row.
fn pair_list(p: &PairList) -> Div {
    let mono_right = p.rows.iter().all(|(_, r)| r.ends_with(" s"));
    let cell = |l: &str, r: &str| {
        let right = if mono_right {
            mono(TYPE_MONO_SMALL, TEXT_SECONDARY)
        } else {
            text(TYPE_META, TEXT_HINT)
        };
        div()
            .h(u(40.))
            .px(u(17.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(color(STATUS_RULE))
            .child(mono(TYPE_MONO_CODE, TEXT).child(sh(l)))
            .child(right.child(sh(r)))
    };
    div()
        .flex_1()
        // A narrow sheet puts the two lists under each other (the row wraps).
        .min_w(u(260.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(&p.label)))
        .child(
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .children(p.rows.iter().map(|(l, r)| cell(l, r)))
                .child(
                    div()
                        .h(u(40.))
                        .px(u(17.))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(icon(Icon::Plus, u(14.), color(TEXT_HINT)))
                        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(&p.add))),
                ),
        )
}

/// `w`: the footer's width; hints that would reach "Saved to" drop from the right.
fn footer(s: &Settings, w: f32) -> Div {
    let left = fit::est_text("Saved to", TYPE_META) + fit::est_text(&s.saved_to, 12.) + 5.;
    let widths: Vec<f32> = s
        .hints
        .iter()
        .map(|h| {
            h.keys.split_whitespace().map(fit::est_kbd).sum::<f32>()
                + 12.
                + fit::est_text(&h.label, TYPE_META)
        })
        .collect();
    // `hints_that_fit` counts 40 px of padding and 22 px gaps; this footer has none and 18.
    let n = fit::hints_that_fit(w + 40., left, &widths);
    div()
        .h(u(53.))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(color(STATUS_RULE))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(5.))
                .child(text(TYPE_META, TEXT_HINT).child(sh("Saved to")))
                .child(mono(TYPE_MONO_SMALL, TEXT_SECONDARY).child(sh(&s.saved_to))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(18.))
                .children(s.hints.iter().take(n).map(|h| {
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .child(
                            div()
                                .flex()
                                .gap(u(6.))
                                .children(h.keys.split_whitespace().map(|k| kbd(sh(k)))),
                        )
                        .child(text(TYPE_META, TEXT_HINT).child(sh(&h.label)))
                })),
        )
}

/// `w`: the pane's width.
fn right(s: &Settings, pane_w: f32) -> Div {
    let t = &s.timeout;
    let slider_ctl = div()
        .flex()
        .items_center()
        .gap(u(26.))
        .child(slider(t.fraction(), 202.))
        .child(mono(TYPE_LABEL, TEXT).child(sh(&format!("{} {}", t.value, t.unit))))
        .into_any_element();
    let w = &s.when_passes;
    // A short sheet scrolls its body; the footer stays.
    let body = div()
        .id("settings-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .child(text_w(22., TEXT, WEIGHT_SEMIBOLD).child(sh(&s.title)))
        .child(text(13.2, TEXT_HINT).mt(u(4.5)).child(sh(&s.subtitle)))
        .child(
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .mt(u(22.))
                .child(setting_row(
                    &t.label,
                    &t.description,
                    slider_ctl,
                    t.focused,
                    false,
                ))
                .children(s.model.as_ref().map(|m| {
                    let v = if m.editing {
                        format!("{}\u{258F}", m.value)
                    } else {
                        m.value.clone()
                    };
                    setting_row(
                        &m.label,
                        &m.description,
                        any(mono(TYPE_LABEL, TEXT).child(sh(&v))),
                        m.focused,
                        false,
                    )
                }))
                // Empty in the bare live sheet (no misc-7 sample rows).
                .children((!w.label.is_empty()).then(|| {
                    setting_row(
                        &w.label,
                        &w.description,
                        any(chip(sh(&w.value)).dropdown()),
                        false,
                        true,
                    )
                })),
        )
        .children((!s.tool_timeouts.label.is_empty()).then(|| {
            div()
                .mt(u(21.))
                .flex()
                .flex_wrap()
                .gap(u(18.))
                .child(pair_list(&s.tool_timeouts))
                .child(pair_list(&s.always_allow))
        }))
        .children((!s.toggles.is_empty()).then(|| {
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .mt(u(16.5))
                .children(s.toggles.iter().enumerate().map(|(i, t)| {
                    let r = div()
                        .h(u(54.))
                        .px(u(18.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(text(14.5, TEXT).child(sh(&t.label)))
                        .child(toggle(t.on));
                    if i + 1 < s.toggles.len() {
                        r.border_b_1().border_color(color(STATUS_RULE))
                    } else {
                        r
                    }
                }))
        }));
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .px(u(36.))
        .pt(u(28.))
        .child(body)
        .child(footer(s, pane_w - 72.))
}

/// Below this sheet width the settings nav column goes (the page stays).
const NAV_MIN_SHEET: f32 = 900.;

/// `(w, h)`: the sheet's size (`fit::overlay`: [`SIZE`] at 1600 x 1000, less in a smaller
/// window).
pub fn overlay(s: &Settings, (w, h): (f32, f32)) -> AnyElement {
    let nav = w >= NAV_MIN_SHEET;
    sheet()
        .border_color(color(SHEET_BORDER))
        .shadow(sheet_shadow())
        .w(u(w))
        .h(u(h))
        .flex_row()
        .overflow_hidden()
        .children(nav.then(|| left(s)))
        .child(right(s, if nav { w - 236. } else { w }))
        .into_any_element()
}
