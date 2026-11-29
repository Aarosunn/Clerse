//! menu-2: Yazi-style columns. Three Miller columns (workspaces, folders and files, threads) and
//! the preview of the thread under the cursor. The columns run edge to edge in the card: the root
//! adds no padding for this screen.
use super::Tx;
use super::shell::{dot_of, icon_of as shell_icon, key_button};
use crate::menu::*;
use crate::menu_live::Click;
use crate::scene::Span;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Div, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    div,
};

/// The menu's own glyph choices over the shell's: funnel, closed folder everywhere, note.
pub(super) fn icon_of(g: Glyph) -> Icon {
    match g {
        Glyph::Filter => Icon::Funnel,
        Glyph::Folder | Glyph::FolderOpen => Icon::FolderClosed,
        Glyph::Note => Icon::Note,
        g => shell_icon(g),
    }
}

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// Breadcrumb "Clerse / clerse / Threads": the last segment is the bright one.
pub(super) fn crumb(path: &[String]) -> Div {
    let n = path.len();
    // A narrow card clips the crumb's start-side rather than push the chips out.
    let mut d = div()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(u(10.));
    for (i, p) in path.iter().enumerate() {
        if i > 0 {
            d = d.child(text(20.5, TEXT_FAINT).child(sh("/")));
        }
        d = d.child(if i + 1 == n {
            text_w(20.5, TEXT, WEIGHT_SEMIBOLD).child(sh(p))
        } else {
            text_w(20.5, TEXT_HINT, WEIGHT_SEMIBOLD).child(sh(p))
        });
    }
    d
}

/// A data chip as the theme chip.
pub(super) fn chip_of(c: &crate::menu::Chip) -> impl IntoElement {
    let mut b = chip(c.label.clone()).selected(c.selected);
    if let Some(n) = c.count {
        b = b.count(n);
    }
    if let Some(g) = c.glyph {
        b = b.icon(icon_of(g));
    }
    if c.dropdown {
        b = b.dropdown();
    }
    b
}

pub(super) fn btn_kind(s: BtnStyle, primary: bool) -> ButtonKind {
    match s {
        BtnStyle::Raised if primary => ButtonKind::Primary,
        BtnStyle::Raised => ButtonKind::Secondary,
        BtnStyle::Ghost => ButtonKind::Ghost,
        BtnStyle::Danger => ButtonKind::Danger,
    }
}

/// "+38 −12" in green and red mono.
pub(super) fn delta(a: u32, r: u32, size: f32) -> Div {
    div()
        .flex()
        .gap(u(7.))
        .child(mono(size, SUCCESS).child(sh(&format!("+{a}"))))
        .child(mono(size, DANGER).child(sh(&format!("\u{2212}{r}"))))
}

/// Miller column widths (menu-2) and the narrowest preview worth showing.
const MILLER_W: [f32; 3] = [230., 230., 380.];
const PREVIEW_MIN: f32 = 280.;

/// `w`: the card's width (full bleed). Too narrow for every column: the leftmost drop first
/// (`fit::miller`), then the preview.
pub fn main(c: &Columns, w: f32, tx: &Tx) -> AnyElement {
    let widths: Vec<f32> = (0..c.columns.len())
        .map(|i| MILLER_W[i.min(MILLER_W.len() - 1)])
        .collect();
    let (first, show_preview) = crate::views::fit::miller(w, &widths, PREVIEW_MIN);
    let header = div()
        .h(u(76.))
        .flex_none()
        .px(u(28.))
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(color(STATUS_RULE))
        .child(crumb(&c.path))
        .child(
            div()
                .flex_none()
                .flex()
                .gap(u(12.))
                .children(c.chips.iter().map(chip_of)),
        );
    let cols = div()
        .flex_1()
        .min_h_0()
        .flex()
        .children(c.columns.iter().enumerate().skip(first).map(|(i, col)| {
            div()
                .h_full()
                .flex_none()
                .border_r_1()
                .border_color(color(STATUS_RULE))
                .w(u(widths[i]))
                .child(miller(col, i, tx))
        }))
        .children(show_preview.then(|| preview(&c.preview, tx)));
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(header)
        .child(cols)
        .into_any_element()
}

