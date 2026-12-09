//! Menu-family compositions: sidebar and table rows, headers, selection bar, detail rows, tabs,
//! pick-up card, key/value rows, settings rows and the sheet container.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div};

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// Page title ("Home"), semibold at the menu title size.
pub fn page_title(t: &str) -> Div {
    text_w(TYPE_MENU_TITLE, TEXT, WEIGHT_SEMIBOLD).child(sh(t))
}

/// Sidebar item: a 36 px row on a 38 px pitch. `current` is the grey pill; unselected icons are
/// hint grey. `count` is mono hint grey, or accent text when `alert` ("Waiting on you").
pub fn side_row(i: Icon, label: &str, count: Option<u32>, alert: bool, current: bool) -> Div {
    let c = if current { TEXT } else { TEXT_SECONDARY };
    let mut r = list_row(if current {
        RowKind::Current
    } else {
        RowKind::Bare
    })
    .height(36.)
    .child(any(icon(
        i,
        u(15.),
        color(if current { TEXT } else { TEXT_HINT }),
    )))
    .child(any(text(TYPE_BODY, c).child(sh(label))))
    .child(any(div().flex_1()));
    if let Some(n) = count {
        r = r.child(any(mono(
            TYPE_META,
            if alert { ACCENT_TEXT } else { TEXT_HINT },
        )
        .child(sh(&n.to_string()))));
    }
    div().w_full().h(u(38.)).flex().items_center().child(r)
}

/// Sidebar section header ("Collections") with an optional add button.
pub fn sidebar_header(label: &str, add: bool) -> Div {
    let d = div()
        .w_full()
        .h(u(34.))
        .px(u(14.))
        .flex()
        .items_center()
        .justify_between()
        .child(text(TYPE_META, TEXT_HINT).child(sh(label)));
    if add {
        d.child(icon(Icon::Plus, u(14.), color(TEXT_HINT)))
    } else {
        d
    }
}

/// Sidebar footer: daemon state and a detail line.
pub fn daemon_footer(status: &str, detail: &str) -> Div {
    div()
        .w_full()
        .px(u(14.))
        .py(u(10.))
        .flex()
        .gap(u(10.))
        .border_t_1()
        .border_color(color(ROW_DIVIDER))
        .child(
            div()
                .pt(u(2.))
                .child(icon(Icon::Server, u(13.), color(TEXT_HINT))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(3.))
                .child(text(TYPE_META, TEXT_SECONDARY).child(sh(status)))
                .child(text(TYPE_META, TEXT_HINT).child(sh(detail))),
        )
}

/// One column of a table, shared by [`table_header`] and [`table_row`] so they always line up.
/// Fixed `width` columns are `flex_none`; a column without a width is the flexible one.
#[derive(Clone, Debug)]
pub struct Column {
    pub name: SharedString,
    pub width: Option<f32>,
    /// Name-like column: medium weight, primary text.
    pub strong: bool,
    pub align_end: bool,
}

pub fn column(name: impl Into<SharedString>) -> Column {
    Column {
        name: name.into(),
        width: None,
        strong: false,
        align_end: false,
    }
}

impl Column {
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }
    pub fn end(mut self) -> Self {
        self.align_end = true;
        self
    }
}

/// Content of one table cell.
#[derive(Clone, Debug)]
pub enum Cell {
    Text(SharedString),
    Mono(SharedString),
    /// State dot and a word ("waiting on you").
    Status(DotState, SharedString),
    /// Mono line over a hint line (the permission inbox row).
    TwoLine(SharedString, SharedString),
    Empty,
}

pub fn cell_text(t: impl Into<SharedString>) -> Cell {
    Cell::Text(t.into())
}
pub fn cell_mono(t: impl Into<SharedString>) -> Cell {
    Cell::Mono(t.into())
}
pub fn cell_status(d: DotState, t: impl Into<SharedString>) -> Cell {
    Cell::Status(d, t.into())
}
pub fn cell_two_line(a: impl Into<SharedString>, b: impl Into<SharedString>) -> Cell {
    Cell::TwoLine(a.into(), b.into())
}

/// Apply a column's sizing to a cell box.
fn sized(c: &Column, d: Div) -> AnyElement {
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

/// Width of the leading icon box and of the checkbox box, shared by header and rows.
const LEAD_W: f32 = 16.;

/// Table header: optional select-all checkbox, a spacer for the row icon, then the column names;
/// `sorted` marks the column the table is sorted by (brighter, with a chevron).
pub fn table_header(columns: &[Column], checkbox_col: bool, sorted: Option<usize>) -> ListRow {
    let mut r = list_row(RowKind::Plain).height(36.);
    if checkbox_col {
        r = r.child(any(checkbox(false)));
    }
    r = r.child(any(div().w(u(LEAD_W)).flex_none()));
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
        r = r.child(sized(c, d));
    }
    r
}

