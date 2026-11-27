//! Menu-family compositions: sidebar and table rows, headers, selection bar, detail rows, tabs,
//! pick-up card, key/value rows, settings rows and the sheet container.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div};

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// Sidebar item: a 36 px row on a 38 px pitch. `current` is the grey pill; `count` is mono hint
/// grey, or accent text when `alert` (the "Waiting on you" count).
pub fn side_row(i: Icon, label: &str, count: Option<u32>, alert: bool, current: bool) -> Div {
    let c = if current { TEXT } else { TEXT_SECONDARY };
    let mut r = list_row(if current {
        RowKind::Current
    } else {
        RowKind::Bare
    })
    .height(36.)
    .child(any(icon(i, u(16.), color(c))))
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

/// Column widths of the workspace table (design px).
const COLS: [f32; 4] = [210., 126., 90., 136.];

/// Table header: optional select-all checkbox, then the column names; `sorted` marks the column
/// the table is sorted by (it reads brighter, with a chevron).
pub fn table_header(checkbox_col: bool, sorted: usize) -> Div {
    let names = ["Name", "Collection", "Threads", "Agent", "Last active"];
    let mut r = div()
        .w_full()
        .h(u(36.))
        .pl(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER));
    if checkbox_col {
        r = r.child(checkbox(false));
    }
    r = r.child(div().w(u(16.)));
    for (i, n) in names.iter().enumerate() {
        let on = i == sorted;
        let mut c = text(TYPE_META, if on { TEXT } else { TEXT_HINT })
            .flex()
            .items_center()
            .gap(u(4.))
            .child(sh(n));
        if on {
            c = c.child(icon(Icon::ChevronDown, u(12.), color(TEXT)));
        }
        r = r.child(if i < COLS.len() { c.w(u(COLS[i])) } else { c });
    }
    r
}

/// Group header inside a table ("Today 6").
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
        .child(mono(TYPE_META, TEXT_HINT).child(sh(&count.to_string())))
}

/// Workspace table row: folder icon, name, collection, thread count, agent, last active.
/// `checked` adds the checkbox column (marked rows pass `Some(true)`).
pub fn table_row(kind: RowKind, checked: Option<bool>, cells: [&str; 5]) -> ListRow {
    let cursor = kind == RowKind::Cursor;
    let mut r = list_row(kind);
    if let Some(c) = checked {
        r = r.child(any(checkbox(c)));
    }
    let (name, dim, hint) = (
        TEXT,
        if cursor { TEXT } else { TEXT_SECONDARY },
        if cursor { TEXT } else { TEXT_HINT },
    );
    r.child(any(icon(
        Icon::Folder,
        u(17.),
        color(if cursor { TEXT } else { TEXT_HINT }),
    )))
    .child(any(text_w(TYPE_TABLE_ROW, name, WEIGHT_MEDIUM)
        .w(u(COLS[0] - 28.))
        .child(sh(cells[0]))))
    .child(any(text(TYPE_TABLE_ROW, dim)
        .w(u(COLS[1]))
        .child(sh(cells[1]))))
    .child(any(mono(TYPE_META, hint).w(u(COLS[2])).child(sh(cells[2]))))
    .child(any(text(TYPE_TABLE_ROW, dim)
        .w(u(COLS[3]))
        .child(sh(cells[3]))))
    .child(any(mono(TYPE_META, hint).child(sh(cells[4]))))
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

/// Decided request: check or cross with its word, the command in mono, the time at the right.
pub fn decided_row(ok: bool, word: &str, command: &str, time: &str) -> ListRow {
    let (i, c) = if ok {
        (Icon::Check, SUCCESS)
    } else {
        (Icon::X, DANGER)
    };
    list_row(RowKind::Plain)
        .height(34.)
        .child(any(icon(i, u(14.), color(c))))
        .child(any(text(TYPE_META, c).w(u(112.)).child(sh(word))))
        .child(any(mono(TYPE_MONO_CODE, TEXT_SECONDARY).child(sh(command))))
        .child(any(div().flex_1()))
        .child(any(mono(TYPE_META, TEXT_HINT).child(sh(time))))
}

/// Selection bar that replaces a header while rows are marked: clear, count, actions
/// (`(key, label, kind)`), then a trailing hint ("ctrl a", "Select all").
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
        .child(icon(Icon::X, u(16.), color(TEXT_HINT)))
        .child(
            text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD)
                .mr(u(4.))
                .child(sh(&format!("{count} selected"))),
        )
        .children(actions.into_iter().enumerate().map(|(i, (k, l, kind))| {
            // The first action is the focused one: raised fill and outline.
            let b = button(
                l.to_string(),
                if i == 0 { ButtonKind::Primary } else { kind },
            )
            .key(k.to_string());
            if i == 0 { b.focused(false) } else { b }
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
/// two-line summary (`body`), then state text and a mono time.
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
        .w(u(300.))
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
                .child(icon(Icon::Folder, u(15.), color(TEXT_HINT)))
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child(sh(workspace)))
                .child(div().flex_1())
                .child(text(TYPE_META, TEXT_HINT).child(sh(collection))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(div().w(u(10.)).flex().justify_center().child(dot(state)))
                .child(text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD).child(sh(title))),
        )
        .child(div().h(u(40.)).child(body))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    text(TYPE_META, if waiting { ACCENT_TEXT } else { TEXT_HINT })
                        .child(sh(status)),
                )
                .child(mono(TYPE_META, TEXT_HINT).child(sh(time))),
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

/// Setting row: title and description at the left, the control at the right. `focused` is the
/// keyboard-focus outline (the strong accent outline, not a fill).
pub fn setting_row(title: &str, description: &str, control: AnyElement, focused: bool) -> Div {
    let r = div()
        .w_full()
        .px(u(18.))
        .py(u(13.))
        .flex()
        .items_center()
        .justify_between()
        .rounded(u(10.))
        .border_1()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(3.))
                .child(text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM).child(sh(title)))
                .child(text(TYPE_META, TEXT_HINT).child(sh(description))),
        )
        .child(control);
    r.border_color(if focused {
        color(ACCENT_OUTLINE)
    } else {
        color(ROW_DIVIDER)
    })
}

/// Sheet container (settings over the menu): rounded, card fill, hairline outline.
pub fn sheet() -> Div {
    div()
        .rounded(u(16.))
        .bg(color(MENU_CARD))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .overflow_hidden()
}