/// Column `c` of the Miller columns; its rows move the cursor there, and open when it is there.
fn miller(col: &MillerColumn, c: usize, tx: &Tx) -> Div {
    let threads = c == 2;
    div()
        .size_full()
        .px(u(8.))
        .pt(u(10.))
        .flex()
        .flex_col()
        .gap(u(1.))
        .children(col.rows.iter().enumerate().map(|(i, r)| {
            let row = if threads {
                thread_row_of(r).into_any_element()
            } else {
                folder_row(r).into_any_element()
            };
            hit(("miller-row", c * 10_000 + i))
                .on_click(tx.on(Click::Row { col: c, i }))
                .child(row)
        }))
}

/// Shared row shell: 36 px, grey pill for the current one, solid accent for the cursor.
fn row_shell(r: &MillerRow) -> Div {
    let d = div()
        .relative()
        .w_full()
        .h(u(36.))
        .flex_none()
        .pl(u(10.))
        .pr(u(12.))
        .flex()
        .items_center()
        .gap(u(9.))
        .rounded(u(8.));
    if r.cursor {
        d.bg(color(ACCENT))
    } else if r.current {
        d.bg(color(PILL))
    } else {
        d
    }
}

/// Column 1 and 2 row: folder or file icon, name, mono count or size.
fn folder_row(r: &MillerRow) -> Div {
    let strong = r.current || r.cursor;
    let mut d = div().w_full().flex_none();
    if r.rule_above {
        d = d.child(div().h(u(1.)).mx(u(2.)).my(u(8.)).bg(color(STATUS_RULE)));
    }
    d.child(
        row_shell(r)
            .pl(u(14.))
            .children(r.glyph.map(|g| {
                icon(
                    icon_of(g),
                    u(15.),
                    color(if strong { TEXT } else { TEXT_HINT }),
                )
            }))
            .child(text(TYPE_BODY, TEXT).flex_1().child(sh(&r.label)))
            .child(
                mono(TYPE_META, TEXT_HINT)
                    .relative()
                    .top(u(2.))
                    .child(sh(&r.meta)),
            ),
    )
}

/// Column 3 row: state dot, name, mono time. Branch threads are indented with a thin elbow.
fn thread_row_of(r: &MillerRow) -> Div {
    let (label_c, meta_c) = if r.cursor {
        (TEXT, CURSOR_META)
    } else if r.dim {
        (TEXT_HINT, TEXT_HINT)
    } else {
        (TEXT_SECONDARY, TEXT_HINT)
    };
    let mut d = row_shell(r).pl(u(10. + 22. * r.indent as f32));
    if r.elbow {
        // From just under the parent's dot, down to this row's middle, then right.
        d = d.child(
            div()
                .absolute()
                .left(u(15.))
                .top(u(1.25))
                .w(u(11.))
                .h(u(16.75))
                .border_l_1()
                .border_b_1()
                .border_color(color(KEYCAP_BORDER))
                .rounded_bl(u(7.)),
        );
    }
    let state = if r.cursor {
        DotState::OnAccent
    } else {
        dot_of(r.dot)
    };
    d.child(
        div()
            .w(u(10.))
            .flex_none()
            .flex()
            .justify_center()
            .child(dot(state)),
    )
    .child(text(TYPE_BODY, label_c).flex_1().child(sh(&r.label)))
    .child(mono(TYPE_META, meta_c).child(sh(&r.meta)))
}

fn spans(parts: &[Span]) -> Prose {
    parts.iter().fold(prose(14.).line(1.5), |p, s| {
        if s.code {
            p.code(s.text.clone())
        } else {
            p.text(s.text.clone())
        }
    })
}

fn tag_of(t: &Tag) -> Div {
    let b = div()
        .h(u(24.))
        .px(u(9.))
        .flex()
        .items_center()
        .rounded(u(6.))
        .border_1()
        .border_color(color(CONTROL_BORDER));
    if t.delta {
        let (a, r) = t.text.split_once(' ').unwrap_or((&t.text, ""));
        b.gap(u(6.))
            .child(text(TYPE_META, SUCCESS).child(sh(a)))
            .child(text(TYPE_META, DANGER).child(sh(r)))
    } else {
        b.child(text(TYPE_META, TEXT_SECONDARY).child(sh(&t.text)))
    }
}

