//! menu-3: every attachment of a workspace as preview cards, grouped by thread, with the file
//! pane (diff preview and details) as the side card.
use super::Tx;
use super::columns::icon_of;
use super::columns::{btn_kind, chip_of, crumb, delta};
use super::shell::{dot_of, key_button};
use crate::menu::LineKind;
use crate::menu::*;
use crate::menu_live::Click;
use crate::reader::{TermSpan, TermStyle};
use clerse_theme::components::*;
use clerse_theme::icon;
use clerse_theme::tokens::*;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div,
};

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// Spaces become no-break so indentation survives the text layout.
fn code(s: &str) -> SharedString {
    SharedString::from(s.replace(' ', "\u{a0}"))
}

/// Narrowest card and the gap between cards: as many columns as fit (4 in menu-3).
const CARD_MIN: f32 = 200.;
const CARD_GAP: f32 = 14.5;

/// `w`: the card's inner width.
pub fn main(f: &Files, w: f32, tx: &Tx) -> AnyElement {
    let cols = crate::views::fit::cards_that_fit(w, usize::MAX, CARD_MIN, CARD_GAP);
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .h(u(32.))
                .flex()
                .items_center()
                .justify_between()
                .child(crumb(&f.path))
                .child(div().flex_none().child(chip_of(&f.group))),
        )
        .child(
            div()
                .mt(u(17.))
                .flex()
                .flex_wrap()
                .gap(u(8.))
                .children(f.kinds.iter().map(chip_of)),
        )
        .children({
            // Cards are numbered across the groups, in the order the model lists the files.
            let mut start = 0;
            f.groups
                .iter()
                .map(|g| {
                    let d = group(g, cols, start, tx);
                    start += g.cards.len();
                    d
                })
                .collect::<Vec<_>>()
        })
        .into_any_element()
}

fn group(g: &FileGroup, cols: usize, start: usize, tx: &Tx) -> Div {
    let mut cards: Vec<AnyElement> = g
        .cards
        .iter()
        .enumerate()
        .map(|(i, c)| card(c, start + i, tx))
        .collect();
    // Empty slots keep a short last row at the full rows' card width.
    while !cards.len().is_multiple_of(cols) {
        cards.push(div().flex_1().into_any_element());
    }
    div()
        .w_full()
        .mt(u(18.))
        .flex()
        .flex_col()
        .gap(u(8.))
        .child(
            div()
                .h(u(20.))
                .flex()
                .items_center()
                .gap(u(6.5))
                .ml(u(-1.5))
                .child(
                    div()
                        .w(u(10.))
                        .flex()
                        .justify_center()
                        .child(dot(dot_of(g.dot))),
                )
                .child(text(13., TEXT_SECONDARY).child(sh(&g.label)))
                .child(mono(TYPE_MONO_TINY, TEXT_FAINT).child(sh(&g.count.to_string()))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(14.))
                .children(cards.chunks_mut(cols).map(|row| {
                    div().flex().gap(u(CARD_GAP)).children(
                        row.iter_mut()
                            .map(|c| std::mem::replace(c, div().into_any_element())),
                    )
                })),
        )
}

fn card(c: &FileCard, i: usize, tx: &Tx) -> AnyElement {
    let (foot_bg, name_c, meta_c, icon_c) = if c.cursor {
        (ACCENT, TEXT, CURSOR_FOOTER_META, TEXT)
    } else {
        (CARD_FOOTER_BG, TEXT, TEXT_HINT, TEXT_HINT)
    };
    let group = SharedString::from(format!("file-card-{i}"));
    let cursor = c.cursor;
    div()
        .id(("file-card", i))
        .group(group.clone())
        .cursor_pointer()
        .on_click(tx.on(Click::Row { col: 0, i }))
        .flex_1()
        .min_w_0()
        .h(u(186.))
        .flex()
        .flex_col()
        .rounded(u(12.))
        .overflow_hidden()
        .border_1()
        .border_color(color(if c.cursor {
            ACCENT_OUTLINE
        } else {
            FILE_HAIRLINE
        }))
        .child(
            div()
                .relative()
                .w_full()
                .h(u(127.))
                .flex_none()
                .overflow_hidden()
                .rounded_t(u(11.))
                .bg(color(CARD_PREVIEW_BG))
                .child(preview(&c.preview)),
        )
        .child(
            div()
                .flex_1()
                .px(u(14.))
                .pt(u(10.))
                .flex()
                .gap(u(9.))
                .rounded_b(u(11.))
                .border_t_1()
                .border_color(color(PILL))
                .bg(color(foot_bg))
                // The cursor card keeps its accent; the others lift one step.
                .when(!cursor, |d| {
                    d.group_hover(group, |s| s.bg(color(MENU_HOVER)))
                })
                .child(
                    div()
                        .pt(u(1.))
                        .child(icon(icon_of(c.glyph), u(15.), color(icon_c))),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(u(3.))
                        .child(text_w(13.3, name_c, WEIGHT_MEDIUM).child(sh(&c.name)))
                        .child(mono(11., meta_c).mt(u(1.5)).child(sh(&c.meta))),
                ),
        )
        .into_any_element()
}