/// Group header inside a table ("Today 6"): the count is smaller and fainter than the label.
pub fn group_header(label: &str, count: u32) -> Div {
    div()
        .w_full()
        .h(u(32.))
        .pl(u(14.))
        .flex()
        .items_center()
        .gap(u(8.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .child(text(TYPE_META, TEXT_HINT).child(sh(label)))
        .child(mono(TYPE_MONO_TINY, TEXT_FAINT).child(sh(&count.to_string())))
}

/// Workspace table row. `columns` is the same slice the header got; `cells` pairs with it.
/// `checked` adds the checkbox column (marked rows pass `Some(true)`); `lead` is the icon before
/// the first cell. Two-line cells need `.height(66.)` on the returned row.
pub fn table_row(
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
    }
    r = r.child(any(div()
        .w(u(LEAD_W))
        .flex_none()
        .flex()
        .justify_center()
        .children(lead.map(|i| {
            let mark = matches!(i, Icon::AgentClaude | Icon::AgentCodex);
            let c = match (mark, cursor) {
                (true, true) => AGENT_MARK_ON_ACCENT,
                (true, false) => TEXT_SECONDARY,
                (false, true) => TEXT,
                (false, false) => TEXT_HINT,
            };
            icon(i, u(14.), color(c))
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
            Cell::Status(d, t) => text(TYPE_META, if cursor { TEXT } else { TEXT_SECONDARY })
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
        r = r.child(sized(c, body));
    }
    r
}

/// Card holding setting rows: one rounded card with hairline dividers between rows.
pub fn settings_card() -> Div {
    div()
        .w_full()
        .rounded(u(12.))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .flex()
        .flex_col()
}

/// Setting row (68 px): title and description at the left, the control at the right. Rows go in a
/// [`settings_card`]; `last` drops the divider. `focused` (the keys are on it) is a faint fill,
/// rounded, with the divider hidden (menu.css `.pm .srow.focus`).
pub fn setting_row(
    title: &str,
    description: &str,
    control: AnyElement,
    focused: bool,
    last: bool,
) -> Div {
    let r = div()
        .w_full()
        .min_h(u(68.))
        .h(u(68.))
        .px(u(18.))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM).child(sh(title)))
                .child(text(TYPE_SETTING_DESC, TEXT_HINT).child(sh(description))),
        )
        .child(control);
    page_row(r, focused, last)
}

/// A row of a settings page in its card (menu.css `.pm .srow`): rounded, a divider under it
/// unless it is `last`; `focused`, the faint fill with the divider kept but transparent, so the
/// rows do not move.
pub fn page_row<E: Styled>(r: E, focused: bool, last: bool) -> E {
    let r = r.rounded(u(PAGE_ROW_RADIUS));
    let r = if focused {
        r.bg(color_a(PAGE_ROW_FOCUS_A))
    } else {
        r
    };
    if last {
        r
    } else if focused {
        r.border_b_1().border_color(gpui::transparent_black())
    } else {
        r.border_b_1().border_color(color(ROW_DIVIDER))
    }
}

/// Sheet container (settings over the menu): rounded, card fill, hairline outline.
pub fn sheet() -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .rounded(u(16.))
        .bg(color(MENU_CARD))
        .border_1()
        .border_color(color(CONTROL_BORDER))
}

/// Count / sub-line on the accent cursor row (menu-4 School count, misc-6 cursor sub-line).
pub const ON_ACCENT_SOFT: u32 = 0xDEC9C1;

/// Soft shadow of the settings sheet: ~30 px blur, 50% black, slight drop.
pub fn sheet_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(0x00000080),
        offset: gpui::point(gpui::px(0.), gpui::px(8.)),
        blur_radius: gpui::px(30.),
        spread_radius: gpui::px(0.),
    }]
}

// Settings sheet additions (misc-7).

/// Left column of the settings sheet, a step darker than the sheet. Sampled from
/// design/misc/misc-7-settings-sheet.png at (800,1200); not in the handoff table.
pub const SHEET_SIDE: u32 = 0x181716;

/// Sheet outline and card borders sampled from misc-7.
pub const SHEET_BORDER: u32 = 0x2E2D2B;
pub const SHEET_CARD_BORDER: u32 = 0x2C2B2A;

