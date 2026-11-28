//! misc-5: the `ctrl k` palette panel. The root dims the canvas and places this 880 x 584 panel.
use super::shell::icon_of;
use crate::menu::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div};

/// Panel size in design px. In misc-5 it sits at x 360, y 132 of 1600 x 1000.
pub const SIZE: (f32, f32) = (880., 584.);

/// Palette glyphs the mockup draws differently from the shared map (3-node branch, wide terminal...).
fn glyph(g: Glyph, c: gpui::Hsla) -> AnyElement {
    match g {
        Glyph::Branch => icon(Icon::GitBranch3, u(14.), c).into_any_element(),
        Glyph::Workflow => icon(Icon::Flow, u(14.), c).into_any_element(),
        Glyph::FolderTree => icon(Icon::ListTree, u(14.), c).into_any_element(),
        Glyph::FileText => icon(Icon::FileLines, u(14.), c).into_any_element(),
        Glyph::Terminal => icon(Icon::TerminalWide, u(14.), c).into_any_element(),
        Glyph::Refresh => icon(Icon::RotateCw, u(14.), c).into_any_element(),
        g => icon(icon_of(g), u(14.), c).into_any_element(),
    }
}

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// The label with the matched byte range emphasised (white, semibold); the rest is secondary.
fn label(r: &PaletteRow) -> Div {
    let (rest, hi) = if r.cursor {
        (ON_ACCENT_LABEL, ON_ACCENT_MATCH)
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
    .child(any(glyph(
        r.glyph,
        color(if r.cursor { ON_ACCENT_LABEL } else { TEXT_HINT }),
    )))
    .child(any(label(r)));
    if let Some(h) = &r.hint {
        let c = if r.cursor { ON_ACCENT_HINT } else { TEXT_FAINT };
        l = l.child(any(text(12.75, c).child(sh(h))));
    }
    l = l.child(any(div().flex_1()));
    let caps = r.keys.iter().map(|k| {
        if r.cursor {
            any(kbd_on_accent(sh(k)))
        } else {
            any(kbd(sh(k)))
        }
    });
    l = l.child(any(div().flex().items_center().gap(u(4.)).children(caps)));
    div().w_full().px(u(10.)).child(l)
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
        .border_color(color(PALETTE_DIVIDER))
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
        .child(text(13., TEXT_HINT).child(sh(&format!("{} matches", p.matches))))
}

pub fn overlay(p: &Palette) -> AnyElement {
    let caret = div().w(u(2.)).h(u(19.)).bg(color(ACCENT_TEXT));
    let typed = div()
        .flex()
        .items_center()
        .text_size(u(15.))
        .text_color(color(TEXT))
        .font_family(ui_font())
        .child(sh(&p.typed))
        .child(caret);
    palette_panel_m(SIZE.0)
        .h(u(SIZE.1))
        .child(palette_input_row_m(Icon::MessageSquare, &p.scope, typed))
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
