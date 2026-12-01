//! misc-6: the permission inbox. `main` is the list of pending and decided requests, `side` the
//! detail of the one under the cursor. Both return the content of their card.

use clerse_theme::{
    components::{self as ui, ButtonKind, RowKind},
    icons::{Icon, icon},
    tokens::*,
};
use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, relative,
};

use super::Tx;
use super::shell::{icon_of, key_button};
use crate::menu::{
    Btn, BtnStyle, Chip, Decided, Glyph, Head, Inbox, PendingRow, RequestPane, RowMeta, Verdict,
};
use crate::menu_live::Click;
use crate::scene::Span;

/// Menu glyph to icon, with this screen's finer glyphs (info, landscape terminal, folder-closed).
fn glyph_icon(g: Glyph) -> Icon {
    match g {
        Glyph::Info => Icon::Info,
        Glyph::Terminal => Icon::TerminalWide,
        Glyph::Folder => Icon::FolderClosed,
        g => icon_of(g),
    }
}

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// Verdict colour: allowed green, by rule grey, denied danger.
fn verdict_color(v: Verdict) -> u32 {
    match v {
        Verdict::Allowed => SUCCESS,
        Verdict::Rule => TEXT_HINT,
        Verdict::Denied => DANGER,
    }
}

fn verdict_icon(v: Verdict) -> Icon {
    if v == Verdict::Denied {
        Icon::X
    } else {
        Icon::Check
    }
}

/// Small label with its count after it ("Decided today 6").
fn head(h: &Head, size: f32) -> Div {
    let mut d = div()
        .flex()
        .items_baseline()
        .gap(u(8.))
        .child(ui::text(size, TEXT_HINT).child(sh(&h.label)));
    if let Some(n) = h.count {
        d = d.child(ui::mono(TYPE_MONO_TINY, TEXT_FAINT).child(sh(&n.to_string())));
    }
    if let Some(unit) = &h.unit {
        d = d.child(ui::mono(TYPE_MONO_TINY, TEXT_FAINT).child(sh(unit)));
    }
    d
}

fn filter_chip(c: &Chip) -> ui::Chip {
    let mut b = ui::chip(c.label.clone()).selected(c.selected);
    if let Some(n) = c.count {
        b = b.count(n);
    }
    if let Some(g) = c.glyph {
        b = b.icon(glyph_icon(g));
    }
    if c.dropdown {
        b = b.dropdown();
    }
    b
}

fn pending_row(p: &PendingRow) -> AnyElement {
    let cur = p.cursor;
    let (sub, time) = if cur {
        (ui::ON_ACCENT_SOFT, TEXT)
    } else {
        (TEXT_HINT, ACCENT_TEXT)
    };
    ui::list_row(if cur { RowKind::Cursor } else { RowKind::Plain })
        .height(66.)
        .child(ui::any(div().ml(u(2.5)).child(icon(
            glyph_icon(p.glyph),
            u(16.),
            color(if cur { TEXT } else { TEXT_HINT }),
        ))))
        .child(ui::any(
            div()
                .flex_1()
                .ml(u(2.5))
                .min_w_0()
                .flex()
                .flex_col()
                .gap(u(3.))
                .child(
                    ui::mono(13., TEXT)
                        .w_full()
                        .truncate()
                        .child(sh(&p.command)),
                )
                .child(
                    ui::text(TYPE_META, sub)
                        .w_full()
                        .truncate()
                        .child(sh(&p.sub)),
                ),
        ))
        .child(ui::any(
            ui::mono(TYPE_MONO_CODE, time)
                .w(u(44.))
                .flex_none()
                .flex()
                .justify_end()
                .child(sh(&p.left)),
        ))
        .into_any_element()
}