/// "Attached 4": label and a fainter count.
fn head_of(h: &Head) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(7.))
        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(&h.label)))
        .children(
            h.count
                .map(|n| mono(TYPE_MONO_TINY, TEXT_FAINT).child(sh(&n.to_string()))),
        )
        .children(
            h.unit
                .as_ref()
                .map(|u_| text(TYPE_META, TEXT_FAINT).child(sh(u_))),
        )
}

fn attached_row(f: &FileRow) -> Div {
    div()
        .w_full()
        .h(u(34.))
        .flex_none()
        .flex()
        .items_center()
        .gap(u(12.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .child(icon(
            if f.glyph == Glyph::FileText {
                Icon::FileLines
            } else {
                icon_of(f.glyph)
            },
            u(14.),
            color(TEXT_HINT),
        ))
        .child(text(TYPE_BODY, TEXT).child(sh(&f.name)))
        .children(f.hint.as_ref().map(|h| mono(11.5, TEXT_FAINT).child(sh(h))))
        .child(div().flex_1())
        .child(match &f.meta {
            RowMeta::None => div(),
            RowMeta::Text(t) => mono(TYPE_META, TEXT_HINT).child(sh(t)),
            RowMeta::Delta(a, r) => delta(*a, *r, TYPE_META),
        })
}

fn branch_row(b: &BranchRow) -> Div {
    div()
        .w_full()
        .h(u(34.))
        .flex_none()
        .flex()
        .items_center()
        .gap(u(9.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .child(
            div()
                .w(u(10.))
                .flex()
                .justify_center()
                .child(dot(dot_of(b.dot))),
        )
        .child(text(TYPE_LABEL, TEXT).child(sh(&b.name)))
        .child(text(TYPE_META, TEXT_HINT).child(sh(&b.note)))
        .child(div().flex_1())
        .child(mono(TYPE_META, TEXT_HINT).child(sh(&b.right)))
}

fn preview(p: &ThreadPreview, tx: &Tx) -> Div {
    let perm = p.permission.as_ref().map(|perm| {
        let options = perm
            .buttons
            .iter()
            .map(|b| PermOption {
                key: sh(&b.key),
                label: sh(&b.label),
                kind: btn_kind(b.style, false),
                muted: false,
            })
            .collect();
        permission_card(&perm.title, &perm.command, &perm.left, options, None)
    });
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .px(u(26.))
        .pt(u(22.))
        .pb(u(22.))
        .flex()
        .flex_col()
        .gap(u(14.))
        .child(
            text_w(20.5, TEXT, WEIGHT_SEMIBOLD)
                .mb(u(-3.))
                .child(sh(&p.title)),
        )
        .child(div().flex().gap(u(8.)).children(p.tags.iter().map(tag_of)))
        .child(
            div()
                .w_full()
                .px(u(13.))
                .py(u(11.))
                .flex()
                .flex_col()
                .gap(u(3.))
                .rounded(u(10.))
                .bg(color(SELECTION_BAR))
                .child(text(TYPE_META, TEXT_HINT).child(sh("You")))
                .child(
                    div()
                        .text_size(u(14.))
                        .line_height(gpui::relative(1.5))
                        .font_family(ui_font())
                        .text_color(color(TEXT))
                        .child(sh(&p.you)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(text(TYPE_META, TEXT_HINT).child(sh("Claude")))
                .child(spans(&p.claude)),
        )
        .children(perm)
        .child(
            div()
                .flex()
                .flex_col()
                .child(head_of(&p.attached_head).mb(u(6.)))
                .children(p.attached.iter().map(attached_row)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(head_of(&p.branches_head).mb(u(6.)))
                .children(p.branches.iter().map(branch_row)),
        )
        .child(div().flex_1())
        .child(
            div()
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
}
