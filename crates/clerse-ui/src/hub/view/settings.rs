//! The settings sheet (misc-7, artifact `settingsSheet`): a section list at the left, the page of
//! the current section at the right, a footer with `? keys`. The root dims the Hub and places
//! this 1120 x 848 sheet; at 1600 x 1000 it sits at x 240, y 84.
use super::Tx;
use super::sh;
use super::shell::icon_of;
use crate::hub::live::{Click, SheetAction, SheetUi, UiAction, slider_value, track_fraction};
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::shapes::{CostBarGeom, cost_tip_position, cost_tip_shadow, paint_cost_chart};
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Bounds, Div, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, RenderOnce, ScrollHandle, SharedString,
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
                .cursor_pointer()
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
        // `.lb`: "Always allowed" and its count.
        .child(
            div()
                .mt(u(20.))
                .mb(u(10.))
                .flex()
                .items_baseline()
                .gap(u(8.))
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child("Always allowed"))
                .child(mono(TYPE_META, TEXT_FAINT).child(sh(&count.to_string()))),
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
            return card.child(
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
            );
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
        card.children(rows)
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
            .text_color(color(TEXT_HINT))
            .when(!r.focused, |d| d.opacity(0.))
            .group_hover(group.clone(), |s| s.opacity(1.))
            .hover(|s| s.bg(color_a(CHOICE_HOVER_A)).text_color(color(TEXT)))
            .on_click(move |_, w, cx| tx.send(Click::RemoveRule(id), w, cx))
            .child(icon(Icon::X, u(12.), color(TEXT_HINT)))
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
    clerse_theme::motion::animate_eased(
        el.overflow_hidden(),
        ("settings-rule-out", r.id as usize),
        clerse_theme::motion::dur(clerse_theme::motion::RULE_OUT_MS),
        |t| t,
        |d, t| {
            let (opacity, height) = clerse_theme::motion::rule_out(t);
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

/// The Usage page (menu.js 739-746, menu.css 416-437; Claude only): one foldable provider header
/// and its card of limit bars (or the empty notice).
fn usage(page: &Usage, tx: &Tx) -> Div {
    let chevron = icon(Icon::ChevronDown, u(13.), color(TEXT_HINT)).when(page.shut, |s| {
        s.with_transformation(gpui::Transformation::rotate(gpui::radians(
            -std::f32::consts::FRAC_PI_2,
        )))
    });
    let header = div()
        .id("settings-usage-header")
        .debug_selector(|| "settings-usage-header".into())
        .mt(u(10.))
        .mb(u(6.))
        .h(u(USAGE_HEADER_H))
        .px(u(10.))
        .rounded(u(PAGE_ROW_RADIUS))
        .flex()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .when(page.focused, |d| d.bg(color_a(PAGE_ROW_FOCUS_A)))
        .hover(|s| s.bg(color_a(PAGE_ROW_FOCUS_A)))
        .on_click(tx.on(Click::UsageFold))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(chevron)
                .child(icon(Icon::AgentClaude, u(15.), color(CLAUDE_BRAND)))
                .child(
                    text_w(TYPE_LABEL, TEXT_SECONDARY, WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&page.provider)),
                )
                .children((!page.summary.is_empty()).then(|| {
                    mono(TYPE_META, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .ml(u(4.))
                        .debug_selector(|| "settings-usage-summary".into())
                        .child(sh(&page.summary))
                })),
        )
        .children((!page.updated.is_empty()).then(|| {
            text(TYPE_META, TEXT_FAINT)
                .line_height(relative(HUB_LINE_HEIGHT))
                .debug_selector(|| "settings-usage-updated".into())
                .child(sh(&page.updated))
        }));
    div()
        .flex()
        .flex_col()
        .debug_selector(|| "settings-usage".into())
        .child(header)
        .child(UsageFold {
            shut: page.shut,
            rows: page.rows.clone(),
        })
}

/// The provider's card, folding smoothly between open and shut (`.cm-ufold`, menu.css 432-434:
/// 260 ms height, 200 ms opacity). Opens without animating on first draw; animates only when
/// `shut` flips interactively.
#[derive(IntoElement)]
struct UsageFold {
    shut: bool,
    rows: Vec<UsageRow>,
}

impl RenderOnce for UsageFold {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let state = window.use_keyed_state("settings-usage-fold", cx, |_, _| {
            (self.shut, 0_u64, None::<std::time::Instant>)
        });
        let dur = clerse_theme::motion::slow();
        let playing = state.update(cx, |(last, serial, since), _| {
            if *last != self.shut {
                *last = self.shut;
                *serial += 1;
                *since = (!dur.is_zero()).then(std::time::Instant::now);
            }
            let active =
                since.is_some_and(|at| at.elapsed() < dur + std::time::Duration::from_millis(50));
            if !active {
                *since = None;
            }
            active.then_some(*serial)
        });
        if self.shut && playing.is_none() {
            return div().into_any_element();
        }
        let full_h = if self.rows.is_empty() {
            54.
        } else {
            self.rows.len() as f32 * USAGE_ROW_H + 2.
        };
        let card = usage_card(&self.rows);
        let Some(serial) = playing else {
            return card.into_any_element();
        };
        let closing = self.shut;
        clerse_theme::motion::animate(
            div().overflow_hidden().child(card),
            ("settings-usage-fold", serial as usize),
            dur,
            move |d, t| {
                let k = if closing { 1. - t } else { t };
                d.max_h(u(full_h * k)).opacity(k)
            },
        )
    }
}

