//! The settings sheet (misc-7, artifact `settingsSheet`): a section list at the left, the page of
//! the current section at the right, a footer with `? keys`. The root dims the Hub and places
//! this 1120 x 848 sheet; at 1600 x 1000 it sits at x 240, y 84.
use super::Tx;
use super::sh;
use super::shell::icon_of;
use crate::hub::live::{Click, SheetAction, SheetUi, UiAction, WHEN, slider_value, track_fraction};
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Bounds, Div, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, StatefulInteractiveElement, Styled, canvas, div, relative,
};
use std::{cell::Cell, rc::Rc};

pub const SIZE: (f32, f32) = (1120., 848.);

/// Below this sheet width the section list shrinks (`.cm-sheet.narrow`: the window under 948 px).
const NARROW_BELOW: f32 = 900.;

/// The section list: 236 wide, 172 in a narrow sheet (menu.css 112-115, 371-372).
fn left(nav: &[(Section, NavRow)], narrow: bool, tx: &Tx) -> Div {
    let side = if narrow { 10. } else { 14. };
    div()
        .w(u(if narrow { 172. } else { 236. }))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(u(2.))
        .px(u(side))
        .pt(u(19.))
        .bg(color(SHEET_SIDE))
        .border_r_1()
        .border_color(color(STATUS_RULE))
        .debug_selector(|| "settings-nav".into())
        .children(nav.iter().enumerate().map(|(i, (section, n))| {
            let row = sheet_nav_row(icon_of(n.glyph), &n.label, n.current, narrow);
            // A click picks the section in the model (the keys move with it).
            hit(("settings-nav", i))
                .debug_selector(move || format!("settings-nav-{i}"))
                .on_click(tx.on(Click::Section(*section)))
                .child(row)
        }))
}

/// A hairline-bordered card of `(mono name, dim right)` rows ending in an "Add" row.
fn pair_list(p: &PairList) -> Div {
    let mono_right = p.rows.iter().all(|(_, r)| r.ends_with(" s"));
    let cell = |l: &str, r: &str| {
        let right = if mono_right {
            mono(TYPE_MONO_SMALL, TEXT_SECONDARY)
        } else {
            text(TYPE_META, TEXT_HINT)
        };
        div()
            .h(u(40.))
            .px(u(17.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(color(STATUS_RULE))
            .child(mono(TYPE_MONO_CODE, TEXT).child(sh(l)))
            .child(right.child(sh(r)))
    };
    div()
        .flex_1()
        // A narrow sheet puts the two lists under each other (the row wraps).
        .min_w(u(260.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(&p.label)))
        .child(
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .children(p.rows.iter().map(|(l, r)| cell(l, r)))
                .child(
                    div()
                        .h(u(40.))
                        .px(u(17.))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(icon(Icon::Plus, u(14.), color(TEXT_HINT)))
                        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(&p.add))),
                ),
        )
}

/// The footer (`.cm-sfoot`): `? keys` at the right. There is no "Saved to": each change is a
/// `settings.set` to the daemon.
fn footer(tx: &Tx) -> Div {
    div()
        .h(u(36.))
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .border_t_1()
        .border_color(color(STATUS_RULE))
        .child(
            div()
                .id("settings-keys")
                .debug_selector(|| "settings-keys".into())
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(u(7.))
                .on_click(tx.on(Click::SheetKeys))
                .child(kbd("?").soft())
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child("keys"),
                ),
        )
}

/// Design width of the slider track and of its knob (`basic::slider`).
const TRACK_W: f32 = 202.;
const THUMB: f32 = 16.;