/// A section row of the settings sheet's list (`.cm-sl .sn`): 36 high, the current one in the
/// accent at 22% with its icon in the accent text colour. `narrow`: the 172 px list, whose rows
/// are padded 10 instead of 14.
pub fn sheet_nav_row(i: Icon, label: &str, current: bool, narrow: bool) -> Div {
    let (text_c, icon_c) = if current {
        (TEXT, ACCENT_TEXT)
    } else {
        (TEXT_SECONDARY, TEXT_HINT)
    };
    let row = div()
        .w_full()
        .h(u(36.))
        .px(u(if narrow { 10. } else { 14. }))
        .flex()
        .items_center()
        .gap(u(12.))
        .rounded(u(8.));
    let row = if current {
        row.bg(color_a(SHEET_NAV_CURRENT_A))
    } else {
        row
    };
    row.child(icon(i, u(15.), color(icon_c))).child(
        text(13.75, text_c)
            .line_height(gpui::relative(HUB_LINE_HEIGHT))
            .child(sh(label)),
    )
}

/// The dim and the bottom-centre placement of a keys sheet (`.cm-keys-wrap`, menu.css 248-258),
/// around the [`keys_panel`]. The caller adds the click that closes it.
pub fn keys_sheet(panel: Div) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_end()
        .justify_center()
        .pb(u(20.))
        .bg(color_a(KEYS_SCRIM_A))
        .child(panel)
}

/// How a keys sheet lays its groups out: rows per column, and the width of the keycap column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeysGrid {
    pub rows: usize,
    pub key_w: f32,
}

impl KeysGrid {
    /// The Hub's sheets (menu.css `.cm-keys .kg`): columns of four, keycaps in 62.
    pub const HUB: KeysGrid = KeysGrid {
        rows: 4,
        key_w: 62.,
    };
    /// The canvas's sheet (index.html `.cm-keyshost`): "Claude asks" has five rows and `y a n d`
    /// is four keycaps wide.
    pub const CANVAS: KeysGrid = KeysGrid {
        rows: 5,
        key_w: 104.,
    };
}

/// The Hub's keys panel ([`keys_panel_in`] with [`KeysGrid::HUB`]).
pub fn keys_panel(title: &str, hint: &str, groups: &[(&str, Vec<(String, String)>)]) -> Div {
    keys_panel_in(KeysGrid::HUB, title, hint, groups)
}

/// The panel of a keys sheet: at most 700 wide, 24 from the window's sides; `title` with `hint`
/// at the right, then the groups side by side, each `(heading, [(keycaps, what it does)])` in
/// columns of `grid.rows` rows.
pub fn keys_panel_in(
    grid: KeysGrid,
    title: &str,
    hint: &str,
    groups: &[(&str, Vec<(String, String)>)],
) -> Div {
    let group = |(heading, rows): &(&str, Vec<(String, String)>)| {
        let col = |chunk: &[(String, String)]| {
            div()
                .flex()
                .flex_col()
                .gap(u(10.))
                // The artifact's grid always has its row tracks, so a group of fewer
                // rows keeps the gaps of the empty ones (`repeat(4, auto)`).
                .pb(u(10. * grid.rows.saturating_sub(chunk.len()) as f32))
                .children(chunk.iter().map(|(keys, what)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(u(14.))
                        .child(
                            div()
                                .w(u(grid.key_w))
                                .flex_none()
                                .flex()
                                .gap(u(4.))
                                .children(keys.split_whitespace().map(|k| kbd(sh(k)).large())),
                        )
                        .child(text(TYPE_LABEL, TEXT_SECONDARY).child(sh(what)))
                }))
        };
        div()
            .flex()
            .flex_col()
            .child(text(TYPE_META, TEXT_HINT).mb(u(10.)).child(sh(heading)))
            .child(
                div()
                    .flex()
                    .gap(u(28.))
                    .children(rows.chunks(grid.rows).map(col)),
            )
    };
    div()
        .w_full()
        .max_w(u(700.))
        .mx(u(24.))
        .p(u(24.))
        .flex()
        .flex_col()
        .gap(u(16.))
        .rounded(u(14.))
        .bg(color(MENU_CARD))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .shadow(vec![gpui::BoxShadow {
            color: color_a(KEYS_SHADOW_A),
            offset: gpui::point(gpui::px(0.), gpui::px(16.)),
            blur_radius: gpui::px(40.),
            spread_radius: gpui::px(-8.),
        }])
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .child(text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM).child(sh(title)))
                .child(text(TYPE_META, TEXT_HINT).child(sh(hint))),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(u(36.))
                .gap_y(u(20.))
                .children(groups.iter().map(group)),
        )
}
