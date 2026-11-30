//! Menu additions: the workspace table header whose first column starts at the row icon (menu-1,
//! menu-4), not at the name text like [`table_header`].

use super::*;
use crate::icons::{Icon, icon};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div};

/// Text on the cursor row (menu-1: #F7EEEA, a warm near-white).
pub const CURSOR_TEXT: u32 = 0xF7EEEA;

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
            icon(
                i,
                u(14.),
                color(if cursor { CURSOR_TEXT } else { TEXT_HINT }),
            )
        }))));
    for (c, cell) in columns.iter().zip(cells) {
        let body = match cell {
            Cell::Text(t) => {
                let tx = if c.strong {
                    text_w(13.8, if cursor { CURSOR_TEXT } else { TEXT }, WEIGHT_MEDIUM)
                } else {
                    text(
                        TYPE_TABLE_ROW,
                        if cursor { CURSOR_TEXT } else { TEXT_SECONDARY },
                    )
                };
                tx.flex().items_center().child(ellipsis(t))
            }
            Cell::Mono(t) => mono(TYPE_META, if cursor { CURSOR_TEXT } else { TEXT_HINT })
                .flex()
                .items_center()
                .child(ellipsis(t)),
            // Running and waiting rows get the compact pill; any other state keeps dot + word.
            Cell::Status(d @ (DotState::Running | DotState::Waiting), t) => {
                div().flex().child(status_pill(
                    if d == DotState::Waiting {
                        Pill::Waiting
                    } else {
                        Pill::Live
                    },
                    &t,
                    if cursor {
                        PillSize::RowCursor
                    } else {
                        PillSize::Row
                    },
                ))
            }
            Cell::Status(d, t) => text(
                TYPE_META,
                if cursor {
                    CURSOR_TEXT
                } else if d == DotState::Waiting {
                    ACCENT_TEXT
                } else {
                    TEXT_HINT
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
            .child(ellipsis(t)),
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

pub fn ws_table_header(columns: &[Column], checkbox_col: bool, sorted: Option<usize>) -> Div {
    ws_table_header_sort(columns, checkbox_col, sorted.map(|i| (i, false)), None)
}

/// Called with the index of the clicked header cell (among `columns`).
pub type SortFn = std::rc::Rc<dyn Fn(usize, &mut gpui::Window, &mut gpui::App)>;

/// [`ws_table_header`] with the sort direction (`sorted` is `(column, ascending)`: the chevron
/// points up for ascending) and, when `on_sort` is given, clickable column names.
pub fn ws_table_header_sort(
    columns: &[Column],
    checkbox_col: bool,
    sorted: Option<(usize, bool)>,
    on_sort: Option<SortFn>,
) -> Div {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    // Like a plain list row, but the rule under the header is the brighter STATUS_RULE.
    let mut r = div()
        .w_full()
        .h(u(36.))
        .flex_none()
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .border_b_1()
        .border_color(color(STATUS_RULE));
    if checkbox_col {
        r = r.child(checkbox(false));
        r = r.child(div().w(u(4.)).flex_none());
    }
    for (i, c) in columns.iter().enumerate() {
        let on = sorted.map(|s| s.0) == Some(i);
        let mut d = text(TYPE_META, if on { TEXT } else { TEXT_HINT })
            .flex()
            .items_center()
            .gap(u(4.))
            .child(ellipsis(c.name.clone()));
        if on {
            let chevron = icon(Icon::ChevronDown, u(12.), color(TEXT));
            d = d.child(if sorted.is_some_and(|s| s.1) {
                chevron.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5)))
            } else {
                chevron
            });
        }
        d = match c.width {
            Some(w) => d.w(u(w + if i == 0 { 28. } else { 0. })).flex_none(),
            None => d.flex_1().min_w_0(),
        };
        let d = d.overflow_hidden();
        r = r.child(match &on_sort {
            Some(f) => {
                let f = f.clone();
                // The name brightens on hover; the cell keeps its size.
                d.id(("sort", i))
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(TEXT)))
                    .on_click(move |_, w, cx| f(i, w, cx))
                    .into_any_element()
            }
            None => d.into_any_element(),
        });
    }
    r
}