/// The timeout slider with its value. Press on the track sets the value and starts a drag; while
/// it is held, moves anywhere in the window follow it (the shown value updates live); on release
/// the value goes to the model once as `Click::Timeout` (the same `settings.set` the h / l keys
/// make). The track is taller than it looks so it is easy to hit.
fn slider_control(t: &SliderSetting, dragging: bool, tx: &Tx) -> AnyElement {
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let value_at = {
        let (b, min, max) = (bounds.clone(), t.min, t.max);
        move |x: Pixels| {
            let b = b.get();
            slider_value(
                track_fraction(
                    x.into(),
                    b.origin.x.into(),
                    b.size.width.into(),
                    TRACK_W,
                    THUMB,
                ),
                min,
                max,
            )
        }
    };
    let down = {
        let (tx, value_at) = (tx.clone(), value_at.clone());
        move |e: &gpui::MouseDownEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            tx.sheet(SheetAction::DragTo(value_at(e.position.x)), cx)
        }
    };
    // While held, window-wide listeners (registered each frame at paint) follow the pointer.
    let follow = {
        let (tx, value_at, b) = (tx.clone(), value_at, bounds.clone());
        canvas(
            move |bd, _, _| b.set(bd),
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                let (t1, v1) = (tx.clone(), value_at.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, _, _, cx| {
                    t1.sheet(SheetAction::DragTo(v1(e.position.x)), cx)
                });
                let (t2, v2) = (tx.clone(), value_at.clone());
                window.on_mouse_event(move |e: &MouseUpEvent, _, w, cx| {
                    if e.button == MouseButton::Left {
                        t2.sheet(SheetAction::DragEnd, cx);
                        t2.send(Click::Timeout(v2(e.position.x) as u64), w, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    };
    div()
        .flex()
        .items_center()
        .gap(u(26.))
        .child(
            div()
                .id("settings-slider")
                .relative()
                .w(u(TRACK_W))
                .h(u(40.))
                .flex()
                .items_center()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, down)
                .child(slider(t.fraction(), TRACK_W))
                .child(follow),
        )
        .child(mono(TYPE_LABEL, TEXT).child(sh(&format!("{} {}", t.value, t.unit))))
        .into_any_element()
}

/// What a dropdown lists, where its cursor is, and whether it is open.
struct DropList {
    rows: Vec<PopoverRow>,
    cursor: usize,
    open: bool,
}

/// A dropdown button (the model, the timeout action): its value and a chevron; open, the options
/// list under it. `open` is as drawn now: a click on the open button closes it (the outside-click
/// dismiss runs first and would be followed by a reopen).
fn dropdown(
    id: &'static str,
    value: &str,
    list: DropList,
    toggle: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    pick: impl Fn(usize, &mut gpui::Window, &mut gpui::App) + 'static,
    dismiss: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    popover(
        id,
        chip(sh(value)).dropdown().on_click(id, toggle),
        list.rows,
        list.cursor,
    )
    .open(list.open)
    .below()
    .width(200.)
    .on_pick(pick)
    .on_dismiss(dismiss)
    .into_any_element()
}

/// The body of the Permissions page: the timeout and model rows in one card, then whatever lists
/// and toggles the sheet has (none live yet).
fn permissions(p: &Permissions, tx: &Tx, local: &SheetUi) -> Div {
    let t = &p.timeout;
    let w = &p.when_passes;
    div()
        .flex()
        .flex_col()
        .child(
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .mt(u(22.))
                .child(setting_row(
                    &t.label,
                    &t.description,
                    slider_control(t, local.dragging, tx),
                    t.focused,
                    false,
                ))
                .children(p.model.as_ref().map(|m| model_row(m, tx)))
                // Empty in the live sheet (no misc-7 sample rows).
                .children((!w.label.is_empty()).then(|| {
                    let open = local.when_open;
                    let rows = WHEN
                        .iter()
                        .map(|o| popover_row(sh(o)).selected(*o == w.value))
                        .collect();
                    let (a, b, c) = (tx.clone(), tx.clone(), tx.clone());
                    let cursor = WHEN.iter().position(|o| *o == w.value).unwrap_or(0);
                    setting_row(
                        &w.label,
                        &w.description,
                        dropdown(
                            "settings-when",
                            &w.value,
                            DropList { rows, cursor, open },
                            move |_, _, cx| a.sheet(SheetAction::WhenOpen(!open), cx),
                            move |i, _, cx| b.sheet(SheetAction::WhenPick(i), cx),
                            move |_, cx| c.sheet(SheetAction::WhenOpen(false), cx),
                        ),
                        false,
                        true,
                    )
                })),
        )
        .children((!p.tool_timeouts.label.is_empty()).then(|| {
            div()
                .mt(u(21.))
                .flex()
                .flex_wrap()
                .gap(u(18.))
                .child(pair_list(&p.tool_timeouts))
                .child(pair_list(&p.always_allow))
        }))
        .children((!p.toggles.is_empty()).then(|| {
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .mt(u(16.5))
                .children(p.toggles.iter().enumerate().map(|(i, t)| {
                    let tx = tx.clone();
                    let r = div()
                        .id(("settings-toggle", i))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(MENU_HOVER)))
                        .on_click(move |_, _, cx| tx.sheet(SheetAction::Toggle(i), cx))
                        .h(u(54.))
                        .px(u(18.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(text(14.5, TEXT).child(sh(&t.label)))
                        .child(toggle(t.on));
                    if i + 1 < p.toggles.len() {
                        r.border_b_1().border_color(color(STATUS_RULE))
                    } else {
                        r
                    }
                }))
        }))
}

/// The model row: a text field while editing, else the dropdown of presets.
fn model_row(m: &TextSetting, tx: &Tx) -> Div {
    let control = if m.editing {
        any(mono(TYPE_LABEL, TEXT).child(sh(&format!("{}\u{258F}", m.value))))
    } else {
        // UI-only: the list shows a pick, nothing is sent (`global/model` is written by the text
        // edit, ↵ on this row).
        let open = m.menu.is_some();
        let rows = m.menu.as_ref().map_or(vec![], |d| {
            d.rows
                .iter()
                .map(|(l, on)| popover_row(sh(l)).selected(*on))
                .collect()
        });
        let (a, b, c) = (tx.clone(), tx.clone(), tx.clone());
        dropdown(
            "settings-model",
            &m.value,
            DropList {
                rows,
                cursor: m.menu.as_ref().map_or(0, |d| d.cursor),
                open,
            },
            a.on(Click::Ui(if open {
                UiAction::Close
            } else {
                UiAction::Open
            })),
            move |i, w, cx| b.send(Click::Ui(UiAction::Pick(i)), w, cx),
            move |w, cx| c.send(Click::Dismiss, w, cx),
        )
    };
    setting_row(&m.label, &m.description, control, m.focused, false)
}

/// The Daemon page's card: label at the left, the value in mono at the right, 68 high each
/// (`.cm-scard` with `.srow`s, menu.js 738-740).
fn daemon(rows: &[(String, String)]) -> Div {
    settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .mt(u(22.))
        .children(rows.iter().enumerate().map(|(i, (label, value))| {
            let row = div()
                .w_full()
                .h(u(68.))
                .px(u(18.))
                .flex()
                .items_center()
                .justify_between()
                .debug_selector(move || format!("settings-daemon-row-{i}"))
                .child(
                    text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(label)),
                )
                .child(
                    mono(TYPE_MONO_CODE, TEXT_SECONDARY)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(value)),
                );
            if i + 1 < rows.len() {
                row.border_b_1().border_color(color(ROW_DIVIDER))
            } else {
                row
            }
        }))
}

/// The page: title, subtitle, the section's body; then the footer, which stays when a short sheet
/// scrolls its body.
fn right(s: &Settings, tx: &Tx, local: &SheetUi) -> Div {
    let body = match &s.page {
        Page::Daemon(rows) => daemon(rows),
        Page::Permissions(p) => permissions(p, tx, local),
        // Their content arrives with their data (H7c, H7d): the title alone until then.
        Page::Usage | Page::Cost => div(),
    };
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .px(u(36.))
        .pt(u(28.))
        .child(
            div()
                // One scroll state per section: a new section starts at the top.
                .id((
                    "settings-body",
                    s.nav.iter().position(|(_, n)| n.current).unwrap_or(0),
                ))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .child(
                    text_w(22., TEXT, WEIGHT_SEMIBOLD)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&s.title)),
                )
                .children((!s.subtitle.is_empty()).then(|| {
                    text(13.2, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .mt(u(4.5))
                        .child(sh(&s.subtitle))
                }))
                .child(body),
        )
        .child(footer(tx))
}

