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

/// Thread line in a details list: dot, name, right-aligned mono meta ("waiting" reads as accent text).
pub fn thread_row(state: DotState, name: &str, meta: &str) -> ListRow {
    let waiting = state == DotState::Waiting;
    list_row(RowKind::Plain)
        .height(34.)
        .child(any(div()
            .w(u(10.))
            .flex()
            .justify_center()
            .child(dot(state))))
        .child(any(text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM).child(sh(name))))
        .child(any(div().flex_1()))
        .child(any(mono(
            TYPE_MONO_SMALL,
            if waiting { ACCENT_TEXT } else { TEXT_HINT },
        )
        .child(sh(meta))))
}

/// Decided request on a 44 px pitch: check or cross with its word, the command in mono, the
/// workspace it came from, the time at the right.
pub fn decided_row(ok: bool, word: &str, command: &str, workspace: &str, time: &str) -> ListRow {
    let (i, c) = if ok {
        (Icon::Check, SUCCESS)
    } else {
        (Icon::X, DANGER)
    };
    list_row(RowKind::Plain)
        .height(44.)
        .child(any(icon(i, u(14.), color(c))))
        .child(any(text(TYPE_META, c)
            .w(u(112.))
            .flex_none()
            .child(sh(word))))
        .child(any(mono(TYPE_MONO_CODE, TEXT_SECONDARY).child(sh(command))))
        .child(any(mono(TYPE_META, TEXT_HINT).child(sh(workspace))))
        .child(any(div().flex_1()))
        .child(any(mono(TYPE_META, TEXT_HINT).child(sh(time))))
}

/// Selection bar that replaces a header while rows are marked: clear, count, actions
/// (`(key, label, kind)`; the first is the focused, raised one), then a trailing hint.
pub fn selection_bar(
    count: u32,
    actions: Vec<(&str, &str, ButtonKind)>,
    trailing: (&str, &str),
) -> Div {
    div()
        .w_full()
        .h(u(52.))
        .px(u(16.))
        .flex()
        .items_center()
        .gap(u(12.))
        .rounded(u(10.))
        .bg(color(SELECTION_BAR))
        .child(icon(Icon::X, u(15.), color(TEXT_HINT)))
        .child(
            text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD)
                .mr(u(4.))
                .child(sh(&format!("{count} selected"))),
        )
        .children(actions.into_iter().enumerate().map(|(i, (k, l, kind))| {
            button(
                l.to_string(),
                if i == 0 { ButtonKind::Raised } else { kind },
            )
            .key(k.to_string())
        }))
        .child(div().flex_1())
        .child(kbd(sh(trailing.0)))
        .child(text(TYPE_META, TEXT_HINT).child(sh(trailing.1)))
}

/// Underline tabs ("Details", "Activity"): the selected one is bright with a 2 px underline.
pub fn underline_tabs(items: &[&str], selected: usize) -> Div {
    div()
        .w_full()
        .flex()
        .gap(u(24.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .children(items.iter().enumerate().map(|(i, t)| {
            let on = i == selected;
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
        }))
}

/// Pick-up card on the menu home: workspace and collection, thread title with state dot, a
/// summary (`body`, sized by its content), then state text and a mono time. The parent sizes it.
pub fn pickup_card(
    workspace: &str,
    collection: &str,
    state: DotState,
    title: &str,
    body: impl IntoElement,
    status: &str,
    time: &str,
) -> Div {
    let waiting = state == DotState::Waiting;
    div()
        .w_full()
        .p(u(16.))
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
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child(sh(workspace)))
                .child(div().flex_1())
                .child(text(TYPE_META, TEXT_FAINT).child(sh(collection))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(div().w(u(10.)).flex().justify_center().child(dot(state)))
                .child(text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD).child(sh(title))),
        )
        .child(body)
        .child(
            div()
                .mt(u(6.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    text(TYPE_META, if waiting { ACCENT_TEXT } else { TEXT_HINT })
                        .child(sh(status)),
                )
                .child(mono(TYPE_META, TEXT_FAINT).child(sh(time))),
        )
}

/// Key / value row of a details pane. `mono_value` for paths and times.
pub fn kv_row(key: &str, value: &str, mono_value: bool) -> Div {
    let v = if mono_value {
        mono(TYPE_MONO_SMALL, TEXT)
    } else {
        text(TYPE_LABEL, TEXT)
    };
    div()
        .w_full()
        .h(u(27.))
        .flex()
        .items_center()
        .child(text(TYPE_LABEL, TEXT_HINT).w(u(104.)).child(sh(key)))
        .child(v.child(sh(value)))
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
/// [`settings_card`]; `last` drops the divider. `focused` draws the strong accent outline over
/// the row's edge (keyboard focus), not a fill.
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
    if focused {
        // The outline is an overlay over the row's full box, against the card's own edge.
        r.relative().child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .rounded(u(12.))
                .border_1()
                .border_color(color(ACCENT_OUTLINE)),
        )
    } else if last {
        r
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

// Organize screen additions: the selection bar laid out as menu-4 draws it.

/// Selection bar (menu-4): like [`selection_bar`] with the mockup's paddings and tighter button
/// gaps, so the trailing "ctrl a Select all" stays inside the bar.
pub fn organize_bar(
    count: u32,
    actions: Vec<(&str, &str, ButtonKind)>,
    trailing: (&str, &str),
) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .w_full()
        .h(u(52.))
        .pl(u(19.5))
        .pr(u(16.))
        .flex()
        .items_center()
        .gap(u(8.))
        .rounded(u(10.))
        .bg(color(SELECTION_BAR))
        .child(icon(Icon::X, u(15.), color(TEXT_HINT)))
        .child(
            text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD)
                .ml(u(5.))
                .mr(u(8.))
                .child(sh(&format!("{count} selected"))),
        )
        .children(actions.into_iter().enumerate().map(|(i, (k, l, kind))| {
            let b = button(
                l.to_string(),
                if i == 0 { ButtonKind::Raised } else { kind },
            )
            .key(k.to_string());
            div().ml(u(if i == 0 { 2.5 } else { 0. })).child(b)
        }))
        .child(div().flex_1().min_w_0())
        .child(kbd(sh(trailing.0)))
        .child(text(12.8, TEXT_HINT).child(sh(trailing.1)))
}

