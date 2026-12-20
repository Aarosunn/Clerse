//! Claude's task list: the step marks, the plan card, the progress list, pill and note.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, Div, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};

/// How a step of Claude's task list stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanMark {
    Todo,
    Doing,
    Done,
}

/// The status mark at the left of a progress list row (artifact `.cp-st`): a 9 px circle for
/// todo, a green check for done, a turning spinner for doing.
pub(super) fn progress_mark(mark: PlanMark, spin_key: usize) -> AnyElement {
    let inner: AnyElement = match mark {
        PlanMark::Done => icon(Icon::Check, u(12.), color(TOOL_OK)).into_any_element(),
        PlanMark::Doing => crate::motion::pulse(
            icon(Icon::LoaderCircle, u(12.), color(ACCENT_TEXT)),
            ("prog-spin", spin_key),
            750,
            |i, t| i.with_transformation(gpui::Transformation::rotate(gpui::percentage(t))),
        ),
        PlanMark::Todo => div()
            .size(u(9.))
            .rounded_full()
            .border(u(1.5))
            .border_color(color(TEXT_FAINT))
            .into_any_element(),
    };
    div()
        .flex_none()
        .size(u(14.))
        .mt(u(2.))
        .flex()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

/// The merged Progress tab body (artifact `.cp-list.tv-prog`, `.tv-empty`, `.tv-step`):
/// Claude's read-only plan steps, then the user's clickable own items, or "No progress yet."
/// when both are empty, followed by the "Add a step" input box.
pub fn progress_list(
    size: f32,
    plan: Vec<(String, PlanMark)>,
    mine: Vec<(String, bool)>,
    key: usize,
    on_toggle: ItemHandler,
    input: AnyElement,
) -> Div {
    let empty = plan.is_empty() && mine.is_empty();
    let row_text = |t: String, mark: PlanMark| {
        let c = match mark {
            PlanMark::Done => TEXT_PLACEHOLDER,
            PlanMark::Doing => TEXT,
            PlanMark::Todo => TEXT_PROSE,
        };
        let d = div()
            .flex_1()
            .min_w_0()
            .font_family(ui_font())
            .text_size(u(size))
            .line_height(gpui::relative(1.4))
            .text_color(color(c))
            .whitespace_normal()
            .child(SharedString::from(t));
        if mark == PlanMark::Done {
            d.line_through()
        } else {
            d
        }
    };
    let plan_rows = plan.into_iter().enumerate().map(|(i, (t, m))| {
        div()
            .flex()
            .items_start()
            .gap(u(9.))
            .px(u(10.))
            .py(u(4.))
            .child(progress_mark(m, key.wrapping_add(i)))
            .child(row_text(t, m))
            .into_any_element()
    });
    let own_rows = mine.into_iter().enumerate().map(|(i, (t, done))| {
        let on = on_toggle.clone();
        let mark = if done { PlanMark::Done } else { PlanMark::Todo };
        div()
            .id(("own-step", i))
            .debug_selector(move || format!("own-step-{i}"))
            .flex()
            .items_start()
            .gap(u(9.))
            .px(u(10.))
            .py(u(4.))
            .cursor_pointer()
            .child(progress_mark(mark, key.wrapping_add(1000 + i)))
            .child(row_text(t, mark))
            .on_click(move |_, w, cx| on(i, w, cx))
            .into_any_element()
    });
    let content: AnyElement = if empty {
        div()
            .mx(u(16.))
            .my(u(8.))
            .font_family(ui_font())
            .text_size(u(size))
            .line_height(gpui::relative(1.5))
            .text_color(color(TEXT_PLACEHOLDER))
            .whitespace_normal()
            .child("No progress yet.")
            .into_any_element()
    } else {
        div()
            .w_full()
            .flex()
            .flex_col()
            .px(u(10.))
            .py(u(4.))
            .children(plan_rows)
            .children(own_rows)
            .into_any_element()
    };
    let input_box = div()
        .mx(u(16.))
        .mt(u(4.))
        .mb(u(12.))
        .px(u(10.))
        .py(u(7.))
        .rounded(u(8.))
        .bg(color(WINDOW_RAISED))
        .child(input);
    div()
        .w_full()
        .flex()
        .flex_col()
        .px(u(6.))
        .py(u(10.))
        .child(content)
        .child(input_box)
}

/// The plan card dropping in (UX page `cpIn`).
const PLAN_PILL_IN_MS: u64 = 300;
const PLAN_PILL_DROP: f32 = 6.;

/// What the floating plan card shows and does (UX page `.cprog`).
pub struct PlanFloat {
    pub steps: Vec<(String, PlanMark)>,
    pub open: bool,
    /// Its head: fold or unfold the list.
    pub on_toggle: PlanDismiss,
    pub on_pin: PlanDismiss,
    pub on_dismiss: PlanDismiss,
}

/// Claude's task list floating at the top right of a chat (UX page `.cprog`): one card, at most
/// 300 px wide, radius 12, shadowed. Its head is a 14 px ring, "2/5" and the step at work (or
/// "All done" in green, or "Paused · picks up next turn"), and a chevron; a click unfolds the
/// steps (mark on the left, 13 px text) and the Pin to View / Dismiss row under them.
pub fn plan_float(id: impl Into<ElementId>, p: PlanFloat) -> AnyElement {
    let id: ElementId = id.into();
    let entry = (id.clone(), "in");
    let total = p.steps.len();
    let done = p.steps.iter().filter(|s| s.1 == PlanMark::Done).count();
    let all = total > 0 && done == total;
    let current = match p.steps.iter().find(|s| s.1 == PlanMark::Doing) {
        Some(s) => s.0.clone(),
        None if all => "All done".into(),
        None => "Paused \u{b7} picks up next turn".into(),
    };
    let frac = done as f32 / total.max(1) as f32;
    let toggle = p.on_toggle.clone();
    let head = div()
        .id((id.clone(), "head"))
        .debug_selector(|| "plan-pill".to_string())
        .w_full()
        .flex()
        .items_center()
        .gap(u(8.))
        .px(u(10.))
        .py(u(7.))
        .cursor_pointer()
        .on_click(move |_, w, cx| toggle(w, cx))
        .child(
            div()
                .flex_none()
                .size(u(14.))
                .child(crate::shapes::progress_ring(
                    frac,
                    color(PLAN_RING_TRACK),
                    color(PLAN_DONE),
                )),
        )
        .child(
            mono(12., TEXT)
                .flex_none()
                .font_weight(WEIGHT_MEDIUM)
                .child(SharedString::from(format!("{done}/{total}"))),
        )
        .child(
            text(TYPE_PLAN_HEAD, if all { PLAN_DONE } else { PLAN_NOTE_LEAD })
                .flex_1()
                .min_w_0()
                .truncate()
                .child(SharedString::from(current)),
        )
        .child({
            let chev = icon(Icon::ChevronDown, u(11.), color(PLAN_MUTED));
            if p.open {
                chev.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5)))
            } else {
                chev
            }
        });
    let body = p.open.then(|| {
        let rows = p.steps.into_iter().enumerate().map(|(i, (t, m))| {
            let c = match m {
                PlanMark::Done => PLAN_MUTED,
                PlanMark::Doing => TEXT,
                PlanMark::Todo => PLAN_NOTE_LEAD,
            };
            let t = text(TYPE_PLAN_STEP, c)
                .flex_1()
                .min_w_0()
                .line_height(gpui::relative(1.4))
                .whitespace_normal()
                .child(SharedString::from(t));
            div()
                .flex()
                .items_start()
                .gap(u(9.))
                .py(u(4.))
                .child(progress_mark(m, i))
                .child(if m == PlanMark::Done {
                    t.line_through()
                } else {
                    t
                })
        });
        let (pin, x) = (p.on_pin.clone(), p.on_dismiss.clone());
        div()
            .child(div().pt(u(2.)).pb(u(4.)).px(u(12.)).children(rows))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .pt(u(4.))
                    .px(u(10.))
                    .pb(u(10.))
                    .child(
                        div()
                            .id(("plan-pin", 0usize))
                            .debug_selector(|| "plan-pin".to_string())
                            .group("plan-pin")
                            .cursor_pointer()
                            .px(u(9.))
                            .py(u(4.))
                            .rounded(u(7.))
                            .bg(color(PLAN_BUTTON))
                            .hover(|s| s.bg(color(PLAN_BUTTON_HOVER)))
                            .child(
                                text_w(12., PLAN_NOTE_LEAD, WEIGHT_MEDIUM)
                                    .group_hover("plan-pin", |s| s.text_color(color(TEXT)))
                                    .child("Pin to View"),
                            )
                            .on_click(move |_, w, cx| pin(w, cx)),
                    )
                    .child(
                        div()
                            .id(("plan-dismiss", 0usize))
                            .debug_selector(|| "plan-dismiss".to_string())
                            .group("plan-dismiss")
                            .ml_auto()
                            .cursor_pointer()
                            .px(u(9.))
                            .py(u(4.))
                            .rounded(u(7.))
                            .hover(|s| s.bg(color(PLAN_BUTTON_HOVER)))
                            .child(
                                text_w(12., PLAN_MUTED, WEIGHT_MEDIUM)
                                    .group_hover("plan-dismiss", |s| s.text_color(color(TEXT)))
                                    .child("Dismiss"),
                            )
                            .on_click(move |_, w, cx| x(w, cx)),
                    ),
            )
    });
    div()
        .id(id)
        .relative()
        .w_full()
        .max_w(u(PLAN_FLOAT_W))
        .flex()
        .flex_col()
        .rounded(u(12.))
        .bg(color_a(PLAN_FLOAT_BG))
        .border_1()
        .border_color(color(PLAN_FLOAT_LINE))
        .shadow(vec![gpui::BoxShadow {
            color: color_a(PLAN_FLOAT_SHADOW),
            offset: gpui::point(gpui::px(0.), gpui::px(8.)),
            blur_radius: gpui::px(22.),
            spread_radius: gpui::px(0.),
        }])
        .occlude()
        .child(head)
        .children(body)
        // It drops in when the plan first stands (UX page `cpIn`).
        .map(|d| {
            crate::motion::animate_eased(
                d,
                entry,
                crate::motion::dur(PLAN_PILL_IN_MS),
                crate::motion::ease_lift,
                |d, t| d.top(u(-PLAN_PILL_DROP * (1. - t))).opacity(t),
            )
        })
}

