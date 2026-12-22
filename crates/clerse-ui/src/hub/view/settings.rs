//! The settings sheet (misc-7, artifact `settingsSheet`): a section list at the left, the page of
//! the current section at the right, a footer with `? keys`. The root dims the Hub and places
//! this 1120 x 848 sheet; at 1600 x 1000 it sits at x 240, y 84.
mod cost;

use super::Tx;
use super::sh;
use super::shell::icon_of;
use crate::derive::agent_look;
use crate::hub::live::{Click, SheetAction, SheetUi, UiAction, slider_value, track_fraction};
use crate::hub::model::*;
use clerse_protocol::AccountId;
use clerse_theme::components::*;
use clerse_theme::motion;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Bounds, Div, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, RenderOnce, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement, Styled, canvas, div, prelude::FluentBuilder, relative,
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
                .on_click(tx.on(Click::SheetKeys))
                .child(menu_key_hint("?", "keys")),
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
        let (b, min, max, step) = (bounds.clone(), t.min, t.max, t.step);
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
                step,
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
                .map(|d| {
                    if dragging {
                        d.cursor(gpui::CursorStyle::ClosedHand)
                    } else {
                        d.cursor(gpui::CursorStyle::OpenHand)
                    }
                })
                .on_mouse_down(MouseButton::Left, down)
                .child(slider(t.fraction(), TRACK_W))
                .child(follow),
        )
        // `.pm .v`: at least 46 wide, right-aligned; the real value, even outside the track.
        .child(
            mono(TYPE_LABEL, TEXT)
                .min_w(u(46.))
                .text_right()
                .child(sh(&format!("{} {}", t.shown, t.unit))),
        )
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

/// A press on page row `i` hands the page the keys, on that row (menu.js: a click on `.pm`).
/// A press, not a click: the controls in the row (the choice's button, the slider, a rule's `x`)
/// take their own click after it.
fn row_press(
    tx: &Tx,
    i: usize,
) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    let tx = tx.clone();
    move |_, w, cx| tx.send(Click::PageRow(i), w, cx)
}

/// The body of the Permissions page (menu.js `makePerms`): one card with the timeout, what a
/// timeout does and (live) the model; the always-allowed tools with their count; the note.
fn permissions(p: &Permissions, tx: &Tx, local: &SheetUi) -> Div {
    let t = &p.timeout;
    let w = &p.when_passes;
    let when_last = p.model.is_none();
    let count = p.rules.iter().filter(|r| !r.leaving).count();
    div()
        .mt(u(22.))
        .flex()
        .flex_col()
        .debug_selector(|| "settings-permissions".into())
        .child(
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .child(
                    setting_row(
                        &t.label,
                        &t.description,
                        slider_control(t, local.dragging, tx),
                        t.focused,
                        false,
                    )
                    .cursor_pointer()
                    .debug_selector(|| "settings-row-timeout".into())
                    .on_mouse_down(MouseButton::Left, row_press(tx, 0)),
                )
                .child(
                    setting_row(
                        &w.label,
                        w.options.get(w.selected).map_or("", |o| o.1.as_str()),
                        when_choice(w, tx),
                        w.focused,
                        when_last,
                    )
                    .cursor_pointer()
                    .debug_selector(|| "settings-row-when".into())
                    .on_mouse_down(MouseButton::Left, row_press(tx, 1)),
                )
                .children(p.model.as_ref().map(|m| {
                    model_row(m, tx)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, row_press(tx, 2))
                })),
        )
        // `.lb`: "Always allowed", its count, and the right-aligned lifetime note.
        .child(
            div()
                .mt(u(20.))
                .mb(u(10.))
                .flex()
                .items_baseline()
                .gap(u(8.))
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child("Always allowed"))
                .child(mono(TYPE_META, TEXT_FAINT).child(sh(&count.to_string())))
                .child(div().flex_1())
                .child(text(TYPE_META, TEXT_FAINT).child("until the daemon restarts")),
        )
        .child(RulesCard {
            rows: p.rules.clone(),
            tx: tx.clone(),
            first_row: if p.model.is_some() { 3 } else { 2 },
        })
        .child(
            text(TYPE_META, TEXT_FAINT)
                .mt(u(12.))
                .line_height(relative(1.5))
                .child("Covers the whole tool in that canvas."),
        )
}