fn decided_row(d: &Decided) -> AnyElement {
    let c = verdict_color(d.verdict);
    let mut r = ui::list_row(RowKind::Plain)
        .height(44.)
        .child(ui::any(div().ml(u(2.)).child(icon(
            verdict_icon(d.verdict),
            u(14.),
            color(c),
        ))))
        .child(ui::any(
            ui::text(TYPE_LABEL, c)
                .ml(u(-5.))
                .w(u(107.))
                .flex_none()
                .child(sh(&d.word)),
        ))
        .child(ui::any(
            ui::mono(TYPE_MONO_CODE, TEXT_SECONDARY).child(sh(&d.command)),
        ));
    if let Some(w) = &d.workspace {
        r = r.child(ui::any(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(w))));
    }
    r.child(ui::any(div().flex_1()))
        .child(ui::any(ui::mono(TYPE_META, TEXT_HINT).child(sh(&d.time))))
        .into_any_element()
}

pub fn main(i: &Inbox, tx: &Tx) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(ui::page_title(&i.head.label))
                .child(
                    ui::mono(TYPE_BODY, TEXT_FAINT).child(sh(&i
                        .head
                        .count
                        .unwrap_or(0)
                        .to_string())),
                ),
        )
        // One chip row, no sort control: the list is always by time left (V010-SPEC 9).
        .child(div().mt(u(16.)).flex().items_center().gap(u(8.)).children(
            i.filters.iter().enumerate().map(|(n, c)| {
                div()
                    .id(("inbox-chip", n))
                    .cursor_pointer()
                    .on_click(tx.on(Click::Chip(n)))
                    .child(filter_chip(c))
            }),
        ))
        .child(
            div()
                .mt(u(19.))
                .mb(u(6.))
                .child(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(&i.pending_label))),
        )
        // A click moves the cursor to the request; "Open thread" (or Enter) opens it.
        .children(i.pending.iter().enumerate().map(|(n, p)| {
            ui::hit(("pending-row", n))
                .on_click(tx.on(Click::Row { col: 0, i: n }))
                .child(pending_row(p))
        }))
        .children(i.empty.as_ref().map(|(title, line)| {
            div()
                .mt(u(18.))
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(ui::text(TYPE_LABEL, TEXT_SECONDARY).child(sh(title)))
                .child(ui::text(TYPE_META, TEXT_HINT).child(sh(line)))
        }))
        // "Decided today · n ▸": collapsed until clicked.
        .child(
            div()
                .id("inbox-decided")
                .mt(u(28.))
                .mb(u(6.))
                .cursor_pointer()
                .on_click(tx.on(Click::Decided))
                .child(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(&format!(
                    "{} \u{b7} {} {}",
                    i.decided_head.label,
                    i.decided.len(),
                    if i.decided_open {
                        "\u{25be}"
                    } else {
                        "\u{25b8}"
                    }
                )))),
        )
        .children(i.decided.iter().filter(|_| i.decided_open).map(decided_row))
        .into_any_element()
}

fn prose_of(spans: &[Span], size: f32, c: u32, plain: bool) -> ui::Prose {
    let mut p = ui::prose(size).color(c);
    if plain {
        p = p.plain_code();
    }
    for s in spans {
        p = if s.code {
            p.code(s.text.clone())
        } else {
            p.text(s.text.clone())
        };
    }
    p
}

/// A request-pane button. Only "↵ Open thread" is clickable; the decision buttons (y, a, n, N)
/// show hover feedback and nothing more, the keys answer.
fn button(b: &Btn, tx: &Tx) -> ui::Button {
    let kind = match b.style {
        BtnStyle::Raised => ButtonKind::Primary,
        BtnStyle::Ghost => ButtonKind::Ghost,
        BtnStyle::Danger => ButtonKind::Danger,
    };
    key_button(ui::button(b.label.clone(), kind).key(b.key.clone()), b, tx)
}

/// The "Deny and tell Claude why" text being typed (`N`), with a caret.
fn why_field(text: &str) -> Div {
    let body = if text.is_empty() {
        ui::text(TYPE_LABEL, TEXT_HINT).child("Tell Claude why, ↵ sends the deny, esc cancels")
    } else {
        ui::mono(14., TEXT).child(sh(&format!("{text}\u{258F}")))
    };
    div()
        .mt(u(12.))
        .w_full()
        .px(u(16.))
        .py(u(10.))
        .rounded(u(8.))
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .child(body)
}

fn section(h: &Head) -> Div {
    div().mt(u(22.)).mb(u(6.)).child(head(h, TYPE_LABEL))
}