/// `(w, h)`: the sheet's size (`fit::overlay`: [`SIZE`] at 1600 x 1000, less in a smaller
/// window).
pub fn overlay(s: &Settings, (w, h): (f32, f32), tx: &Tx, local: &SheetUi) -> AnyElement {
    sheet()
        .border_color(color(SHEET_BORDER))
        .shadow(sheet_shadow())
        .w(u(w))
        .h(u(h))
        .flex_row()
        .overflow_hidden()
        .debug_selector(|| "settings-sheet".into())
        .child(left(&s.nav, w < NARROW_BELOW, tx))
        .child(right(s, tx, local))
        .into_any_element()
}

/// The `?` sheet over the window: a press anywhere shows or hides it again (the panel keeps its
/// own presses).
pub fn keys(k: &KeysSheet, tx: &Tx) -> AnyElement {
    let groups: Vec<(&str, Vec<(String, String)>)> = k
        .groups
        .iter()
        .map(|g| (g.title.as_str(), g.rows.clone()))
        .collect();
    let close = tx.clone();
    let panel = keys_panel(&k.title, "? or esc closes", &groups)
        .occlude()
        .debug_selector(|| "settings-keys-panel".into());
    let wrap = keys_sheet(panel)
        .id("settings-keys-sheet")
        .debug_selector(|| "settings-keys-sheet".into())
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            close.send(Click::SheetKeys, w, cx)
        });
    clerse_theme::motion::animate(
        wrap,
        "settings-keys",
        clerse_theme::motion::base(),
        |w, t| w.pb(u(20. - 16. * (1. - t))).opacity(t),
    )
}