/// One 15 px line of mono preview text.
fn pline() -> Div {
    mono(TYPE_TOOL_LINE, TEXT_SECONDARY)
        .w_full()
        .h(u(15.2))
        .flex_none()
        .px(u(10.5))
        .flex()
        .items_center()
        .overflow_hidden()
        .text_ellipsis()
}

fn preview(p: &Preview) -> AnyElement {
    match p {
        Preview::Diff(lines) => div()
            .pt(u(8.5))
            .children(lines.iter().map(|l| {
                let (mark, bg, c) = match l.kind {
                    LineKind::Hunk => ("", None, MINI_HUNK),
                    LineKind::Added => ("+ ", Some(DIFF_ADDED_BG), MINI_DIFF_ADDED),
                    LineKind::Removed => ("- ", Some(DIFF_REMOVED_BG), MINI_DIFF_REMOVED),
                    LineKind::Context => ("  ", None, MINI_TEXT),
                };
                let r = pline()
                    .text_color(color(c))
                    .child(code(&format!("{mark}{}", l.text)));
                match bg {
                    Some(b) => r.bg(color(b)),
                    None => r,
                }
            }))
            .into_any_element(),
        Preview::Terminal(lines) => div()
            .pt(u(8.5))
            .children(
                lines
                    .iter()
                    .map(|spans| pline().children(spans.iter().map(span))),
            )
            .into_any_element(),
        Preview::Note { title, text: t } => div()
            .px(u(13.))
            .pt(u(12.))
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(text_w(12., NOTE_TITLE, WEIGHT_MEDIUM).child(sh(title)))
            .child(
                text(11., MINI_TEXT)
                    .whitespace_normal()
                    .line_height(gpui::relative(1.36))
                    .child(sh(t)),
            )
            .into_any_element(),
        Preview::Pdf => div()
            .absolute()
            .top(u(12.))
            .left(u(62.))
            .w(u(96.))
            .h(u(120.))
            .px(u(10.))
            .pt(u(10.))
            .flex()
            .flex_col()
            .gap(u(5.))
            .rounded_t(u(3.))
            .bg(color(PDF_PAGE_BG))
            .child(
                div()
                    .w(u(54.))
                    .h(u(6.))
                    .rounded(u(1.))
                    .bg(color(PDF_TITLE_BAR)),
            )
            .children([1.0, 1.0, 0.95, 1.0, 1.0, 0.62, 1.0, 0.72].map(|w| {
                div()
                    .w(gpui::relative(w))
                    .h(u(3.))
                    .rounded(u(1.))
                    .bg(color(PDF_LINE))
            }))
            .into_any_element(),
        Preview::Diagram => diagram(),
    }
}

fn span(s: &TermSpan) -> Div {
    let c = match s.style {
        TermStyle::Dim | TermStyle::Normal => TERM_TEXT,
        TermStyle::Bright => TEXT,
        TermStyle::Ok => SUCCESS,
    };
    div().text_color(color(c)).child(code(&s.text))
}