/// A one-line text that ends in an ellipsis when its cell is narrower than it.
fn ellipsis(t: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(t.into())
}

/// Pick-up card body size (menu-1).
pub const TYPE_PICKUP_BODY: f32 = 12.1;

/// Top-bar search field: like [`search_field`] but on the `WINDOW` fill (menu-1 top bar).
pub fn top_search(placeholder: &str, key: Option<&str>, width: f32) -> Div {
    // Narrow windows: it gives up width (clipping the placeholder) instead of pushing the bar.
    search_field(placeholder, key, width)
        .bg(color(WINDOW))
        .min_w_0()
        .overflow_hidden()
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
        .pb(u(14.5))
        .flex()
        .flex_col()
        .gap(u(9.))
        .rounded(u(12.))
        .bg(color(SEGMENT_TRACK))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(9.))
                .child(icon(Icon::FolderClosed, u(14.), color(TEXT_HINT)))
                .child(
                    text(TYPE_LABEL, TEXT_SECONDARY)
                        .min_w_0()
                        .truncate()
                        .child(s(workspace)),
                )
                .child(div().flex_1())
                .child(text(TYPE_META, TEXT_FAINT).flex_none().child(s(collection))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(div().w(u(10.)).flex().justify_center().child(dot(state)))
                .child(
                    text_w(14.7, TEXT, WEIGHT_SEMIBOLD)
                        .min_w_0()
                        .truncate()
                        .child(s(title)),
                ),
        )
        .child(div().mt(u(-2.)).child(body))
        .child(
            div()
                .mt(u(6.))
                .flex()
                .items_center()
                .justify_between()
                .child(status_text(
                    status,
                    if waiting { ACCENT_TEXT } else { TEXT_HINT },
                ))
                .child(mono(TYPE_META, TEXT_FAINT).child(s(time))),
        )
}

/// "Running in Codex CLI": a trailing " in <agent>" draws the agent's mark instead of its name.
fn status_text(status: &str, c: u32) -> Div {
    let row = text(TYPE_META, c).flex().items_center().gap(u(5.));
    match status.rsplit_once(" in ") {
        Some((head, agent)) if agent == "Claude Code" || agent == "Codex CLI" => row
            .child(SharedString::from(format!("{head} in")))
            .child(icon(Icon::agent(agent), u(13.), color(TEXT_SECONDARY))),
        _ => row.child(SharedString::from(status.to_string())),
    }
}

/// Dim over the canvas behind the palette (misc-5: canvas #141313 lands on #0F0E0D).
pub const SCRIM_CANVAS_A: u32 = 0x0C0C_0BA4;
/// Dim over the menu behind the settings sheet (misc-7: #131211 lands on #0D0C0B).
pub const SCRIM_MENU_A: u32 = 0x0C0C_0BAD;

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

/// Group header inside a table ("Today 6"): a 38 px band with the rule at its foot.
pub fn menu_group_header(label: &str, count: u32) -> Div {
    div()
        .w_full()
        .h(u(38.))
        .flex_none()
        .pl(u(14.))
        .flex()
        .items_center()
        .gap(u(8.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(label.to_string())))
        .child(mono(TYPE_MONO_TINY, TEXT_FAINT).child(SharedString::from(count.to_string())))
}

/// Sidebar item: [`side_row`] with the menu mockups' text offset, count position and
/// the folder-closed glyph left to the caller.
pub fn menu_side_row(i: Icon, label: &str, count: Option<u32>, alert: bool, current: bool) -> Div {
    menu_side_row_lead(
        icon(i, u(15.), color(if current { TEXT } else { TEXT_HINT })),
        label,
        count,
        alert,
        current,
    )
}

/// A 16 px pill with the count: the sidebar's "needs you" badge (a warm orange, never the accent).
pub fn side_badge(n: u32) -> Div {
    let digits = n.to_string();
    div()
        .h(u(16.))
        .min_w(u(16.))
        .px(u(if digits.len() == 1 { 0. } else { 4.5 }))
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .rounded(u(8.))
        .bg(color(PRIMARY_WARM))
        .child(text_w(10., BADGE_TEXT, WEIGHT_SEMIBOLD).child(SharedString::from(digits)))
}