/// Count / sub-line on the accent cursor row (menu-4 School count, misc-6 cursor sub-line).
pub const ON_ACCENT_SOFT: u32 = 0xDEC9C1;

// Palette overlay (misc-5) pieces sampled from the mockup: panel border, input row with chip and
// `esc` keycap, and the settings sheet shadow (misc-7). Colours sampled from the mockups.

pub const PALETTE_BORDER: u32 = 0x3A3836;
pub const PALETTE_DIVIDER: u32 = 0x2C2B2A;
pub const PALETTE_CHIP_FILL: u32 = 0x2D2C2A;
pub const PALETTE_CHIP_BORDER: u32 = 0x3E3C39;
/// Text on the accent cursor row (mockup samples).
pub const ON_ACCENT_LABEL: u32 = 0xF7EEEA;
pub const ON_ACCENT_MATCH: u32 = 0xFFFFFF;
pub const ON_ACCENT_HINT: u32 = 0xD9C0B8;
pub const ON_ACCENT_KEY: u32 = 0xE8DBD7;

/// Palette panel with the mockup's border.
pub fn palette_panel_m(width: f32) -> Div {
    div()
        .w(u(width))
        .flex()
        .flex_col()
        .rounded(u(14.))
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(PALETTE_BORDER))
        .shadow(window_shadow())
        .overflow_hidden()
}

/// Input row: context chip, text slot, 30 x 15.5 `esc` keycap.
pub fn palette_input_row_m(chip_icon: Icon, chip: &str, slot: impl IntoElement) -> Div {
    div()
        .h(u(58.))
        .pl(u(10.))
        .pr(u(16.))
        .flex()
        .items_center()
        .gap(u(14.))
        .border_b_1()
        .border_color(color(PALETTE_DIVIDER))
        .child(
            div()
                .flex_none()
                .h(u(28.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(7.))
                .rounded(u(7.))
                .bg(color(PALETTE_CHIP_FILL))
                .border_1()
                .border_color(color(PALETTE_CHIP_BORDER))
                .child(icon(chip_icon, u(13.), color(TEXT_SECONDARY)))
                .child(
                    text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(chip.to_string())),
                ),
        )
        .child(div().flex_1().min_w_0().child(slot))
        .child(
            mono(11., TEXT_HINT)
                .w(u(30.))
                .h(u(15.5))
                .mt(u(5.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(4.5))
                .border_1()
                .border_color(color(KEYCAP_BORDER))
                .child("esc"),
        )
}

/// Soft shadow of the settings sheet: ~30 px blur, 50% black, slight drop.
pub fn sheet_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(0x00000080),
        offset: gpui::point(gpui::px(0.), gpui::px(8.)),
        blur_radius: gpui::px(30.),
        spread_radius: gpui::px(0.),
    }]
}

/// Keycap on the accent cursor row: light outline, light label.
pub fn kbd_on_accent(label: impl Into<SharedString>) -> Div {
    mono(TYPE_KEYCAP, ON_ACCENT_KEY)
        .h(u(18.))
        .min_w(u(18.))
        .px(u(4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(4.5))
        .flex_none()
        .border_1()
        .border_color(color(TEXT_SECONDARY))
        .child(label.into())
}

// Settings sheet additions (misc-7).

/// Left column of the settings sheet, a step darker than the sheet. Sampled from
/// design/misc/misc-7-settings-sheet.png at (800,1200); not in the handoff table.
pub const SHEET_SIDE: u32 = 0x181716;

/// Sheet outline and card borders sampled from misc-7.
pub const SHEET_BORDER: u32 = 0x2E2D2B;
pub const SHEET_CARD_BORDER: u32 = 0x2C2B2A;
pub const SHEET_SEARCH_BORDER: u32 = 0x3A3836;
