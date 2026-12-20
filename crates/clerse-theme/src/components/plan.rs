//! Claude's task list: the step marks, the plan card, the progress list, pill and note.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

/// How a step of Claude's task list stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanMark {
    Todo,
    Doing,
    Done,
}

/// Like [`plan_card`], with optional "Pin to View" and "Dismiss" footer actions (artifact `.cp-foot`).
pub fn plan_card_with(
    size: f32,
    steps: Vec<(String, PlanMark)>,
    key: usize,
    pin: Option<PlanDismiss>,
    dismiss: Option<PlanDismiss>,
) -> Div {
    let done = steps.iter().filter(|s| s.1 == PlanMark::Done).count();
    let doing = steps.iter().any(|s| s.1 == PlanMark::Doing);
    let total = steps.len();
    let status_note = if total > 0 && done == total {
        Some("All done")
    } else if total > 0 && !doing {
        Some("Paused \u{b7} picks up next turn")
    } else {
        None
    };
    let glyph = size * 0.95;
    let head =
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(text_w(size, TEXT_PROSE, WEIGHT_MEDIUM).child("Plan"))
                    .children(status_note.map(|s| text(size * 0.88, TEXT_HINT).child(s))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(size * 0.4))
                    .child(div().flex_none().size(u(size * 0.95)).child(
                        crate::shapes::progress_ring(
                            done as f32 / total.max(1) as f32,
                            color(KEYCAP_BORDER),
                            color(TOOL_OK),
                        ),
                    ))
                    .child(
                        mono(size * 0.92, TEXT_HINT)
                            .child(SharedString::from(format!("{done}/{total}"))),
                    ),
            );
    let rows = steps.into_iter().enumerate().map(|(i, (t, m))| {
        let mark: AnyElement = match m {
            PlanMark::Done => icon(Icon::Check, u(glyph), color(TOOL_OK)).into_any_element(),
            PlanMark::Doing => crate::motion::pulse(
                icon(Icon::LoaderCircle, u(glyph), color(ACCENT_TEXT)),
                ("plan-spin", key.wrapping_add(i)),
                750,
                |i, t| i.with_transformation(gpui::Transformation::rotate(gpui::percentage(t))),
            ),
            PlanMark::Todo => div().size(u(glyph)).into_any_element(),
        };
        let c = match m {
            PlanMark::Done => TEXT_HINT,
            PlanMark::Doing => TEXT,
            PlanMark::Todo => PLAN_TODO_TEXT,
        };
        let body = text(size, c)
            .flex_1()
            .min_w_0()
            .child(SharedString::from(t));
        let body = if m == PlanMark::Done {
            body.line_through()
        } else {
            body
        };
        div()
            .flex()
            .items_start()
            .gap(u(size * 0.7))
            .py(u(size * 0.15))
            .child(
                mono(size * 0.92, TEXT_HINT)
                    .flex_none()
                    .w(u(size * 1.4))
                    .child(SharedString::from(format!("{}", i + 1))),
            )
            .child(body)
            .child(div().flex_none().w(u(size * 1.1)).child(mark))
    });
    let foot = (pin.is_some() || dismiss.is_some()).then(|| {
        div()
            .flex()
            .items_center()
            .gap(u(6.))
            .pt(u(4.))
            .children(pin.map(|f| {
                div()
                    .id(("plan-pin", key))
                    .debug_selector(|| "plan-pin".to_string())
                    .cursor_pointer()
                    .px(u(9.))
                    .py(u(4.))
                    .rounded(u(7.))
                    .bg(color(PILL))
                    .hover(|s| s.bg(color(ATTACH_OPEN)))
                    .child(text_w(TYPE_META, TEXT_PROSE, WEIGHT_MEDIUM).child("Pin to View"))
                    .on_click(move |_, w, cx| f(w, cx))
            }))
            .children(dismiss.map(|f| {
                div()
                    .id(("plan-dismiss", key))
                    .debug_selector(|| "plan-dismiss".to_string())
                    .ml_auto()
                    .cursor_pointer()
                    .px(u(9.))
                    .py(u(4.))
                    .rounded(u(7.))
                    .hover(|s| s.bg(color(ATTACH_OPEN)))
                    .child(text_w(TYPE_META, TEXT_PLACEHOLDER, WEIGHT_MEDIUM).child("Dismiss"))
                    .on_click(move |_, w, cx| f(w, cx))
            }))
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(size * 0.4))
        .px(u(size))
        .py(u(size * 0.7))
        .rounded(u(10.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(head)
        .children(rows)
        .children(foot)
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

/// The quiet "Progress · 2/5" line that stands for a dismissed or pinned plan card. It is the
/// whole click target (artifact `.tplan`).
/// The plan pill dropping in (UX page `cpIn`).
const PLAN_PILL_IN_MS: u64 = 300;
const PLAN_PILL_DROP: f32 = 6.;

/// Floating top-right expandable progress pill inside a chat body (UX `.plan-pill`, M41/M42).
pub fn plan_pill(
    id: impl Into<ElementId>,
    done: usize,
    total: usize,
    current: &str,
    open: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let id: ElementId = id.into();
    let entry = (id.clone(), "in");
    let frac = if total > 0 {
        done as f32 / total as f32
    } else {
        0.
    };
    div()
        .id(id)
        .debug_selector(|| "plan-pill".to_string())
        .flex()
        .items_center()
        .gap(u(8.))
        .px(u(10.))
        .py(u(5.))
        .rounded(u(8.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(WINDOW_HAIRLINE))
        .cursor_pointer()
        .hover(|s| s.bg(color(WINDOW_RAISED)))
        .on_click(move |_, w, cx| on_toggle(w, cx))
        .child(
            div()
                .flex_none()
                .size(u(12.))
                .child(crate::shapes::progress_ring(
                    frac,
                    color(KEYCAP_BORDER),
                    color(TOOL_OK),
                )),
        )
        .child(
            mono(TYPE_META, TEXT)
                .font_weight(WEIGHT_MEDIUM)
                .whitespace_nowrap()
                .child(SharedString::from(format!("{done}/{total}"))),
        )
        .when(!current.is_empty(), |d| {
            d.child(
                text(TYPE_META, TEXT_SECONDARY)
                    .max_w(u(190.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(current.to_string())),
            )
        })
        .child(if open {
            icon(Icon::ChevronDown, u(12.), color(TEXT_HINT))
                .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5)))
        } else {
            icon(Icon::ChevronDown, u(12.), color(TEXT_HINT))
        })
        .relative()
        // It drops in when the plan's line first stands (UX `cpIn`).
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

pub fn plan_note(size: f32, done: usize, total: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(7.))
        .px(u(size * 0.5))
        .py(u(3.))
        .rounded(u(5.))
        .child(
            mono(size * 0.92, TEXT_PROSE)
                .font_weight(WEIGHT_MEDIUM)
                .child("Progress"),
        )
        .child(
            mono(size * 0.92, TEXT_PLACEHOLDER)
                .child(SharedString::from(format!("· {done}/{total}"))),
        )
}
