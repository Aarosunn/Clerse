mod agents;
mod cost;
mod rules;
mod why;

use super::Tx;
use super::sh;
use super::shell::icon_of;
use crate::chat::window::AgentTalk;
use crate::derive::agent_look;
use crate::hub::live::{
    Click, FIGURES, QUESTIONS, SheetAction, SheetUi, slider_value, track_fraction,
};
use crate::hub::model::*;
use clerse_protocol::{AccountId, FolderAnswered, FolderChoice};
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

const NARROW_BELOW: f32 = 900.;
const TWO_LINES_BELOW: f32 = 990.;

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
            hit(("settings-nav", i))
                .debug_selector(move || format!("settings-nav-{i}"))
                .on_click(tx.on(Click::Section(*section)))
                .child(row)
        }))
}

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

const TRACK_W: f32 = 202.;
const THUMB: f32 = 16.;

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
            tx.sheet(SheetAction::DragTo(value_at(e.position.x)), cx);
        }
    };
    let follow = {
        let (tx, value_at, b) = (tx.clone(), value_at, bounds);
        canvas(
            move |bd, _, _| b.set(bd),
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                let (t1, v1) = (tx.clone(), value_at.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, _, _, cx| {
                    t1.sheet(SheetAction::DragTo(v1(e.position.x)), cx);
                });
                let (t2, v2) = (tx.clone(), value_at);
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
        .child(
            mono(TYPE_LABEL, TEXT)
                .min_w(u(46.))
                .text_right()
                .child(sh(&format!("{} {}", t.shown, t.unit))),
        )
        .into_any_element()
}

fn row_press(
    tx: &Tx,
    i: usize,
) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    let tx = tx.clone();
    move |_, w, cx| tx.send(Click::PageRow(i), w, cx)
}

fn segments<const N: usize>(
    id: &'static str,
    options: [(&'static str, bool, Click); N],
    tx: &Tx,
) -> Div {
    let option = |(i, (name, on, click)): (usize, (&'static str, bool, Click))| {
        text(TYPE_META, if on { TEXT } else { TEXT_SECONDARY })
            .line_height(relative(HUB_LINE_HEIGHT))
            .id((id, i))
            .debug_selector(move || format!("{id}-{i}"))
            .h(u(COST_SEG_H))
            .px(u(10.))
            .rounded(u(6.))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .cursor_pointer()
            .when(on, |d| d.bg(color_a(PAGE_ROW_FOCUS_A)))
            .hover(|s| s.text_color(color(TEXT)))
            .on_click(tx.on(click))
            .child(name)
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .p(u(2.))
        .rounded(u(8.))
        .border_1()
        .border_color(color(STATUS_RULE))
        .children(options.into_iter().enumerate().map(option))
}

fn permissions(p: &Permissions, tx: &Tx, local: &SheetUi) -> Div {
    let t = &p.timeout;
    let w = &p.when_passes;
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
                        "Questions",
                        QUESTIONS
                            .iter()
                            .find(|(_, _, waits)| *waits == p.questions_wait)
                            .map_or("", |(_, does, _)| does),
                        segments(
                            "settings-questions",
                            QUESTIONS.map(|(name, _, waits)| {
                                (name, waits == p.questions_wait, Click::QuestionsWait(waits))
                            }),
                            tx,
                        )
                        .into_any_element(),
                        false,
                        false,
                    )
                    .debug_selector(|| "settings-row-questions".into()),
                )
                .child(
                    setting_row(
                        &w.label,
                        w.options.get(w.selected).map_or("", |o| o.1.as_str()),
                        when_choice(w, tx),
                        w.focused,
                        true,
                    )
                    .cursor_pointer()
                    .debug_selector(|| "settings-row-when".into())
                    .on_mouse_down(MouseButton::Left, row_press(tx, 1)),
                ),
        )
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
                .child(text(TYPE_META, TEXT_FAINT).child("until you remove them")),
        )
        .child(RulesCard {
            rows: p.rules.clone(),
            tx: tx.clone(),
            first_row: 2,
        })
        .child(
            text(TYPE_META, TEXT_FAINT)
                .mt(u(12.))
                .line_height(relative(1.5))
                .child("Covers the whole tool in that canvas."),
        )
        .children((!p.folders.is_empty()).then(|| folders(&p.folders, tx)))
}