pub fn side(r: &RequestPane, tx: &Tx) -> AnyElement {
    let mut crumb = div().flex().items_center().gap(u(10.)).child(icon(
        Icon::FolderClosed,
        u(16.),
        color(TEXT_HINT),
    ));
    for (n, p) in r.path.iter().enumerate() {
        if n > 0 {
            crumb = crumb.child(ui::text(TYPE_LABEL, TEXT_FAINT).child("/"));
        }
        crumb = crumb.child(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(p)));
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .px(u(24.))
        .pt(u(22.5))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(crumb)
                .child(ui::mono(TYPE_MONO_SMALL, ACCENT_TEXT).child(sh(&r.left))),
        )
        .child(
            ui::text_w(20., TEXT, WEIGHT_SEMIBOLD)
                .mt(u(14.))
                .child(sh(&r.title)),
        )
        .child(
            div()
                .mt(u(9.))
                .w_full()
                .h(u(3.))
                .rounded_full()
                .bg(color(SLIDER_TRACK))
                .child(
                    div()
                        .h_full()
                        .w(relative(r.fraction))
                        .rounded_full()
                        .bg(color(COUNTDOWN_FILL)),
                ),
        )
        .child(
            ui::mono(14., TEXT)
                .mt(u(18.))
                .w_full()
                .px(u(16.))
                .py(u(12.25))
                .rounded(u(8.))
                .bg(color(WINDOW))
                .border_1()
                .border_color(color(CONTROL_BORDER))
                .child(sh(&r.command)),
        )
        .child(
            div()
                .mt(u(19.5))
                .mb(u(7.))
                .child(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(&r.said_label))),
        )
        .child(prose_of(&r.said, 14., TEXT_PROSE, false).line(1.5))
        .children((!r.changes.is_empty()).then(|| section(&r.changes_head).mb(u(1.))))
        .children(r.changes.iter().map(|f| {
            let (a, d) = match f.meta {
                RowMeta::Delta(a, d) => (a, d),
                _ => (0, 0),
            };
            div()
                .w_full()
                .h(u(35.))
                .flex()
                .items_center()
                .gap(u(10.))
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .child(icon(glyph_icon(f.glyph), u(15.), color(TEXT_HINT)))
                .child(ui::text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM).child(sh(&f.name)))
                .child(div().flex_1())
                .child(
                    div()
                        .flex()
                        .gap(u(5.))
                        .child(ui::mono(11.5, SUCCESS).child(sh(&format!("+{a}"))))
                        .child(ui::mono(11.5, DANGER).child(sh(&format!("\u{2212}{d}")))),
                )
        }))
        .child(
            div()
                .mt(u(17.))
                .mb(u(6.))
                .child(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(&r.rules_label))),
        )
        .children(r.rules.iter().map(|ru| {
            div()
                .w_full()
                .h(u(23.))
                .flex()
                .items_center()
                .gap(u(10.))
                .child(icon(glyph_icon(ru.glyph), u(12.), color(TEXT_HINT)))
                .child(
                    div()
                        .flex_1()
                        .child(prose_of(&ru.spans, 13., TEXT_SECONDARY, true)),
                )
        }))
        .child(
            div()
                .mt(u(15.5))
                .flex()
                .flex_col()
                .gap(u(7.))
                .children(r.buttons.iter().map(|row| {
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .children(row.iter().map(|b| button(b, tx)))
                })),
        )
        .children(r.why.as_ref().map(|w| why_field(w)))
        .children((!r.earlier.is_empty()).then(|| section(&r.earlier_head).mt(u(23.5))))
        .children(r.earlier.iter().map(|d| {
            let c = TEXT_HINT;
            div()
                .w_full()
                .h(u(34.))
                .flex()
                .items_center()
                .gap(u(10.))
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .child(icon(verdict_icon(d.verdict), u(14.), color(c)))
                .child(ui::mono(TYPE_MONO_CODE, TEXT).child(sh(&d.command)))
                .child(ui::text(TYPE_LABEL, TEXT_HINT).child(sh(&d.word)))
                .child(div().flex_1())
                .child(ui::mono(TYPE_META, TEXT_HINT).child(sh(&d.time)))
        }))
        .into_any_element()
}