/// What a Progress note says: how far the plan is.
fn plan_note_words(done: usize, total: usize) -> String {
    if done == 0 {
        format!("\u{b7} {total} steps")
    } else if done == total {
        format!("\u{b7} finished, {done}/{total}")
    } else {
        format!("\u{b7} picked up at {done}/{total}")
    }
}

/// The note's list mark, "Progress" and its words, 12.5 px mono, at type scale `k`.
fn plan_note_row(k: f32, done: usize, total: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(7. * k))
        .rounded(u(5.))
        .child(icon(Icon::List, u(12. * k), color(TEXT_PLACEHOLDER)))
        .child(
            mono(12.5 * k, PLAN_NOTE_LEAD)
                .font_weight(WEIGHT_SEMIBOLD)
                .child("Progress"),
        )
        .child(
            mono(12.5 * k, TEXT_PLACEHOLDER)
                .child(SharedString::from(plan_note_words(done, total))),
        )
}

/// The quiet Progress line a plan change leaves in the chat (UX page `.tplan`, `planNote`):
/// a list mark, "Progress" in semibold and what changed, 12.5 px mono at 13 px `size`.
pub fn plan_note(size: f32, done: usize, total: usize) -> Div {
    let k = size / TOOL_ROW_TYPE;
    plan_note_row(k, done, total)
        .mt(u(2. * k))
        .mb(u(6. * k))
        .py(u(3. * k))
}

/// The same note after the sentence before it (UX page `.tplan-in`): no margins of its own but
/// 8 px on the left, padded 0 4; [`plan_note_inline_w`] is the room it takes on the line.
pub fn plan_note_inline(size: f32, done: usize, total: usize) -> Div {
    let k = size / TOOL_ROW_TYPE;
    plan_note_row(k, done, total)
        .flex_none()
        .ml(u(PLAN_NOTE_INLINE_GAP * k))
        .px(u(PLAN_NOTE_INLINE_PAD * k))
}

/// The line width of [`plan_note_inline`] (design px): its margin, padding, mark, gaps and words
/// ("Progress" in the semibold mono, as wide as the regular one).
pub fn plan_note_inline_w(size: f32, done: usize, total: usize) -> f32 {
    let k = size / TOOL_ROW_TYPE;
    let chars = "Progress".len() + plan_note_words(done, total).chars().count();
    (PLAN_NOTE_INLINE_GAP + 2. * PLAN_NOTE_INLINE_PAD + 12. + 2. * 7.) * k
        + chars as f32 * 12.5 * k * MONO_ADVANCE
}