fn usage_card(rows: &[UsageRow]) -> Div {
    let card = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .debug_selector(|| "settings-usage-card".into());
    if rows.is_empty() {
        return card.child(
            div()
                .px(u(18.))
                .py(u(16.))
                .debug_selector(|| "settings-usage-empty".into())
                .child(
                    text(TYPE_LABEL, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child("No report yet. Usage appears after your first chat."),
                ),
        );
    }
    let n = rows.len();
    card.children(rows.iter().enumerate().map(|(i, r)| {
        let pct = r.percent.min(100);
        let fill_w = USAGE_BAR_W * (pct as f32 / 100.);
        let row = div()
            .w_full()
            .h(u(USAGE_ROW_H))
            .px(u(18.))
            .flex()
            .items_center()
            .justify_between()
            .debug_selector(move || format!("settings-usage-row-{i}"))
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
                        text(TYPE_SETTING_DESC, TEXT_HINT)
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
                        div()
                            .w(u(USAGE_BAR_W))
                            .h(u(USAGE_BAR_H))
                            .rounded(u(USAGE_BAR_RADIUS))
                            .bg(color(STATUS_RULE))
                            .overflow_hidden()
                            .debug_selector(move || format!("settings-usage-bar-{i}"))
                            .when(pct > 0, |b| {
                                b.child(
                                    div()
                                        .h_full()
                                        .w(u(fill_w))
                                        .rounded(u(USAGE_BAR_RADIUS))
                                        .bg(color(ACCENT_OUTLINE)),
                                )
                            }),
                    )
                    .child(
                        mono(TYPE_LABEL, TEXT)
                            .line_height(relative(HUB_LINE_HEIGHT))
                            .w(u(USAGE_PCT_W))
                            .child(sh(&format!("{pct}%"))),
                    ),
            );
        if i + 1 < n {
            row.border_b_1().border_color(color(ROW_DIVIDER))
        } else {
            row
        }
    }))
}