/// "When the timeout passes": the choice's button and, open, its menu. A click on the button
/// opens it (the keys go to its row); a press outside closes it.
fn when_choice(w: &DropdownSetting, tx: &Tx) -> AnyElement {
    let open = w.open.is_some();
    let name = w.options.get(w.selected).map_or("", |o| o.0.as_str());
    let (a, b, c) = (tx.clone(), tx.clone(), tx.clone());
    choice(
        "settings-when",
        div()
            .id("settings-when-button")
            .debug_selector(|| "settings-when-button".into())
            .on_click(move |_, win, cx| a.send(Click::When(!open), win, cx))
            .child(choice_button(sh(name), open)),
        w.options.iter().map(|(n, d)| (sh(n), sh(d))).collect(),
        w.selected,
        w.open,
    )
    .on_pick(move |i, win, cx| b.send(Click::WhenPick(i), win, cx))
    .on_dismiss(move |win, cx| c.send(Click::Dismiss, win, cx))
    .into_any_element()
}

/// The always-allowed tools' card (`.pm-rules`): four rows tall, then it scrolls. When the keys
/// move to another rule it is scrolled into view (menu.js `scrollIntoView({block: 'nearest'})`).
#[derive(IntoElement)]
struct RulesCard {
    rows: Vec<AllowedRow>,
    tx: Tx,
    /// The page row of the first rule (after the card's rows).
    first_row: usize,
}

impl RenderOnce for RulesCard {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let state = window.use_keyed_state("settings-rules-scroll", cx, |_, _| {
            (ScrollHandle::new(), None::<usize>)
        });
        let focused = self.rows.iter().position(|r| r.focused);
        let handle = state.update(cx, |(h, last), _| {
            if focused != *last {
                if let Some(i) = focused {
                    h.scroll_to_item(i);
                }
                *last = focused;
            }
            h.clone()
        });
        let card = settings_card()
            .border_color(color(SHEET_CARD_BORDER))
            .id("settings-rules")
            .debug_selector(|| "settings-rules".into())
            .track_scroll(&handle)
            .max_h(u(RULES_MAX_H))
            .overflow_y_scroll();
        if self.rows.is_empty() {
            // `.empty`: "Nothing yet. [a] in Waiting adds one."
            return card
                .child(
                    div()
                        .px(u(18.))
                        .py(u(20.))
                        .flex()
                        .items_center()
                        .gap(u(5.))
                        .debug_selector(|| "settings-rules-empty".into())
                        .child(
                            text(TYPE_LABEL, TEXT_HINT)
                                .line_height(relative(1.5))
                                .child("Nothing yet."),
                        )
                        .child(kbd("a"))
                        .child(
                            text(TYPE_LABEL, TEXT_HINT)
                                .line_height(relative(1.5))
                                .child("in Waiting adds one."),
                        ),
                )
                .into_any_element();
        }
        let n = self.rows.len();
        let mut live = 0;
        let rows: Vec<AnyElement> = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                let row = self.first_row + live;
                if !r.leaving {
                    live += 1;
                }
                rule_row(r, row, i + 1 == n, &self.tx)
            })
            .collect();
        thin_scroll(
            "settings-rules-thumb",
            handle,
            div().flex().flex_col(),
            card.children(rows),
        )
        .into_any_element()
    }
}

/// One always-allowed tool (`.pm .rule`): its icon, the tool in mono and "in {canvas}" at the
/// left; "since {time}" and the `x` (shown on hover or focus) at the right. A removed one folds
/// shut where it was (`.rule.out`).
fn rule_row(r: AllowedRow, row: usize, last: bool, tx: &Tx) -> AnyElement {
    let group = SharedString::from(format!("settings-rule-{}", r.id));
    let x = {
        let tx = tx.clone();
        let id = r.id;
        div()
            .id(("settings-rule-x", r.id as usize))
            .debug_selector(move || format!("settings-rule-x-{id}"))
            .p(u(4.))
            .rounded(u(6.))
            .cursor_pointer()
            .group("settings-rule-x")
            .when(!r.focused, |d| d.opacity(0.))
            .group_hover(group.clone(), |s| s.opacity(1.))
            .hover(|s| s.bg(color_a(CHOICE_HOVER_A)))
            .on_click(move |_, w, cx| tx.send(Click::RemoveRule(id), w, cx))
            .child(
                icon(Icon::X, u(12.), color(TEXT_HINT))
                    .group_hover("settings-rule-x", |s| s.text_color(color(TEXT))),
            )
    };
    let id = r.id;
    let el = div()
        .w_full()
        .h(u(RULE_ROW_H))
        .flex_none()
        .px(u(18.))
        .flex()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .group(group)
        .debug_selector(move || format!("settings-rule-{id}"))
        .on_mouse_down(MouseButton::Left, row_press(tx, row))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(icon(icon_of(r.glyph), u(15.), color(TEXT_HINT)))
                .child(
                    mono(TYPE_RULE_TOOL, TEXT)
                        .font_weight(WEIGHT_MEDIUM)
                        .child(sh(&r.tool)),
                )
                .child(mono(TYPE_MONO_CODE, TEXT_HINT).child(sh(&format!("in {}", r.project)))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(14.))
                .child(text(TYPE_MONO_CODE, TEXT_HINT).child(sh(&format!("since {}", r.since))))
                .child(x),
        );
    let el = page_row(el, r.focused, last || r.leaving);
    if !r.leaving {
        return el.into_any_element();
    }
    // Removed: it fades, then folds shut (with motion off it is drawn shut at once).
    clerse_theme::motion::timeline(
        el.overflow_hidden(),
        ("settings-rule-out", r.id as usize),
        clerse_theme::motion::RULE_FOLD.total_ms(),
        |d, ms| {
            let (opacity, height) = clerse_theme::motion::rule_out(ms);
            d.opacity(opacity).h(u(RULE_ROW_H * height))
        },
    )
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
    // Last in the card (H7b: under the timeout's choice).
    setting_row(&m.label, &m.description, control, m.focused, true)
}