fn replies(draws: bool, tx: &Tx) -> Div {
    let now = FIGURES.iter().find(|(_, _, on)| *on == draws);
    let choice = FIGURES.map(|(name, _, on)| (name, on == draws, Click::Figures(on)));
    let row = setting_row(
        "Figures",
        now.map_or("", |(_, does, _)| does),
        segments("settings-figures", choice, tx).into_any_element(),
        false,
        true,
    );
    let card = settings_card().border_color(color(SHEET_CARD_BORDER));
    column().child(
        card.mt(u(22.))
            .child(row.debug_selector(|| "settings-row-figures".into())),
    )
}

fn debug(how: AgentTalk, tx: &Tx) -> Div {
    let now = AgentTalk::ALL.iter().find(|o| o.0 == how);
    let choice = AgentTalk::ALL.map(|(of, _, name, _)| (name, of == how, Click::AgentTalk(of)));
    let row = setting_row(
        "Talk between agents",
        now.map_or("", |o| o.3),
        segments("settings-agent-talk", choice, tx).into_any_element(),
        false,
        true,
    );
    let card = settings_card().border_color(color(SHEET_CARD_BORDER));
    column().child(
        card.mt(u(22.))
            .child(row.debug_selector(|| "settings-row-agent-talk".into())),
    )
}

fn folders(rows: &[FolderRow], tx: &Tx) -> Div {
    let row = |(i, r): (usize, &FolderRow)| {
        let about = match &r.answered {
            FolderAnswered {
                project_id: 0,
                path: Some(path),
                ..
            } => path.clone(),
            of_workspace => of_workspace.project_id.to_string(),
        };
        let says = match r.answered.answer {
            FolderChoice::Yes => "used",
            FolderChoice::No => "left out",
        };
        let answer = div()
            .id(SharedString::from(format!(
                "settings-folder-{says}-{about}"
            )))
            .debug_selector(move || format!("settings-folder-answer-{i}"))
            .flex_none()
            .px(u(10.))
            .py(u(4.))
            .rounded(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(color_a(CHOICE_HOVER_A)))
            .on_click(tx.on(Click::Folder(r.answered.clone())))
            .child(text(TYPE_MONO_CODE, TEXT).child(says));
        let el = div()
            .w_full()
            .min_h(u(RULE_ROW_H))
            .py(u(10.))
            .flex_none()
            .pl(u(18.))
            .pr(u(8.))
            .flex()
            .items_center()
            .justify_between()
            .gap(u(14.))
            .debug_selector(move || format!("settings-folder-{i}"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        mono(TYPE_RULE_TOOL, TEXT)
                            .font_weight(WEIGHT_MEDIUM)
                            .flex_none()
                            .when(r.path.is_some(), |d| d.max_w(relative(0.5)).truncate())
                            .child(sh(&r.name)),
                    )
                    .children(r.path.as_deref().map(|path| {
                        mono(TYPE_MONO_CODE, TEXT_HINT)
                            .flex_1()
                            .min_w_0()
                            .debug_selector(move || format!("settings-folder-path-{i}"))
                            .whitespace_normal()
                            .child(sh(path))
                    })),
            )
            .child(answer);
        page_row(el, false, i + 1 == rows.len())
    };
    div()
        .flex()
        .flex_col()
        .debug_selector(|| "settings-folders".into())
        .child(
            div()
                .mt(u(20.))
                .mb(u(10.))
                .flex()
                .items_baseline()
                .gap(u(8.))
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child("Folders' own Claude settings"))
                .child(mono(TYPE_META, TEXT_FAINT).child(sh(&rows.len().to_string()))),
        )
        .child(
            settings_card()
                .border_color(color(SHEET_CARD_BORDER))
                .children(rows.iter().enumerate().map(row)),
        )
        .child(
            text(TYPE_META, TEXT_FAINT)
                .mt(u(12.))
                .line_height(relative(1.5))
                .whitespace_normal()
                .child(crate::derive::FOLDERS_LINE),
        )
}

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