/// The Cost page (menu.js `costHtml` 589-648, menu.css 438-501; Claude only): 30-day headline
/// total, Claude 100% tile, 3-cell token card, custom-painted daily bar chart with hover tooltip,
/// and "Where it went" segmented table (Canvas / Section / Model).
fn cost(c: &Cost, tx: &Tx, local: &SheetUi) -> Div {
    if c.empty {
        return settings_card()
            .border_color(color(SHEET_CARD_BORDER))
            .mt(u(22.))
            .debug_selector(|| "settings-cost-empty".into())
            .child(
                div().px(u(18.)).py(u(16.)).child(
                    text(TYPE_LABEL, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child("No cost yet. It appears after your first chat."),
                ),
            );
    }

    let total = div()
        .mt(u(22.))
        .mb(u(20.))
        .flex()
        .items_center()
        .gap(u(16.))
        .child(
            mono(TYPE_COST_BIG, TEXT)
                .font_weight(WEIGHT_SEMIBOLD)
                .line_height(relative(1.1))
                .debug_selector(|| "settings-cost-total".into())
                .child(sh(&c.total)),
        );

    let provider = div()
        .mb(u(16.))
        .flex()
        .flex_col()
        .debug_selector(|| "settings-cost-provider".into())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(7.))
                        .child(icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND)))
                        .child(
                            text(TYPE_LABEL, TEXT_SECONDARY)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .child("Claude Code"),
                        ),
                )
                .child(
                    mono(TYPE_LABEL, TEXT)
                        .font_weight(WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&c.total)),
                ),
        )
        .child(
            div()
                .w_full()
                .h(u(COST_PROV_BAR_H))
                .mt(u(8.))
                .mb(u(6.))
                .rounded(u(USAGE_BAR_RADIUS))
                .bg(color(STATUS_RULE))
                .overflow_hidden()
                .child(
                    div()
                        .size_full()
                        .rounded(u(USAGE_BAR_RADIUS))
                        .bg(color(ACCENT_OUTLINE)),
                ),
        )
        .child(
            text(TYPE_COST_SMALL, TEXT_FAINT)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child(sh(&c.provider_sub)),
        );

    let tokens = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .flex()
        .flex_row()
        .mb(u(12.))
        .debug_selector(|| "settings-cost-tokens".into())
        .children(c.token_cells.iter().enumerate().map(|(i, cell)| {
            div()
                .flex_1()
                .min_w_0()
                .px(u(16.))
                .py(u(12.))
                .flex()
                .flex_col()
                .gap(u(3.))
                .when(i > 0, |d| d.border_l_1().border_color(color(ROW_DIVIDER)))
                .child(
                    text(TYPE_COST_SMALL, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&cell.label)),
                )
                .child(
                    mono(TYPE_COST_TOK, TEXT)
                        .font_weight(WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&cell.value)),
                )
                .children((!cell.sub.is_empty()).then(|| {
                    text(TYPE_COST_SUB, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w_full()
                        .truncate()
                        .child(sh(&cell.sub))
                }))
        }));

    let chart = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .pt(u(14.))
        .px(u(18.))
        .pb(u(10.))
        .debug_selector(|| "settings-cost-chart".into())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(12.))
                .mb(u(12.))
                .child(
                    text(TYPE_LABEL, TEXT_SECONDARY)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child("Daily cost"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(5.))
                        .child(icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND)))
                        .child(
                            text(TYPE_COST_SMALL, TEXT_HINT)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .child("Claude Code"),
                        ),
                ),
        )
        .child(CostPlot {
            y_max: c.y_max.clone(),
            max_day_usd: c.max_day_usd,
            avg_cents: c.avg_cents.clone(),
            days: c.days.clone(),
            hovered: local.cost_hover.filter(|&i| i < c.days.len()),
            tx: tx.clone(),
        })
        .child(
            div()
                .mt(u(8.))
                .flex()
                .gap(u(COST_COL_GAP))
                .children(c.days.iter().map(|d| {
                    div().flex_1().min_w_0().flex().justify_center().children(
                        (!d.axis.is_empty()).then(|| {
                            text(TYPE_COST_SUB, TEXT_FAINT)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .child(sh(&d.axis))
                        }),
                    )
                })),
        );

    let seg = div()
        .flex_none()
        .flex()
        .items_center()
        .p(u(2.))
        .rounded(u(8.))
        .border_1()
        .border_color(color(STATUS_RULE))
        .debug_selector(|| "settings-cost-seg".into())
        .children(CostBy::ALL.iter().enumerate().map(|(i, &by)| {
            let on = by == c.by;
            div()
                .id(("settings-cost-by", i))
                .debug_selector(move || format!("settings-cost-by-{i}"))
                .h(u(COST_SEG_H))
                .px(u(10.))
                .rounded(u(6.))
                .flex()
                .items_center()
                .cursor_pointer()
                .when(on, |d| d.bg(color_a(PAGE_ROW_FOCUS_A)))
                .hover(|s| s.text_color(color(TEXT)))
                .on_click(tx.on(Click::CostBy(by)))
                .child(
                    text(TYPE_META, if on { TEXT } else { TEXT_SECONDARY })
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(by.label()),
                )
        }));

    let table_head = div()
        .mt(u(22.))
        .mb(u(10.))
        .flex()
        .items_center()
        .justify_between()
        .gap(u(8.))
        .child(
            text(TYPE_LABEL, TEXT_SECONDARY)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child("Where it went"),
        )
        .child(seg);

    let row_count = c.rows.len();
    let table = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .debug_selector(|| "settings-cost-table".into())
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(16.))
                .pt(u(12.))
                .px(u(18.))
                .pb(u(8.))
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .flex_1()
                        .min_w_0()
                        .child(c.by.label()),
                )
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_COST_W))
                        .flex_none()
                        .text_right()
                        .child("Cost"),
                )
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child("Share"),
                )
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child("Tokens"),
                ),
        )
        .children(c.rows.iter().enumerate().map(|(i, r)| {
            let name_color = if r.other { TEXT_HINT } else { TEXT };
            let row = div()
                .w_full()
                .h(u(COST_ROW_H))
                .px(u(18.))
                .flex()
                .items_center()
                .gap(u(16.))
                .debug_selector(move || format!("settings-cost-row-{i}"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap(u(3.))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(u(7.))
                                .min_w_0()
                                .children(r.show_icon.then(|| {
                                    icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND))
                                }))
                                .child(
                                    text_w(TYPE_BODY, name_color, WEIGHT_MEDIUM)
                                        .line_height(relative(HUB_LINE_HEIGHT))
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(sh(&r.name)),
                                ),
                        )
                        .child(
                            text(TYPE_META, TEXT_HINT)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .w_full()
                                .truncate()
                                .child(sh(&r.detail)),
                        ),
                )
                .child(
                    mono(TYPE_LABEL, TEXT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_COST_W))
                        .flex_none()
                        .text_right()
                        .child(sh(&r.cost)),
                )
                .child(
                    mono(TYPE_MONO_CODE, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child(sh(&r.share)),
                )
                .child(
                    mono(TYPE_MONO_CODE, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child(sh(&r.tokens)),
                );
            if i + 1 < row_count {
                row.border_b_1().border_color(color(ROW_DIVIDER))
            } else {
                row
            }
        }));

    div()
        .flex()
        .flex_col()
        .debug_selector(|| "settings-cost".into())
        .child(total)
        .child(provider)
        .child(tokens)
        .child(chart)
        .child(table_head)
        .child(table)
        .child(div().h(u(28.)).flex_none())
}