/// The Daemon page's card: label at the left, the value in mono at the right, 68 high each
/// (`.cm-scard` with `.srow`s, menu.js 738-740).
fn daemon(rows: &[(String, String)]) -> Div {
    let card = settings_card()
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
        }));
    column().child(card)
}

/// Under that card: every command that runs in the background, each with a Stop. The only place
/// that has the ones whose chat or branch is gone.
fn shells(of: &[RunningShell], tx: &Tx) -> Div {
    let head = text_w(TYPE_LABEL, TEXT_SECONDARY, WEIGHT_MEDIUM)
        .mt(u(22.))
        .mb(u(8.))
        .child("Running in the background");
    let one_line = |d: Div| d.overflow_hidden().text_ellipsis();
    let n = of.len();
    let rows = of.iter().enumerate().map(|(i, s)| {
        let id = s.id;
        let what = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(u(3.))
            .child(one_line(mono(TYPE_MONO_CODE, TEXT)).child(sh(&s.command)))
            .child(one_line(text(TYPE_SETTING_DESC, TEXT_HINT)).child(sh(&s.place)));
        let row = div()
            .w_full()
            .h(u(RULE_ROW_H))
            .px(u(18.))
            .flex()
            .items_center()
            .gap(u(14.))
            .debug_selector(move || format!("settings-shell-{id}"))
            .child(what)
            .child(
                text(TYPE_SETTING_DESC, TEXT_HINT)
                    .flex_none()
                    .child(sh(&s.time)),
            )
            .child(
                quiet_button(format!("settings-shell-stop-{id}"), "Stop", TEXT_SECONDARY)
                    .mr(u(-8.))
                    .on_click(tx.on(Click::StopShell(id))),
            );
        match i + 1 < n {
            true => row.border_b_1().border_color(color(ROW_DIVIDER)),
            false => row,
        }
    });
    let none = (n == 0).then(|| {
        (div().px(u(18.)).py(u(16.))).child(text(TYPE_LABEL, TEXT_HINT).child("None right now."))
    });
    let card = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .children(none)
        .children(rows);
    column().child(head).child(card)
}

/// The Usage page (menu.js 739-746, menu.css 416-437): a block per account, each a header that
/// folds the card of limit bars (or the empty notice) under it.
fn usage(accounts: &[Usage], tx: &Tx) -> Div {
    div()
        .flex()
        .flex_col()
        .debug_selector(|| "settings-usage".into())
        .children(accounts.iter().flat_map(|a| {
            let card = UsageFold {
                account: a.account,
                look: agent_look(a.driver),
                shut: a.shut,
                rows: a.rows.clone(),
            };
            [
                usage_header(a, tx).into_any_element(),
                card.into_any_element(),
            ]
        }))
}

/// An element id that is the account's own.
fn of(name: &'static str, account: AccountId) -> (&'static str, u64) {
    (name, account as u64)
}

