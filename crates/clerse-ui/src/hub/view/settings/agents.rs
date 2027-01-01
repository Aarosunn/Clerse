use super::super::Tx;
use super::super::sh;
use super::why::Why;
use crate::hub::live::Click;
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::motion;
use clerse_theme::tokens::*;
use gpui::{
    Div, InteractiveElement, IntoElement, ParentElement, RenderOnce, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder, relative,
};

const LEARNS: &str = "An agent learns of a change with the next message of its chat.";
const NEVER: &str =
    "Agents can never answer approvals, change modes, settings or accounts, or delete anything.";

pub(super) fn agents(page: &AgentsPage, tx: &Tx) -> Div {
    let card = || settings_card().border_color(color(SHEET_CARD_BORDER));
    let (may, limits) = (page.may.len(), page.limits.len());
    super::column()
        .child(
            card()
                .mt(u(22.))
                .children(page.may.iter().enumerate().map(|(i, row)| MaySwitch {
                    row: row.clone(),
                    last: i + 1 == may,
                    tx: tx.clone(),
                })),
        )
        .child(
            text(TYPE_META, TEXT_FAINT)
                .mt(u(12.))
                .line_height(relative(1.5))
                .whitespace_normal()
                .child(LEARNS),
        )
        .child(
            text(TYPE_LABEL, TEXT_SECONDARY)
                .mt(u(20.))
                .mb(u(10.))
                .line_height(relative(HUB_LINE_HEIGHT))
                .child("Limits"),
        )
        .child(
            card().children(page.limits.iter().enumerate().map(|(i, row)| LimitNumber {
                row: row.clone(),
                last: i + 1 == limits,
                tx: tx.clone(),
            })),
        )
        .child(
            text(TYPE_SETTING_DESC, TEXT_SECONDARY)
                .mt(u(20.))
                .mb(u(24.))
                .line_height(relative(1.5))
                .whitespace_normal()
                .debug_selector(|| "settings-agents-never".into())
                .child(NEVER),
        )
}

fn row_of(key: &'static str, about: &About) -> Div {
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child(about.name),
        )
        .child(
            text(TYPE_SETTING_DESC, TEXT_HINT)
                .mt(u(4.))
                .line_height(relative(1.35))
                .whitespace_normal()
                .child(sh(&about.does)),
        )
        .child(Why {
            of: key.into(),
            lines: about.why.iter().cloned().collect(),
            refused: about.refused,
        });
    div()
        .w_full()
        .min_h(u(68.))
        .py(u(12.))
        .px(u(18.))
        .flex()
        .items_center()
        .justify_between()
        .gap(u(18.))
        .child(words)
}

#[derive(IntoElement)]
struct MaySwitch {
    row: MayRow,
    last: bool,
    tx: Tx,
}

impl RenderOnce for MaySwitch {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let MayRow { may, on, about } = self.row;
        let key = may.key();
        let to = if on { 1. } else { 0. };
        let at = motion::glide(
            ("settings-switch", may as usize),
            to,
            motion::SWITCH,
            window,
            cx,
        );
        let knob = div().debug_selector(move || format!("settings-knob-{key}"));
        let switch = toggle(at, knob).debug_selector(move || format!("settings-switch-{key}"));
        page_row(row_of(key, &about), false, self.last)
            .id(key)
            .debug_selector(move || format!("settings-{key}"))
            .cursor_pointer()
            .hover(|s| s.bg(color_a(PAGE_ROW_FOCUS_A)))
            .on_click(self.tx.on(Click::AgentsMay(may, !on)))
            .child(switch)
    }
}

#[derive(IntoElement)]
struct LimitNumber {
    row: LimitRow,
    last: bool,
    tx: Tx,
}

impl RenderOnce for LimitNumber {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let (row, tx) = (self.row, self.tx);
        let (limit, key) = (row.limit, row.limit.key());
        let to = if row.can_go_back { 1. } else { 0. };
        let fade = (motion::glide(
            ("settings-back", limit as usize),
            to,
            motion::USAGE_FADE,
            window,
            cx,
        ))
        .max(0.);
        let back = (fade > 0.).then(|| {
            text(TYPE_META, TEXT_SECONDARY)
                .id(("settings-back", limit as usize))
                .debug_selector(move || format!("settings-back-{key}"))
                .h(u(26.))
                .px(u(10.))
                .rounded(u(6.))
                .flex()
                .flex_none()
                .items_center()
                .whitespace_nowrap()
                .opacity(fade)
                .when(row.can_go_back, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(color_a(CHOICE_HOVER_A)).text_color(color(TEXT)))
                        .on_click(tx.on(Click::LimitBack(limit)))
                })
                .child(sh(&format!("Back to {}", row.usual)))
        });
        let field = number_field(sh(&row.number), row.typing, row.is_bad)
            .id(("settings-limit", limit as usize))
            .debug_selector(move || format!("settings-{key}"))
            .cursor_text()
            .when(row.typing == Typing::Idle && !row.is_bad, |d| {
                d.hover(|s| s.border_color(color(TEXT_FAINT)))
            })
            .on_click(tx.on(Click::LimitField(limit)));
        let shows = format!("settings-{key}-shows-{}", row.number);
        let number = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .debug_selector(move || shows)
            .when(row.typing != Typing::Idle, |d| {
                d.on_mouse_down_out(move |_, w, cx| tx.send(Click::FieldAway, w, cx))
            })
            .children(back)
            .child(field);
        page_row(row_of(key, &row.about), false, self.last).child(number)
    }
}