/// Estimated rendered height of the 1-provider `.cs-tip` card (padding 23 + header 22 + mb 8 +
/// row 24 + footer mt 8 + pt 9 + border 1 + line 15 = 110 design px), used to clamp tooltip y.
const COST_TIP_H: f32 = 110.;

/// The interactive daily plot area (`.cs-plot`): custom-painted gridlines/columns via
/// `clerse_theme::shapes::paint_cost_chart`, nearest-column pointer tracking, and floating hover
/// tooltip (`.cs-tip`).
#[derive(IntoElement)]
struct CostPlot {
    y_max: String,
    max_day_usd: f64,
    avg_cents: String,
    days: Vec<CostDayBar>,
    hovered: Option<usize>,
    tx: Tx,
}

impl RenderOnce for CostPlot {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let bounds_state = window.use_keyed_state("settings-cost-plot-bounds", cx, |_, _| {
            Rc::new(Cell::new(Bounds::<Pixels>::default()))
        });
        let cols_bounds = bounds_state.read(cx).clone();
        let usd: Vec<f64> = self.days.iter().map(|d| d.usd).collect();
        let scale = (f32::from(window.rem_size()) / 16.0).max(0.1);
        let cur_bounds = cols_bounds.get();
        let plot_w_design = if f32::from(cur_bounds.size.width) > 0.0 {
            f32::from(cur_bounds.size.width) / scale
        } else {
            774.
        };

        let paint_usd = usd.clone();
        let paint_bounds = cols_bounds.clone();
        let max_usd = self.max_day_usd;
        let hovered = self.hovered;
        let bars_canvas = canvas(
            move |bd, _, _| {
                paint_bounds.set(bd);
                bd
            },
            move |bd, _, window, _| {
                paint_cost_chart(bd, &paint_usd, max_usd, hovered, window);
            },
        )
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(u(COST_COLS_H));

        let move_usd = usd.clone();
        let move_bounds = cols_bounds.clone();
        let move_tx = self.tx.clone();
        let on_move = move |e: &MouseMoveEvent, window: &mut gpui::Window, cx: &mut gpui::App| {
            let b = move_bounds.get();
            let w = f32::from(b.size.width);
            let h = f32::from(b.size.height);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let sc = f32::from(window.rem_size()) / 16.0;
            let geom = CostBarGeom::layout(
                &move_usd,
                max_usd,
                w,
                h,
                COST_COL_GAP * sc,
                COST_BLOCK_MIN_H * sc,
            );
            let rel_x = f32::from(e.position.x - b.origin.x);
            let next = geom.nearest(rel_x);
            if next != hovered {
                move_tx.sheet(SheetAction::CostHover(next), cx);
            }
        };

