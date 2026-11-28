//! misc-5: the `ctrl k` palette panel. The root dims the canvas and places this 880 x 584 panel.
use super::shell::icon_of;
use crate::menu::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div};

/// Panel size in design px. In misc-5 it sits at x 360, y 132 of 1600 x 1000.
pub const SIZE: (f32, f32) = (880., 584.);

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// The label with the matched byte range emphasised (white, semibold); the rest is secondary.
fn label(r: &PaletteRow) -> Div {
    let (rest, hi) = if r.cursor {
        (TEXT, TEXT)
    } else {
        (TEXT_SECONDARY, TEXT)
    };
    let row = div().flex().items_center();
    match r.matched {
        Some((a, b)) => row
            .child(text(TYPE_BODY, rest).child(sh(&r.label[..a])))
            .child(text_w(TYPE_BODY, hi, WEIGHT_SEMIBOLD).child(sh(&r.label[a..b])))
            .child(text(TYPE_BODY, rest).child(sh(&r.label[b..]))),
        None => row.child(text(TYPE_BODY, rest).child(sh(&r.label))),
    }
}

fn row(r: &PaletteRow) -> Div {
    let mut l = list_row(if r.cursor {
        RowKind::Cursor
    } else {
        RowKind::Bare
    })
    .height(40.)
    .child(any(icon(
        icon_of(r.glyph),
        u(14.),
        color(if r.cursor { TEXT } else { TEXT_HINT }),
    )))
    .child(any(label(r)));
    if let Some(h) = &r.hint {
        let c = if r.cursor {
            TAB_META_ON_ACCENT
        } else {
            TEXT_FAINT
        };
        l = l.child(any(text(TYPE_META, c).child(sh(h))));
    }
    l = l.child(any(div().flex_1()));
    let caps = r.keys.iter().map(|k| {
        if r.cursor {
            any(kbd(sh(k)).on_warm())
        } else {
            any(kbd(sh(k)))
        }
    });
    l = l.child(any(div().flex().items_center().gap(u(4.)).children(caps)));
    div().w_full().px(u(9.)).child(l)
}

fn group(g: &PaletteGroup) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(
            text(TYPE_META, TEXT_HINT)
                .h(u(31.))
                .px(u(23.))
                .pt(u(11.))
                .child(sh(&g.label)),
        )
        .children(g.rows.iter().map(row))
}

fn footer(p: &Palette) -> Div {
    div()
        .h(u(40.))
        .px(u(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(color(WINDOW_HAIRLINE))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(18.))
                .children(p.hints.iter().map(|h| {
                    div()
                        .flex()
                        .items_center()
                        .gap(u(7.))
                        .child(kbd(sh(&h.keys)))
                        .child(text(TYPE_META, TEXT_HINT).child(sh(&h.label)))
                })),
        )
        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(&format!("{} matches", p.matches))))
}

pub fn overlay(p: &Palette) -> AnyElement {
    let caret = div().w(u(2.)).h(u(20.)).bg(color(ACCENT_TEXT));
    let typed = div().flex().items_center().child(sh(&p.typed)).child(caret);
    palette_panel(SIZE.0)
        .h(u(SIZE.1))
        .child(palette_input_row(Icon::MessageSquare, &p.scope, typed))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .children(p.groups.iter().map(group)),
        )
        .child(footer(p))
        .into_any_element()
}