fn usage_header(a: &Usage, tx: &Tx) -> Stateful<Div> {
    let id = a.account;
    let chevron = turning_icon(
        of("settings-usage-chevron", id),
        Icon::ChevronDown,
        13.,
        TEXT_HINT,
        if a.shut {
            -std::f32::consts::FRAC_PI_2
        } else {
            0.
        },
        motion::USAGE_CHEVRON,
    );
    div()
        .id(of("settings-usage-header", id))
        .debug_selector(move || format!("settings-usage-header-{id}"))
        .mt(u(10.))
        .mb(u(6.))
        .h(u(USAGE_HEADER_H))
        .px(u(10.))
        .rounded(u(PAGE_ROW_RADIUS))
        .flex()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .when(a.focused, |d| d.bg(color_a(PAGE_ROW_FOCUS_A)))
        .hover(|s| s.bg(color_a(PAGE_ROW_FOCUS_A)))
        .on_click(tx.on(Click::UsageFold(id)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(chevron)
                .child(agent_look(a.driver).colour_icon())
                .child(
                    text_w(TYPE_LABEL, TEXT_SECONDARY, WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&a.name)),
                )
                .children((!a.summary.is_empty()).then(|| {
                    // `.sum.cm-mono`.
                    mono(TYPE_META, TEXT_HINT)
                        .font_weight(WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .ml(u(4.))
                        .debug_selector(move || format!("settings-usage-summary-{id}"))
                        .child(sh(&a.summary))
                })),
        )
        .children((!a.updated.is_empty()).then(|| {
            text(TYPE_META, TEXT_FAINT)
                .line_height(relative(HUB_LINE_HEIGHT))
                .debug_selector(move || format!("settings-usage-updated-{id}"))
                .child(sh(&a.updated))
        }))
}

/// An account's card, folding smoothly between open and shut (`.cm-ufold`, menu.css 432-434:
/// 260 ms height, 200 ms opacity). First drawn it is just open or shut.
#[derive(IntoElement)]
struct UsageFold {
    account: AccountId,
    look: AgentLook,
    shut: bool,
    rows: Vec<UsageRow>,
}

impl RenderOnce for UsageFold {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let open = if self.shut { 0. } else { 1. };
        let id = self.account;
        let height = motion::glide(
            of("settings-usage-fold", id),
            open,
            motion::USAGE_FOLD,
            window,
            cx,
        );
        let fade = motion::glide(
            of("settings-usage-fade", id),
            open,
            motion::USAGE_FADE,
            window,
            cx,
        );
        if height == 0. && fade == 0. {
            return div().into_any_element();
        }
        let card = usage_card(id, self.look, &self.rows);
        if height == 1. && fade == 1. {
            return card.into_any_element();
        }
        let full_h = if self.rows.is_empty() {
            54.
        } else {
            self.rows.len() as f32 * USAGE_ROW_H + 2.
        };
        div()
            .overflow_hidden()
            .max_h(u(full_h * height))
            .opacity(fade)
            .child(card)
            .into_any_element()
    }
}

fn usage_card(id: AccountId, look: AgentLook, rows: &[UsageRow]) -> Div {
    let card = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .debug_selector(move || format!("settings-usage-card-{id}"));
    if rows.is_empty() {
        return card.child(
            div()
                .px(u(18.))
                .py(u(16.))
                .debug_selector(move || format!("settings-usage-empty-{id}"))
                .child(
                    text(TYPE_LABEL, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child("No report yet. Usage appears after your first chat."),
                ),
        );
    }
    let n = rows.len();
    card.children(rows.iter().enumerate().map(|(i, r)| {
        let row = div()
            .w_full()
            .h(u(USAGE_ROW_H))
            .px(u(18.))
            .flex()
            .items_center()
            .justify_between()
            .debug_selector(move || format!("settings-usage-row-{id}-{i}"))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(10.))
                    .child(
                        text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM)
                            .line_height(relative(HUB_LINE_HEIGHT))
                            .child(sh(&r.label)),
                    )
                    .child(
                        text_w(TYPE_SETTING_DESC, TEXT_HINT, WEIGHT_MEDIUM)
                            .line_height(relative(HUB_LINE_HEIGHT))
                            .child(sh(&r.resets)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(26.))
                    .child(
                        usage_bar(look, r.percent)
                            .debug_selector(move || format!("settings-usage-bar-{id}-{i}")),
                    )
                    .child(
                        mono(TYPE_LABEL, TEXT)
                            .line_height(relative(HUB_LINE_HEIGHT))
                            .w(u(USAGE_PCT_W))
                            .child(sh(&format!("{}%", r.percent))),
                    ),
            );
        if i + 1 < n {
            row.border_b_1().border_color(color(ROW_DIVIDER))
        } else {
            row
        }
    }))
}

/// A column as tall as its content.
fn column() -> Div {
    div().flex().flex_col().flex_none()
}

/// The page: title, subtitle, the section's body; then the footer, which stays when a short sheet
/// scrolls its body.
fn right(s: &Settings, tx: &Tx, local: &SheetUi) -> Div {
    let body = match &s.page {
        Page::Daemon(d) => daemon(&d.rows).child(shells(&d.shells, tx)),
        Page::Permissions(p) => permissions(p, tx, local),
        Page::Usage(accounts) => usage(accounts, tx),
        Page::Cost(c) => cost::cost(c, tx, local),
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
                // The page keeps its natural height, so a tall one overflows and scrolls (as a
                // flex child of the scroller it would shrink and be clipped instead).
                .child(
                    column()
                        .child(
                            text_w(22., TEXT, WEIGHT_SEMIBOLD)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .child(sh(&s.title)),
                        )
                        .children((!s.subtitle.is_empty()).then(|| {
                            text(13.2, TEXT_HINT)
                                .whitespace_normal()
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .mt(u(4.5))
                                .child(sh(&s.subtitle))
                        }))
                        .child(body),
                ),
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
