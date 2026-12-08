//! Menu additions: the workspace table header whose first column starts at the row icon (menu-1,
//! menu-4), not at the name text like [`table_header`].

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, Bounds, IntoElement, ParentElement, PathBuilder, Pixels, SharedString, Styled,
    canvas, div, point, px,
};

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
/// `RowKind::Current` is the quiet cursor (the sidebar has the keyboard): the pill behind the
/// cursor row's text (preview `.sbfoc .cm-tr.cur`).
pub fn ws_table_row(
    kind: RowKind,
    checked: Option<bool>,
    lead: Option<Icon>,
    columns: &[Column],
    cells: Vec<Cell>,
) -> ListRow {
    let cursor = matches!(kind, RowKind::Cursor | RowKind::Current);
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
            // The agent mark is lighter than a plain icon (preview `.cm-ag`), white-ish on the cursor row.
            let mark = matches!(i, Icon::AgentClaude | Icon::AgentCodex);
            let c = match (mark, cursor) {
                (true, true) => AGENT_MARK_ON_ACCENT,
                (true, false) => TEXT_SECONDARY,
                (false, true) => CURSOR_TEXT,
                (false, false) => TEXT_HINT,
            };
            icon(i, u(14.), color(c))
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
                    .debug_selector(move || format!("ws-head-{i}"))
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

/// Top-bar search field: 36 px grey pill, as wide as its box up to 560 (menu top bar).
pub fn top_search(placeholder: &str, key: Option<&str>) -> Div {
    search_field_sized(placeholder, key, 560., TYPE_SEARCH_HINT)
        .w_full()
        .max_w(u(560.))
        .h(u(36.))
        .px(u(12.))
        .gap(u(10.))
        .border_color(gpui::transparent_black())
        .min_w_0()
        .overflow_hidden()
}

/// Dim over the menu behind the settings sheet (misc-7: #131211 lands on #0D0C0B).
pub const SCRIM_MENU_A: u32 = 0x0C0C_0BAD;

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
/// `hot`: the pointer is on it and its bulge is open: the icon grows (x1.18) and brightens, the
/// badge hides (the bulge carries it).
pub fn menu_side_icon(i: Icon, count: Option<u32>, alert: bool, current: bool, hot: bool) -> Div {
    menu_side_icon_lead(
        icon(
            i,
            u(if hot { 15. * 1.18 } else { 15. }),
            color(if current || hot { TEXT } else { TEXT_HINT }),
        ),
        count,
        alert,
        current,
        hot,
    )
}

/// [`menu_side_icon`] with any leading element. An `alert` with a count is the badge at the
/// icon's top right; without a count, the small dot.
pub fn menu_side_icon_lead(
    lead: impl IntoElement,
    count: Option<u32>,
    alert: bool,
    current: bool,
    hot: bool,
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
        .children((alert && !hot).then(|| {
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
                    .children(k.split_whitespace().map(|k| kbd(sh(k)).soft())),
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

/// The sidebar's name field for a new collection (menu.css `.cm-addc` in a 38 px row): a grey
/// pill with an outline, the folder, the name typed so far and the caret, or the placeholder.
pub fn menu_name_field(typed: &str, placeholder: &str) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    let caret = div().w(u(1.5)).h(u(17.)).flex_none().bg(color(ACCENT_TEXT));
    let body = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .children((!typed.is_empty()).then(|| text(TYPE_BODY, TEXT).child(sh(typed))))
        .child(caret)
        .children(
            typed
                .is_empty()
                .then(|| text(TYPE_BODY, TEXT_HINT).child(sh(placeholder))),
        );
    div().w_full().h(u(38.)).flex().items_center().child(
        div()
            .w_full()
            .h(u(36.))
            .pl(u(14.))
            .pr(u(11.))
            .flex()
            .items_center()
            .gap(u(13.))
            .rounded(u(8.))
            .bg(color(PILL))
            .border_1()
            .border_color(color(KEYCAP_BORDER))
            .child(icon(Icon::FolderClosed, u(15.), color(TEXT_HINT)))
            .child(body),
    )
}

/// The Hub's toast (menu.css `.cm-toast`): one line, 600 13 px, on the window fill with the
/// popout outline and a soft drop. The caller places it (centred, [`TOAST_BOTTOM`] up).
pub fn menu_toast(msg: &str) -> Div {
    text_w(TYPE_LABEL, TEXT, WEIGHT_SEMIBOLD)
        .px(u(14.))
        .py(u(7.))
        .rounded(u(10.))
        .bg(color(WINDOW))
        .border(u(POPOUT_LINE_W))
        .border_color(color(POPOUT_LINE))
        // `BoxShadow` takes `Pixels` only (no rems, so not `u()`); the Hub is never zoomed.
        .shadow(vec![gpui::BoxShadow {
            color: color_a(TOAST_SHADOW_A),
            offset: point(px(0.), px(10.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
        }])
        .child(SharedString::from(msg.to_string()))
}

/// The keyboard focus ring (menu.css `.cm-new.kfoc`): a 2 px gap in the app's dark, then 2 px of
/// the text colour, outside the element.
pub fn focus_ring() -> Vec<gpui::BoxShadow> {
    // `BoxShadow` takes `Pixels` only (no rems, so not `u()`); the Hub is never zoomed.
    let ring = |c, spread| gpui::BoxShadow {
        color: c,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
    };
    vec![ring(color(TEXT), 4.), ring(color(FOCUS_RING_GAP), 2.)]
}

/// Bulge body height and fillet radius (design px).
pub const BULGE_H: f32 = 52.;
pub const BULGE_FILLET: f32 = 12.;
/// Transparent strip left of the body, as wide as the sidebar's side padding: the element reaches
/// back to the icon's edge, so the pointer never crosses a gap from the icon onto the bulge.
pub const BULGE_LEAD: f32 = 12.;

/// The collapsed sidebar's hover bulge: the sidebar's own dark swelling out over the card from its
/// right edge (x = `BULGE_LEAD` here), `BULGE_H` tall, convex 12 px right corners and concave 12 px fillets
/// where it leaves the edge. The element is `BULGE_H + 2 * BULGE_FILLET` tall: the fillets stick
/// out above and below the body. Shows the label and the count; the caller places it.
pub fn menu_bulge(label: &str, count: Option<u32>, alert: bool) -> Div {
    let shape = canvas(
        |_, _, _| {},
        |b: Bounds<Pixels>, _, window, _| {
            let k = b.size.height / (BULGE_H + 2. * BULGE_FILLET);
            let (f, r) = (BULGE_FILLET * k, BULGE_FILLET * k);
            let (x0, x1) = (b.origin.x, b.origin.x + b.size.width);
            let (y0, y1) = (b.origin.y + f, b.origin.y + b.size.height - f);
            let mut p = PathBuilder::fill();
            let rad = point(f, f);
            // Left edge up to the top fillet, the fillet, along the top, the convex corner,
            // down the right side, back along the bottom, the lower fillet, and shut.
            p.move_to(point(x0, y0 - f));
            p.arc_to(rad, px(0.), false, false, point(x0 + f, y0));
            p.line_to(point(x1 - r, y0));
            p.arc_to(point(r, r), px(0.), false, true, point(x1, y0 + r));
            p.line_to(point(x1, y1 - r));
            p.arc_to(point(r, r), px(0.), false, true, point(x1 - r, y1));
            p.line_to(point(x0 + f, y1));
            p.arc_to(rad, px(0.), false, false, point(x0, y1 + f));
            p.close();
            if let Ok(path) = p.build() {
                window.paint_path(path, color(MENU_APP));
            }
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .left(u(BULGE_LEAD));
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .relative()
        .pl(u(BULGE_LEAD))
        .h(u(BULGE_H + 2. * BULGE_FILLET))
        .flex()
        .items_center()
        .child(shape)
        .child(
            div()
                .relative()
                .pl(u(6.))
                .pr(u(18.))
                .flex()
                .items_center()
                .gap(u(12.))
                .child(text(TYPE_BODY, TEXT).child(sh(label)))
                .children(count.map(|n| {
                    if alert {
                        side_badge(n).into_any_element()
                    } else {
                        mono(TYPE_META, TEXT_HINT)
                            .child(sh(&n.to_string()))
                            .into_any_element()
                    }
                })),
        )
}
