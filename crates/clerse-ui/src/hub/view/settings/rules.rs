use super::super::Tx;
use super::super::sh;
use super::{of, why::Why};
use crate::hub::live::{Click, RULES_GO};
use crate::hub::model::*;
use clerse_theme::Icon;
use clerse_theme::components::*;
use clerse_theme::motion;
use clerse_theme::tokens::*;
use gpui::{
    Div, InteractiveElement, IntoElement, ParentElement, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder, relative,
};

pub(super) fn rules(page: &RulesPage, tx: &Tx) -> Div {
    let card = || settings_card().border_color(color(SHEET_CARD_BORDER));
    let n = page.others.len();
    let others = page.others.iter().enumerate();
    super::column()
        .debug_selector(|| "settings-go".into())
        .children((page.from.as_ref()).map(|row| card().mt(u(22.)).child(from_row(row, tx))))
        .children((page.from.is_none()).then(|| {
            card().mt(u(22.)).child(
                div()
                    .px(u(18.))
                    .py(u(16.))
                    .child(text(TYPE_LABEL, TEXT_HINT).child("None right now.")),
            )
        }))
        .children((n > 0).then(|| {
            div()
                .mt(u(20.))
                .mb(u(10.))
                .flex()
                .items_baseline()
                .gap(u(8.))
                .child(text(TYPE_LABEL, TEXT_SECONDARY).child("Other projects"))
                .child(mono(TYPE_META, TEXT_FAINT).child(sh(&n.to_string())))
        }))
        .children(
            (n > 0).then(|| card().children(others.map(|(i, row)| other_row(row, i + 1 == n, tx)))),
        )
        .child(
            text(TYPE_META, TEXT_FAINT)
                .mt(u(12.))
                .mb(u(20.))
                .line_height(relative(1.5))
                .whitespace_normal()
                .child(
                    "Counts from the next message of each chat. \
                     Rules that are there already stay where they are.",
                ),
        )
}

fn row_of(row: &RulesRow) -> Div {
    let id = row.project_id;
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(18.))
        .debug_selector(move || format!("settings-go-{id}"))
}

fn from_row(row: &RulesRow, tx: &Tx) -> Div {
    let chosen = row.choice.and_then(|i| RULES_GO.get(i));
    let title = div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x(u(7.))
        .child(
            text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child("New rules and skills"),
        )
        .child(
            mono(TYPE_MONO_CODE, TEXT_HINT)
                .min_w_0()
                .whitespace_normal()
                .child(sh(&format!("in {}", row.name))),
        );
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(title)
        .child(
            text(TYPE_SETTING_DESC, TEXT_HINT)
                .mt(u(4.))
                .line_height(relative(1.35))
                .whitespace_normal()
                .child(chosen.map_or("", |(_, does, _)| does)),
        )
        .child(why(row));
    let el = row_of(row)
        .min_h(u(68.))
        .py(u(12.))
        .px(u(18.))
        .child(words)
        .child(pick(row, true, tx));
    page_row(el, row.open, true)
}

fn other_row(row: &RulesRow, last: bool, tx: &Tx) -> Div {
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            mono(TYPE_RULE_TOOL, TEXT)
                .font_weight(WEIGHT_MEDIUM)
                .overflow_hidden()
                .text_ellipsis()
                .child(sh(&row.name)),
        )
        .child(why(row));
    let el = row_of(row)
        .min_h(u(52.))
        .py(u(8.))
        .pl(u(18.))
        .pr(u(8.))
        .child(words)
        .child(pick(row, false, tx));
    page_row(el, row.open, last)
}

fn pick(row: &RulesRow, big: bool, tx: &Tx) -> impl IntoElement {
    let id = row.project_id;
    let chosen = row.choice.and_then(|i| RULES_GO.get(i));
    let glyph = if row.busy {
        div()
            .size(u(12.))
            .child(motion::turning(Icon::SpinArc, motion::SPINNER, color(TEXT_HINT)).size_full())
            .debug_selector(move || format!("settings-go-busy-{id}"))
            .into_any_element()
    } else {
        let turned = if row.open { std::f32::consts::PI } else { 0. };
        turning_icon(
            of("settings-go-chevron", id),
            Icon::ChevronDown,
            12.,
            TEXT_HINT,
            turned,
            motion::CHOICE_CHEVRON,
        )
        .into_any_element()
    };
    let (open, a, b, c) = (row.open, tx.clone(), tx.clone(), tx.clone());
    let button: Stateful<Div> = div().id(of("settings-go-button", id));
    let button = button
        .debug_selector(move || format!("settings-go-button-{id}"))
        .h(u(34.))
        .flex()
        .flex_none()
        .items_center()
        .gap(u(8.))
        .cursor_pointer()
        .map(|d| match big {
            true => d
                .px(u(12.))
                .rounded(u(8.))
                .border_1()
                .border_color(color(CONTROL_BORDER)),
            false => d
                .px(u(10.))
                .rounded(u(6.))
                .hover(|s| s.bg(color_a(CHOICE_HOVER_A))),
        })
        .on_click(move |_, w, cx| a.send(Click::RulesOpen((!open).then_some(id)), w, cx))
        .child(
            text(if big { TYPE_LABEL } else { TYPE_MONO_CODE }, TEXT)
                .child(chosen.map_or("", |(name, _, _)| name)),
        )
        .child(glyph);
    let selected = row.choice.unwrap_or(RULES_GO.len());
    choice(
        of("settings-go-choice", id),
        button,
        RULES_GO
            .iter()
            .map(|(name, does, _)| (sh(name), sh(does)))
            .collect(),
        selected,
        row.open.then_some(selected),
    )
    .on_pick(move |i, win, cx| {
        if let Some((_, _, go)) = RULES_GO.get(i) {
            b.send(Click::RulesPick(id, *go), win, cx);
        }
    })
    .on_dismiss(move |win, cx| c.send(Click::RulesOpen(None), win, cx))
}

fn why(row: &RulesRow) -> Why {
    Why {
        of: format!("go-{}", row.project_id),
        lines: row.lines.clone(),
        refused: row.refused,
    }
}
