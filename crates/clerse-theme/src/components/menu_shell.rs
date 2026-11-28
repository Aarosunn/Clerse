//! Menu additions: the workspace table header whose first column starts at the row icon (menu-1,
//! menu-4), not at the name text like [`table_header`].

use super::*;
use crate::icons::{Icon, icon};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div};

/// Like [`table_header`] without the icon spacer: the first column is widened by the icon box and
/// gap (16 + 12 px) so every later column still lines up with [`table_row`].
const LEAD_W: f32 = 16.;

/// Apply a column's sizing to a cell box.
fn sized_cell(c: &Column, d: Div) -> AnyElement {
    let d = match c.width {
        Some(w) => d.w(u(w)).flex_none(),
        None => d.flex_1().min_w_0(),
    };
    let d = if c.align_end {
        d.flex().justify_end()
    } else {
        d
    };
    d.overflow_hidden().into_any_element()
}

/// [`table_row`] with the wider checkbox-to-icon gap of menu-4 (identical without a checkbox).
pub fn ws_table_row(
    kind: RowKind,
    checked: Option<bool>,
    lead: Option<Icon>,
    columns: &[Column],
    cells: Vec<Cell>,
) -> ListRow {
    let cursor = kind == RowKind::Cursor;
    let mut r = list_row(kind);
    if let Some(c) = checked {
        r = r.child(any(checkbox(c)));
        // menu-4: the icon sits 16 px further right of the checkbox than the row gap alone gives.
        r = r.child(any(div().w(u(4.)).flex_none()));
    }
    r = r.child(any(div()
        .w(u(LEAD_W))
        .flex_none()
        .flex()
        .justify_center()
        .children(lead.map(|i| {
            icon(i, u(14.), color(if cursor { TEXT } else { TEXT_HINT }))
        }))));
    for (c, cell) in columns.iter().zip(cells) {
        let body = match cell {
            Cell::Text(t) => {
                let tx = if c.strong {
                    text_w(TYPE_TABLE_ROW, TEXT, WEIGHT_MEDIUM)
                } else {
                    text(TYPE_TABLE_ROW, if cursor { TEXT } else { TEXT_SECONDARY })
                };
                tx.flex().items_center().child(t)
            }
            Cell::Mono(t) => mono(TYPE_META, if cursor { TEXT } else { TEXT_HINT })
                .flex()
                .items_center()
                .child(t),
            Cell::Status(d, t) => text(
                TYPE_META,
                if cursor {
                    TEXT
                } else if d == DotState::Waiting {
                    ACCENT_TEXT
                } else {
                    TEXT_SECONDARY
                },
            )
            .flex()
            .items_center()
            .gap(u(8.))
            .child(div().w(u(10.)).flex().justify_center().child(dot(
                // On the accent fill any visible dot must be near-white to read.
                if cursor && d != DotState::None {
                    DotState::OnAccent
                } else {
                    d
                },
            )))
            .child(t),
            Cell::TwoLine(a, b) => div()
                .flex()
                .flex_col()
                .gap(u(3.))
                .min_w_0()
                .overflow_hidden()
                // Long commands and paths end in an ellipsis instead of being cut mid-glyph.
                .child(mono(TYPE_MONO_CODE, TEXT).w_full().truncate().child(a))
                .child(
                    text(TYPE_META, if cursor { TEXT } else { TEXT_HINT })
                        .w_full()
                        .truncate()
                        .child(b),
                ),
            Cell::Empty => div(),
        };
        r = r.child(sized_cell(c, body));
    }
    r
}

pub fn ws_table_header(columns: &[Column], checkbox_col: bool, sorted: Option<usize>) -> ListRow {
    let mut r = list_row(RowKind::Plain).height(36.);
    if checkbox_col {
        r = r.child(any(checkbox(false)));
        r = r.child(any(div().w(u(4.)).flex_none()));
    }
    for (i, c) in columns.iter().enumerate() {
        let on = sorted == Some(i);
        let mut d = text(TYPE_META, if on { TEXT } else { TEXT_HINT })
            .flex()
            .items_center()
            .gap(u(4.))
            .child(c.name.clone());
        if on {
            d = d.child(icon(Icon::ChevronDown, u(12.), color(TEXT)));
        }
        d = match c.width {
            Some(w) => d.w(u(w + if i == 0 { 28. } else { 0. })).flex_none(),
            None => d.flex_1().min_w_0(),
        };
        r = r.child(any(d.overflow_hidden()));
    }
    r
}

/// Pick-up card body size (menu-1).
pub const TYPE_PICKUP_BODY: f32 = 12.1;

/// Top-bar search field: like [`search_field`] but on the `WINDOW` fill (menu-1 top bar).
pub fn top_search(placeholder: &str, key: Option<&str>, width: f32) -> Div {
    search_field(placeholder, key, width).bg(color(WINDOW))
}

/// [`pickup_card`] with the menu-1 vertical rhythm: 14 px top and bottom padding, body 2 px
/// closer to the title, status 2 px closer to the body.
pub fn menu_pickup_card(
    workspace: &str,
    collection: &str,
    state: DotState,
    title: &str,
    body: impl IntoElement,
    status: &str,
    time: &str,
) -> Div {
    let waiting = state == DotState::Waiting;
    let s = |t: &str| SharedString::from(t.to_string());
    div()
        .w_full()
        .px(u(16.))
        .pt(u(14.))
        .pb(u(16.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .rounded(u(12.))
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(9.))
                .child(icon(Icon::Folder, u(14.), color(TEXT_HINT)))
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child(s(workspace)))
                .child(div().flex_1())
                .child(text(TYPE_META, TEXT_FAINT).child(s(collection))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(div().w(u(10.)).flex().justify_center().child(dot(state)))
                .child(text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD).child(s(title))),
        )
        .child(div().mt(u(-2.)).child(body))
        .child(
            div()
                .mt(u(4.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    text(TYPE_META, if waiting { ACCENT_TEXT } else { TEXT_HINT }).child(s(status)),
                )
                .child(mono(TYPE_META, TEXT_FAINT).child(s(time))),
        )
}

/// Dim over the canvas behind the palette (misc-5: canvas #141313 lands on #0F0E0D).
pub const SCRIM_CANVAS_A: u32 = 0x0000_0040;
/// Dim over the menu behind the settings sheet (misc-7: #131211 lands on #0D0C0B).
pub const SCRIM_MENU_A: u32 = 0x0000_0052;

/// The canvas dim: covers the canvas card only (the rail and the outer frame stay bright in
/// misc-5), 72 px from the left and 18 px from the other edges, with the card's rounded corners.
pub fn canvas_scrim() -> Div {
    div()
        .absolute()
        .top(u(18.))
        .left(u(72.))
        .right(u(19.))
        .bottom(u(18.))
        .rounded(u(28.))
        .bg(color_a(SCRIM_CANVAS_A))
}

/// The menu dim: the whole window.
pub fn menu_scrim() -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(color_a(SCRIM_MENU_A))
}