#[derive(IntoElement)]
struct RulesCard {
    rows: Vec<AllowedRow>,
    tx: Tx,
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
            return card.child(no_rules()).into_any_element();
        }
        let emptied = (self.rows.iter().all(|r| r.leaving)).then(|| {
            let fold = motion::RULE_FOLD.total_ms();
            let id = ("settings-rules-emptied", self.rows[0].id as usize);
            motion::timeline(div().overflow_hidden(), id, fold, move |d, ms| {
                d.when(ms >= fold as f32, |d| d.child(no_rules()))
            })
        });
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
            card.children(rows).children(emptied),
        )
        .into_any_element()
    }
}

fn no_rules() -> Div {
    let words = |s| {
        text(TYPE_LABEL, TEXT_HINT)
            .line_height(relative(1.5))
            .child(s)
    };
    div()
        .px(u(18.))
        .py(u(20.))
        .flex()
        .items_center()
        .gap(u(5.))
        .debug_selector(|| "settings-rules-empty".into())
        .child(words("Nothing yet."))
        .child(kbd("a"))
        .child(words("in Waiting adds one."))
}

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
                quiet_button(
                    format!("settings-shell-stop-{id}"),
                    "Stop",
                    TEXT_SECONDARY,
                    AgentLook::Claude,
                )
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

fn usage(p: &UsagePage, narrow: bool, tx: &Tx) -> Div {
    div()
        .flex()
        .flex_col()
        .debug_selector(|| "settings-usage".into())
        .children(p.accounts.iter().flat_map(|a| {
            let card = UsageFold {
                account: a.account,
                look: agent_look(a.driver),
                shut: a.shut,
                old: a.old,
                rows: a.rows.clone(),
                narrow,
            };
            [
                usage_header(a, tx).into_any_element(),
                card.into_any_element(),
            ]
        }))
        .child(add_row(p.add.focused, p.add.form.is_some(), tx))
        .child(AccountFields {
            open: p.add.form.is_some(),
            form: p.add.form.clone().unwrap_or_default(),
            tx: tx.clone(),
        })
}

fn of(name: &'static str, account: AccountId) -> (&'static str, u64) {
    (name, account as u64)
}

fn head_row(id: (&'static str, u64), focused: bool) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .mt(u(10.))
        .mb(u(6.))
        .h(u(USAGE_HEADER_H))
        .px(u(10.))
        .rounded(u(PAGE_ROW_RADIUS))
        .flex()
        .items_center()
        .cursor_pointer()
        .when(focused, |d| d.bg(color_a(PAGE_ROW_FOCUS_A)))
        .hover(|s| s.bg(color_a(PAGE_ROW_FOCUS_A)))
}

fn add_row(focused: bool, open: bool, tx: &Tx) -> Stateful<Div> {
    head_row(("settings-account-add", 0), focused)
        .children((focused && !open).then(|| tx.page.mark("add".into())))
        .debug_selector(|| "settings-account-add".into())
        .gap(u(8.))
        .on_click(tx.on(Click::AddAccount))
        .child(icon(Icon::Plus, u(13.), color(TEXT_HINT)))
        .child(
            text_w(TYPE_LABEL, TEXT_HINT, WEIGHT_MEDIUM)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child(AddAccount::LABEL),
        )
}

#[derive(IntoElement)]
struct AccountFields {
    open: bool,
    form: AccountForm,
    tx: Tx,
}

impl RenderOnce for AccountFields {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let full_h = 2. * USAGE_ROW_H + 2. + 64.;
        let ids = ["settings-account-fold", "settings-account-fade"];
        let (form, page) = (&self.form, &self.tx.page);
        folding(ids, self.open, full_h, window, cx, |height| {
            let shows = format!("{height} {:?} {}", form.refused, form.is_new);
            account_fields(form, &self.tx)
                .relative()
                .children(self.open.then(|| page.hold(shows)))
        })
    }
}

