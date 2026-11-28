//! misc-7: the settings sheet (Permissions page). The root dims menu-1 and places this
//! 1120 x 848 sheet; in misc-7 it sits at x 240, y 84 of 1600 x 1000.
use super::Tx;
use super::shell::icon_of;
use crate::menu::*;
use crate::menu_live::{
    Click, MenuKind, SheetAction, SheetUi, UiAction, WHEN, slider_value, track_fraction,
};
use crate::views::fit;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Bounds, Div, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, canvas,
    div,
};
use std::{cell::Cell, rc::Rc};

pub const SIZE: (f32, f32) = (1120., 848.);

fn nav_icon(g: Glyph) -> Icon {
    match g {
        Glyph::Info => Icon::Info,
        Glyph::PanelTop => Icon::AppWindow,
        Glyph::Workflow => Icon::Flow,
        g => icon_of(g),
    }
}

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

/// 38 px search field (the theme's `search_field` is the 42 px top-bar one).
fn search(placeholder: &str) -> Div {
    div()
        .w(u(211.))
        .h(u(38.))
        .px(u(11.5))
        .flex()
        .items_center()
        .gap(u(10.5))
        .rounded(u(10.))
        .cursor_text()
        .bg(color(SELECTION_BAR))
        .border_1()
        .border_color(color(SHEET_SEARCH_BORDER))
        .child(icon(Icon::Search, u(15.), color(TEXT_HINT)))
        .child(text(TYPE_LABEL, TEXT_HINT).child(sh(placeholder)))
}

fn left(s: &Settings, tx: &Tx) -> Div {
    div()
        .w(u(236.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(u(2.))
        .px(u(14.))
        .pt(u(19.))
        .bg(color(SHEET_SIDE))
        .border_r_1()
        .border_color(color(STATUS_RULE))
        .child(div().pb(u(11.)).child(search(&s.search_placeholder)))
        .children(s.nav.iter().enumerate().map(|(i, n)| {
            let (kind, ic) = if n.current {
                (RowKind::Current, TEXT)
            } else {
                (RowKind::Bare, TEXT_HINT)
            };
            let c = if n.current { TEXT } else { TEXT_SECONDARY };
            // A section switches in place: the sheet's own state, nothing for the model.
            let tx = tx.clone();
            hit(("settings-nav", i))
                .on_click(move |_, _, cx| tx.sheet(SheetAction::Section(i), cx))
                .child(
                    list_row(kind)
                        .height(36.)
                        .child(any(icon(nav_icon(n.glyph), u(15.), color(ic))))
                        .child(any(text(13.75, c).child(sh(&n.label)))),
                )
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

/// `w`: the footer's width; hints that would reach "Saved to" drop from the right.
fn footer(s: &Settings, w: f32) -> Div {
    let left = fit::est_text("Saved to", TYPE_META) + fit::est_text(&s.saved_to, 12.) + 5.;
    let widths: Vec<f32> = s
        .hints
        .iter()
        .map(|h| {
            h.keys.split_whitespace().map(fit::est_kbd).sum::<f32>()
                + 12.
                + fit::est_text(&h.label, TYPE_META)
        })
        .collect();
    // `hints_that_fit` counts 40 px of padding and 22 px gaps; this footer has none and 18.
    let n = fit::hints_that_fit(w + 40., left, &widths);
    div()
        .h(u(53.))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(color(STATUS_RULE))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(5.))
                .child(text(TYPE_META, TEXT_HINT).child(sh("Saved to")))
                .child(mono(TYPE_MONO_SMALL, TEXT_SECONDARY).child(sh(&s.saved_to))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(18.))
                .children(s.hints.iter().take(n).map(|h| {
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .child(
                            div()
                                .flex()
                                .gap(u(6.))
                                .children(h.keys.split_whitespace().map(|k| kbd(sh(k)))),
                        )
                        .child(text(TYPE_META, TEXT_HINT).child(sh(&h.label)))
                })),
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

/// `w`: the pane's width.
fn right(s: &Settings, pane_w: f32, tx: &Tx, local: &SheetUi) -> Div {
    let t = &s.timeout;
    let slider_ctl = slider_control(t, local.dragging, tx);
    let w = &s.when_passes;
    // A short sheet scrolls its body; the footer stays.
    let body = div()
        .id("settings-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .child(text_w(22., TEXT, WEIGHT_SEMIBOLD).child(sh(&s.title)))
        .child(text(13.2, TEXT_HINT).mt(u(4.5)).child(sh(&s.subtitle)))
        .children(s.empty.then(|| {
            // A section the backend has nothing for (SPEC §7.7).
            text(TYPE_LABEL, TEXT_HINT)
                .mt(u(22.))
                .child("Nothing to set yet")
        }))
        .children((!s.empty).then(|| {
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .mt(u(22.))
                .child(setting_row(
                    &t.label,
                    &t.description,
                    slider_ctl,
                    t.focused,
                    false,
                ))
                .children(s.model.as_ref().map(|m| {
                    let control = if m.editing {
                        any(mono(TYPE_LABEL, TEXT).child(sh(&format!("{}\u{258F}", m.value))))
                    } else {
                        // UI-only: the list shows a pick, nothing is sent (`global/model` is
                        // written by the text edit, ↵ on this row).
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
                                UiAction::Open(MenuKind::Model)
                            })),
                            move |i, w, cx| b.send(Click::Ui(UiAction::Pick(i)), w, cx),
                            move |w, cx| c.send(Click::Dismiss, w, cx),
                        )
                    };
                    setting_row(&m.label, &m.description, control, m.focused, false)
                }))
                // Empty in the bare live sheet (no misc-7 sample rows).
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
                }))
        }))
        .children((!s.empty && !s.tool_timeouts.label.is_empty()).then(|| {
            div()
                .mt(u(21.))
                .flex()
                .flex_wrap()
                .gap(u(18.))
                .child(pair_list(&s.tool_timeouts))
                .child(pair_list(&s.always_allow))
        }))
        .children((!s.empty && !s.toggles.is_empty()).then(|| {
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .mt(u(16.5))
                .children(s.toggles.iter().enumerate().map(|(i, t)| {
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
                    if i + 1 < s.toggles.len() {
                        r.border_b_1().border_color(color(STATUS_RULE))
                    } else {
                        r
                    }
                }))
        }));
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .px(u(36.))
        .pt(u(28.))
        .child(body)
        .child(footer(s, pane_w - 72.))
}

/// Below this sheet width the settings nav column goes (the page stays).
const NAV_MIN_SHEET: f32 = 900.;

/// `(w, h)`: the sheet's size (`fit::overlay`: [`SIZE`] at 1600 x 1000, less in a smaller
/// window).
pub fn overlay(s: &Settings, (w, h): (f32, f32), tx: &Tx, local: &SheetUi) -> AnyElement {
    let nav = w >= NAV_MIN_SHEET;
    sheet()
        .border_color(color(SHEET_BORDER))
        .shadow(sheet_shadow())
        .w(u(w))
        .h(u(h))
        .flex_row()
        .overflow_hidden()
        .children(nav.then(|| left(s, tx)))
        .child(right(s, if nav { w - 236. } else { w }, tx, local))
        .into_any_element()
}