/// Three boxes in a row and one below, joined by grey lines and an orange elbow.
fn diagram() -> AnyElement {
    let boxed = |x: f32, y: f32| {
        div()
            .absolute()
            .left(u(x))
            .top(u(y))
            .w(u(48.))
            .h(u(27.))
            .rounded(u(5.))
            .bg(color(RAISED_CARD))
            .border_1()
            .border_color(color(KEYCAP_BORDER))
    };
    let join = |x: f32| {
        div()
            .absolute()
            .left(u(x))
            .top(u(34.))
            .w(u(22.))
            .h(u(2.5))
            .bg(color(TEXT_HINT))
    };
    div()
        .size_full()
        .child(boxed(17., 21.))
        .child(boxed(87., 21.))
        .child(boxed(157., 21.))
        .child(join(65.))
        .child(join(135.))
        .child(boxed(122., 74.))
        .child(
            div()
                .absolute()
                .left(u(111.))
                .top(u(48.))
                .w(u(11.))
                .h(u(39.5))
                .border_l_2()
                .border_b_2()
                .border_color(color(LINE_BRANCH))
                .rounded_bl(u(5.)),
        )
        .into_any_element()
}

// ---- side card --------------------------------------------------------------------------------

pub fn side(p: &FilePane, tx: &Tx) -> AnyElement {
    let tabs = div()
        .w_full()
        .px(u(24.))
        .flex()
        .gap(u(22.))
        .border_b_1()
        .border_color(color(FILE_HAIRLINE))
        .children(p.tabs.items.iter().enumerate().map(|(i, t)| {
            let on = i == p.tabs.selected;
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
        }));
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .px(u(24.))
                .pt(u(20.))
                .pb(u(10.))
                .flex()
                .flex_col()
                .gap(u(5.))
                .child(
                    div()
                        .h(u(26.))
                        .flex()
                        .items_center()
                        .gap(u(12.))
                        .child(icon(icon_of(p.glyph), u(20.), color(TEXT_SECONDARY)))
                        .child(text_w(20., TEXT, WEIGHT_SEMIBOLD).child(sh(&p.title))),
                )
                .child(mono(TYPE_META, TEXT_HINT).pl(u(32.)).child(sh(&p.path))),
        )
        .child(tabs)
        .child(
            div()
                .px(u(24.))
                .pt(u(16.))
                .flex()
                .flex_col()
                .child(diff_card(&p.diff))
                .child(
                    div()
                        .mt(u(14.))
                        .children(p.details.iter().map(|k| kv_row(&k.key, &k.value, k.mono))),
                ),
        )
        .child(div().flex_1())
        .child(
            div()
                .px(u(24.))
                .pb(u(19.))
                .flex()
                .items_center()
                .gap(u(14.))
                .children(p.footer.iter().enumerate().map(|(i, b)| {
                    key_button(
                        button(sh(&b.label), btn_kind(b.style, i == 0)).key(sh(&b.key)),
                        b,
                        tx,
                    )
                })),
        )
        .into_any_element()
}

fn diff_card(d: &DiffCard) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(u(10.))
        .overflow_hidden()
        .border_1()
        .border_color(color(FILE_HAIRLINE))
        .bg(color(DIFF_CARD_BG))
        .child(
            div()
                .h(u(36.))
                .flex_none()
                .px(u(12.))
                .flex()
                .items_center()
                .gap(u(9.))
                .border_b_1()
                .border_color(color(FILE_HAIRLINE))
                .child(icon(icon_of(Glyph::Diff), u(14.), color(TEXT_HINT)))
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child(sh(&d.title)))
                .child(div().flex_1())
                .child(delta(d.added, d.removed, TYPE_META)),
        )
        .child(div().pt(u(6.)).pb(u(8.)).children(d.lines.iter().map(|l| {
            let (mark, bg, c) = match l.kind {
                LineKind::Hunk => ("", None, MINI_HUNK),
                LineKind::Added => ("+", Some(DIFF_ADDED_BG), MINI_DIFF_ADDED),
                LineKind::Removed => ("-", Some(DIFF_REMOVED_BG), MINI_DIFF_REMOVED),
                LineKind::Context => ("", None, TEXT_SECONDARY),
            };
            let r = mono(11., c)
                .w_full()
                .h(u(19.))
                .flex()
                .items_center()
                .px(u(12.5));
            let r = if l.kind == LineKind::Hunk {
                r.child(code(&l.text))
            } else {
                r.child(div().w(u(14.)).flex_none().child(sh(mark)))
                    .child(code(&l.text))
            };
            match bg {
                Some(b) => r.bg(color(b)),
                None => r,
            }
        })))
}