fn account_fields(f: &AccountForm, tx: &Tx) -> Div {
    let field = |label: &'static str, at: AccountField, typed: &str, hint: &str| {
        let on = f.on == Some(at);
        div()
            .id(("settings-account-field", at as usize))
            .debug_selector(move || format!("settings-account-field-{}", at as usize))
            .w_full()
            .h(u(USAGE_ROW_H))
            .px(u(18.))
            .flex()
            .items_center()
            .justify_between()
            .gap(u(26.))
            .border_b_1()
            .border_color(color(ROW_DIVIDER))
            .cursor_text()
            .on_click(tx.on(Click::AccountField(at)))
            .child(
                text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM)
                    .flex_none()
                    .line_height(relative(HUB_LINE_HEIGHT))
                    .child(label),
            )
            .child(typed_name_field(typed, hint, on))
    };
    settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .debug_selector(|| "settings-account-form".into())
        .child(field("Name", AccountField::Name, &f.name, "Claude 2"))
        .child(field(
            "Settings folder",
            AccountField::Folder,
            &f.folder,
            "/home/you/.claude-2",
        ))
        .child(
            div()
                .px(u(18.))
                .py(u(12.))
                .flex()
                .flex_col()
                .gap(u(4.))
                .children(f.refused.as_ref().map(|why| {
                    text(TYPE_SETTING_DESC, DANGER)
                        .whitespace_normal()
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .debug_selector(|| "settings-account-refused".into())
                        .child(sh(why))
                }))
                .child(
                    text(TYPE_SETTING_DESC, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(match f.is_new {
                            true => "No such folder yet. Sign in there first:",
                            false => "Sign in there first:",
                        }),
                )
                .child(
                    mono(TYPE_META, TEXT_SECONDARY)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .debug_selector(|| "settings-account-signin".into())
                        .child("CLAUDE_CONFIG_DIR=<folder> claude auth login"),
                ),
        )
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
    let name = match &a.renaming {
        Some(typed) => {
            let away = tx.clone();
            div()
                .debug_selector(move || format!("settings-account-name-field-{id}"))
                .on_mouse_down_out(move |_, w, cx| away.send(Click::FieldAway, w, cx))
                .child(typed_name_field(typed, &a.name, true))
                .into_any_element()
        }
        None => {
            let tx = tx.clone();
            div()
                .id(of("settings-account-name", id))
                .debug_selector(move || format!("settings-account-name-{id}"))
                .on_click(move |e, w, cx| {
                    if e.click_count() == 2 {
                        tx.send(Click::AccountName(id), w, cx);
                    }
                })
                .child(
                    text_w(TYPE_LABEL, TEXT_SECONDARY, WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&a.name)),
                )
                .into_any_element()
        }
    };
    head_row(of("settings-usage-header", id), a.focused)
        .children(a.focused.then(|| tx.page.mark(format!("account {id}"))))
        .debug_selector(move || format!("settings-usage-header-{id}"))
        .justify_between()
        .on_click(tx.on(Click::UsageFold(id)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(chevron)
                .child(agent_look(a.driver).colour_icon())
                .child(name)
                .children((!a.summary.is_empty()).then(|| {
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

#[derive(IntoElement)]
struct UsageFold {
    account: AccountId,
    look: AgentLook,
    shut: bool,
    old: bool,
    rows: Vec<UsageRow>,
    narrow: bool,
}

impl RenderOnce for UsageFold {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let id = self.account;
        let full_h = if self.rows.is_empty() {
            54.
        } else {
            self.rows.len() as f32 * USAGE_ROW_H + 2.
        };
        let ids = [of("settings-usage-fold", id), of("settings-usage-fade", id)];
        folding(ids, !self.shut, full_h, window, cx, |_| {
            usage_card(id, self.look, self.old, self.narrow, &self.rows)
        })
    }
}

fn folding(
    [fold, fade]: [impl Into<gpui::ElementId>; 2],
    open: bool,
    full_h: f32,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
    card: impl FnOnce(f32) -> Div,
) -> AnyElement {
    let to = if open { 1. } else { 0. };
    let height = motion::glide(fold, to, motion::USAGE_FOLD, window, cx);
    let fade = motion::glide(fade, to, motion::USAGE_FADE, window, cx);
    if height == 0. && fade == 0. {
        return div().into_any_element();
    }
    if height == 1. && fade == 1. {
        return card(1.).into_any_element();
    }
    div()
        .overflow_hidden()
        .max_h(u(full_h * height))
        .opacity(fade)
        .child(card(height))
        .into_any_element()
}

fn usage_card(id: AccountId, look: AgentLook, old: bool, narrow: bool, rows: &[UsageRow]) -> Div {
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
                        .child("No report yet."),
                ),
        );
    }
    let n = rows.len();
    card.children(rows.iter().enumerate().map(|(i, r)| {
        let line = || div().flex().items_center().justify_between();
        let name = text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM)
            .line_height(relative(HUB_LINE_HEIGHT))
            .child(sh(&r.label));
        let resets = text_w(TYPE_SETTING_DESC, TEXT_HINT, WEIGHT_MEDIUM)
            .line_height(relative(HUB_LINE_HEIGHT))
            .child(sh(&r.resets));
        let bar = usage_bar(look, r.percent)
            .debug_selector(move || format!("settings-usage-bar-{id}-{i}"));
        let share = mono(TYPE_LABEL, if old { TEXT_HINT } else { TEXT })
            .line_height(relative(HUB_LINE_HEIGHT))
            .debug_selector(move || format!("settings-usage-share-{id}-{i}"))
            .child(sh(&format!("{}%", r.percent)));
        let row = div()
            .flex()
            .w_full()
            .h(u(USAGE_ROW_H))
            .px(u(18.))
            .debug_selector(move || format!("settings-usage-row-{id}-{i}"));
        let row = match narrow {
            true => row
                .flex_col()
                .justify_center()
                .child(line().child(name).child(share))
                .child(line().child(resets).child(bar)),
            false => row
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(u(10.))
                        .child(name)
                        .child(resets),
                )
                .child(line().gap(u(26.)).child(bar).child(share.w(u(USAGE_PCT_W)))),
        };
        if i + 1 < n {
            row.border_b_1().border_color(color(ROW_DIVIDER))
        } else {
            row
        }
    }))
}

fn column() -> Div {
    div().flex().flex_col().flex_none()
}

fn right(s: &Settings, narrow: bool, tx: &Tx, local: &SheetUi) -> Div {
    let body = match &s.page {
        Page::Daemon(d) => daemon(&d.rows).child(shells(&d.shells, tx)),
        Page::Permissions(p) => permissions(p, tx, local),
        Page::Agents(p) => agents::agents(p, tx),
        Page::Replies(draws) => replies(*draws, tx),
        Page::Debug(how) => debug(*how, tx),
        Page::Rules(p) => rules::rules(p, tx),
        Page::Usage(accounts) => usage(accounts, narrow, tx),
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
                .id((
                    "settings-body",
                    s.nav.iter().position(|(_, n)| n.current).unwrap_or(0),
                ))
                .debug_selector(|| "settings-body".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .when(matches!(s.page, Page::Usage(_)), |d| {
                    d.track_scroll(&tx.page.scroll)
                })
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
        .child(right(s, w < TWO_LINES_BELOW, tx, local))
        .into_any_element()
}