/// [`menu_side_row`] with any leading element (the Canvas row leads with the clerse mark). A
/// count on an `alert` row is the [`side_badge`]; otherwise grey mono text.
pub fn menu_side_row_lead(
    lead: impl IntoElement,
    label: &str,
    count: Option<u32>,
    alert: bool,
    current: bool,
) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    let mut r = div()
        .w_full()
        .h(u(36.))
        .pl(u(14.))
        .pr(u(11.))
        .flex()
        .items_center()
        .rounded(u(8.))
        .child(lead)
        .child(
            text(TYPE_BODY, if current { TEXT } else { TEXT_SECONDARY })
                .ml(u(13.))
                .child(sh(label)),
        )
        .child(div().flex_1());
    if current {
        r = r.bg(color(PILL));
    }
    if let Some(n) = count {
        r = r.child(if alert {
            side_badge(n).into_any_element()
        } else {
            mono(TYPE_META, TEXT_HINT)
                .relative()
                .top(u(1.5))
                .child(sh(&n.to_string()))
                .into_any_element()
        });
    }
    div().w_full().h(u(38.)).flex().items_center().child(r)
}

/// Sidebar section header ("Collections"), 34 px tall, "+" at the mockup's x.
pub fn menu_sidebar_header(label: &str, add: bool) -> Div {
    let d = div()
        .w_full()
        .h(u(29.))
        .pl(u(14.))
        .pr(u(11.))
        .flex()
        .items_center()
        .justify_between()
        .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(label.to_string())));
    if add {
        d.child(icon(Icon::Plus, u(14.), color(TEXT_HINT)))
    } else {
        d
    }
}

/// Sidebar item as an icon only (a narrow window): the row's pill when current, a small accent
/// dot when it needs you.
pub fn menu_side_icon(i: Icon, count: Option<u32>, alert: bool, current: bool) -> Div {
    menu_side_icon_lead(
        icon(i, u(15.), color(if current { TEXT } else { TEXT_HINT })),
        count,
        alert,
        current,
    )
}

/// [`menu_side_icon`] with any leading element. An `alert` with a count is the badge at the
/// icon's top right; without a count, the small dot.
pub fn menu_side_icon_lead(
    lead: impl IntoElement,
    count: Option<u32>,
    alert: bool,
    current: bool,
) -> Div {
    let r = div()
        .relative()
        .size(u(44.))
        .h(u(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(8.))
        .child(lead)
        .children(alert.then(|| {
            match count {
                Some(n) => div()
                    .absolute()
                    .top(u(2.))
                    .left(u(21.))
                    .child(side_badge(n)),
                None => div()
                    .absolute()
                    .top(u(7.))
                    .right(u(9.))
                    .size(u(5.))
                    .rounded_full()
                    .bg(color(ACCENT_TEXT)),
            }
        }));
    let r = if current { r.bg(color(PILL)) } else { r };
    div().w_full().h(u(38.)).flex().items_center().child(r)
}

/// Status line (menu mockups): wider gaps between the position, the sort and the hint groups.
/// The caller passes only the hints that fit (`hints` drop from the right); the left texts end
/// in an ellipsis rather than run under them.
pub fn menu_status_line(location: &str, position: &str, sort: &str, hints: &[(&str, &str)]) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    let hint = |(k, a): &(&str, &str)| {
        div()
            .flex()
            .items_center()
            .gap(u(7.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .children(k.split_whitespace().map(|k| kbd(sh(k)))),
            )
            .child(text(TYPE_META, TEXT_HINT).child(sh(a)))
    };
    div()
        .w_full()
        .h(u(36.))
        .flex_none()
        .px(u(20.))
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(color(STATUS_RULE))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(u(22.))
                .child(
                    text_w(TYPE_META, TEXT, WEIGHT_MEDIUM)
                        .flex_none()
                        .child(sh(location)),
                )
                .child(text(TYPE_META, TEXT_HINT).flex_none().child(sh(position)))
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .min_w_0()
                        .truncate()
                        .child(sh(sort)),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(u(22.))
                .children(hints.iter().map(hint)),
        )
}