        let leave_tx = self.tx.clone();
        let on_hover = move |&is_hovered: &bool, _: &mut gpui::Window, cx: &mut gpui::App| {
            if !is_hovered && hovered.is_some() {
                leave_tx.sheet(SheetAction::CostHover(None), cx);
            }
        };

        let tip = hovered.and_then(|hi| {
            let day = self.days.get(hi)?;
            let geom = CostBarGeom::layout(
                &usd,
                max_usd,
                plot_w_design,
                COST_COLS_H,
                COST_COL_GAP,
                COST_BLOCK_MIN_H,
            );
            let (tx_pos, ty_pos) = cost_tip_position(
                &geom,
                hi,
                plot_w_design,
                COST_PLOT_H,
                COST_TIP_W,
                COST_TIP_H,
            );
            Some(cost_tooltip(
                day,
                self.days.len(),
                &self.avg_cents,
                tx_pos,
                ty_pos,
            ))
        });

        div()
            .id("settings-cost-plot")
            .debug_selector(|| "settings-cost-plot".into())
            .relative()
            .w_full()
            .h(u(COST_PLOT_H))
            .on_mouse_move(on_move)
            .on_hover(on_hover)
            .child(
                mono(TYPE_COST_YMAX, TEXT_FAINT)
                    .line_height(relative(HUB_LINE_HEIGHT))
                    .absolute()
                    .left_0()
                    .top(u(-2.))
                    .child(sh(&self.y_max)),
            )
            .child(bars_canvas)
            .children(tip)
    }
}

/// Day hover summary popup (`.cs-tip`, menu.js 639-646, menu.css 473-485).
fn cost_tooltip(day: &CostDayBar, n_days: usize, avg_cents: &str, left: f32, top: f32) -> Div {
    let pct = if day.usd > 0.0 { "100%" } else { "0%" };
    let avg_tail = format!(" your {n_days}-day average \u{00b7} {avg_cents}");
    let footer = if day.vs_avg_pct == 0 {
        div().flex().flex_wrap().child(
            text(TYPE_COST_SMALL, TEXT_FAINT)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child(sh(&format!("Right on{avg_tail}"))),
        )
    } else {
        let (delta_col, word) = if day.vs_avg_pct > 0 {
            (COST_ABOVE, "above")
        } else {
            (COST_BELOW, "below")
        };
        div()
            .flex()
            .flex_wrap()
            .child(
                text_w(TYPE_COST_SMALL, delta_col, WEIGHT_MEDIUM)
                    .line_height(relative(HUB_LINE_HEIGHT))
                    .child(sh(&format!("{}% {word}", day.vs_avg_pct.abs()))),
            )
            .child(
                text(TYPE_COST_SMALL, TEXT_FAINT)
                    .line_height(relative(HUB_LINE_HEIGHT))
                    .child(sh(&avg_tail)),
            )
    };

    div()
        .debug_selector(|| "settings-cost-tip".into())
        .absolute()
        .left(u(left))
        .top(u(top))
        .w(u(COST_TIP_W))
        .pt(u(12.))
        .px(u(14.))
        .pb(u(11.))
        .rounded(u(12.))
        .bg(color(COST_TIP_BG))
        .border_1()
        .border_color(color(COST_TIP_BORDER))
        .shadow(cost_tip_shadow())
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(u(10.))
                .mb(u(8.))
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&day.tip_date)),
                )
                .child(
                    mono(TYPE_COST_TIP_TOTAL, TEXT)
                        .font_weight(WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&day.cents)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .h(u(24.))
                .child(icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND)))
                .child(
                    text(TYPE_META, TEXT_SECONDARY)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .flex_1()
                        .min_w_0()
                        .child("Claude Code"),
                )
                .child(
                    mono(TYPE_META, TEXT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&day.cents)),
                )
                .child(
                    mono(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_TIP_PCT_W))
                        .text_right()
                        .child(pct),
                ),
        )
        .child(
            div()
                .mt(u(8.))
                .pt(u(9.))
                .border_t_1()
                .border_color(color(COST_TIP_BORDER))
                .child(footer),
        )
}

/// The page: title, subtitle, the section's body; then the footer, which stays when a short sheet
/// scrolls its body.
fn right(s: &Settings, tx: &Tx, local: &SheetUi) -> Div {
    let body = match &s.page {
        Page::Daemon(rows) => daemon(rows),
        Page::Permissions(p) => permissions(p, tx, local),
        Page::Usage(u_page) => usage(u_page, tx),
        Page::Cost(c) => cost(c, tx, local),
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
