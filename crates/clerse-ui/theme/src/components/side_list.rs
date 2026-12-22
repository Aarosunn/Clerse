//! What a chat or branch says of its agents (or background shells): the chip in its head, the
//! list in its left popup, and the facts under the head of the window that shows one of them
//! (artifact `.ag-chip`, `.vlib[data-m=agents]`, `.ag-facts`).

use super::views_list::list_head;
use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

/// The chip before a head's mode pill: how its agents stand in a few words.
#[derive(Clone, Debug, PartialEq)]
pub struct SideChip {
    /// Its element id and what tests find it by.
    pub id: SharedString,
    pub text: SharedString,
    pub tip: SharedString,
    /// One of them wants to be looked at.
    pub hot: bool,
    /// One of them runs: the square turns.
    pub running: bool,
    /// Its list is open: it looks pressed.
    pub open: bool,
}

/// Width of a chip showing `text`, design px (as [`mode_pill_width`]).
pub fn side_chip_width(text: &str) -> f32 {
    2. * MODE_PILL_PAD
        + SIDE_CHIP_EYE
        + MODE_PILL_GAP
        + text.chars().count() as f32 * TYPE_MONO_SMALL * 0.6
}

/// The chip; a click opens or closes the list.
pub fn side_chip(c: SideChip, on_click: RingHandler) -> AnyElement {
    let (bg, ink) = match (c.hot, c.open) {
        (true, _) => (BRICK, CREAM),
        (_, true) => (SIDE_CHIP_ON, TEXT),
        _ => (SIDE_CHIP_BG, SIDE_CHIP_TEXT),
    };
    let eye = if c.running {
        turning_square(SIDE_CHIP_EYE, SIDE_CHIP_EYE_RADIUS, CREAM)
    } else {
        div()
            .flex_none()
            .size(u(SIDE_CHIP_EYE))
            .rounded(u(SIDE_CHIP_EYE_RADIUS))
            .bg(color(if c.hot { CREAM } else { SIDE_CHIP_EYE_REST }))
            .into_any_element()
    };
    let (sel, group, hot) = (c.id.clone(), c.id.clone(), c.hot);
    div()
        .id(ElementId::Name(c.id))
        .debug_selector(move || sel.to_string())
        .group(group.clone())
        .flex_none()
        .h(u(MODE_PILL_H))
        .px(u(MODE_PILL_PAD))
        .rounded(u(MODE_PILL_H / 2.))
        .flex()
        .items_center()
        .gap(u(MODE_PILL_GAP))
        .bg(color(bg))
        .cursor_pointer()
        .when(!hot, |d| d.hover(|s| s.bg(color(SIDE_CHIP_ON))))
        .tooltip(text_tip(c.tip))
        // Keeps its press, as the mode pill does.
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx)
        })
        .child(eye)
        .child(
            mono(TYPE_MONO_SMALL, ink)
                .font_weight(WEIGHT_MEDIUM)
                .when(!hot, |d| {
                    d.group_hover(group, |s| s.text_color(color(TEXT)))
                })
                .child(c.text),
        )
        .into_any_element()
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct SideRow {
    /// How many steps it is set in: it was started by the last row above it with one less.
    pub depth: usize,
    pub mark: SideMark,
    pub name: SharedString,
    /// The name is a command.
    pub mono: bool,
    /// Whose it is, and what its tooltip says.
    pub icon: Option<(Icon, SharedString)>,
    /// What it does, why it stands still, or how it ended.
    pub now: SharedString,
    /// "8 tools \u{b7} 12m".
    pub nums: SharedString,
    /// It has a button that stops it.
    pub stop: bool,
    /// Its tab is the shown one of the open window.
    pub on: bool,
}

/// What a press on the list landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideListHit {
    Row(usize),
    Stop(usize),
    All,
    Close,
}

/// The words of a list.
pub struct SideWords {
    /// "Agents": its tag.
    pub title: &'static str,
    /// "2 running \u{b7} 12m".
    pub note: SharedString,
    /// Instead of rows when there are none.
    pub empty: &'static str,
    /// The tooltip of "Open all"; `None`: no such button.
    pub all: Option<&'static str>,
}

/// The body of the left popup that lists a window's agents (or shells).
pub fn side_list(
    words: SideWords,
    rows: Vec<SideRow>,
    on: impl Fn(SideListHit, &mut Window, &mut App) + 'static,
) -> Div {
    let on = Rc::new(on);
    let hit = |h: SideListHit| {
        let on = on.clone();
        move |w: &mut Window, cx: &mut App| on(h, w, cx)
    };
    let close = hit(SideListHit::Close);
    let none = rows.is_empty();
    let all = words.all.map(|tip| {
        let open = hit(SideListHit::All);
        text_w(TYPE_SIDE_FACTS, SIDE_NOTE, WEIGHT_MEDIUM)
            .id("side-all")
            .debug_selector(|| "side-all".to_string())
            .group("side-all")
            .flex_none()
            .h(u(24.))
            .mr(u(-4.))
            .px(u(8.))
            .rounded(u(6.))
            .flex()
            .items_center()
            .gap(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(color(SIDE_ROW_HOVER)).text_color(color(TEXT)))
            .tooltip(text_tip(tip))
            .on_click(move |_, w, cx| open(w, cx))
            .child(
                icon(Icon::OpenTabs, u(13.), color(SIDE_NOTE))
                    .group_hover("side-all", |s| s.text_color(color(TEXT))),
            )
            .child("Open all")
    });
    let top = (!none).then(|| {
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(u(8.))
            .min_h(u(24.))
            .child(text(TYPE_META, TEXT_PLACEHOLDER).child(words.note))
            .children(all)
    });
    let list = (rows.into_iter().enumerate()).map(|(i, r)| {
        let (open, stop) = (hit(SideListHit::Row(i)), hit(SideListHit::Stop(i)));
        list_row(i, r, open, stop)
    });
    div()
        .flex()
        .flex_col()
        .gap(u(LEFT_POPUP_GAP))
        .child(
            // The page's `margin-top: -6px`, which the list's own height would lose to here.
            (div().flex().flex_col().gap(u(LEFT_POPUP_GAP - 6.)))
                .child(list_head(
                    words.title,
                    "side-close",
                    "Close the list",
                    Rc::new(close),
                ))
                .children(top),
        )
        .child(super::scroll_list(
            "side-list-thumb",
            div(),
            div()
                .id("side-list")
                .flex()
                .flex_col()
                .gap(u(2.))
                .min_h_0()
                .overflow_y_scroll()
                .children(list)
                .when(none, |d| {
                    d.child(
                        text(TYPE_LABEL, TEXT_PLACEHOLDER)
                            .whitespace_normal()
                            .px(u(8.))
                            .py(u(10.))
                            .child(words.empty),
                    )
                }),
        ))
}

/// How far a row's lines under its name are set in: under the name, past the mark. Also one step
/// of [`SideRow::depth`]: its mark stands under the name of the one that started it.
const ROW_INSET: f32 = SIDE_MARK + ROW_GAP;
const ROW_GAP: f32 = 7.;

fn list_row(
    i: usize,
    r: SideRow,
    open: impl Fn(&mut Window, &mut App) + 'static,
    stop: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let one_line = |d: Div| {
        d.min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
    };
    let quiet = matches!(r.mark, SideMark::Done | SideMark::Stopped);
    let whose = r.icon.map(|(i, tip)| {
        div()
            .id("side-whose")
            .flex_none()
            .child(icon(i, u(14.), color(SIDE_NOTE)))
            .tooltip(text_tip(tip))
    });
    let ink = match r.mark {
        _ if quiet => SIDE_NOTE,
        m if r.mono && m.hot() => SIDE_HOT_TEXT,
        _ => TEXT,
    };
    let name = match r.mono {
        true => (mono(TYPE_LABEL, ink).font_weight(WEIGHT_MEDIUM)).line_height(u(SHELL_LIST_LINE)),
        false => text_w(VIEWS_ROW_TEXT, ink, WEIGHT_SEMIBOLD),
    };
    let stop = r.stop.then(|| {
        quiet_button(format!("side-stop-{i}"), "Stop", SIDE_NOTE)
            .mt(u(-2.))
            .mr(u(-4.))
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                stop(w, cx)
            })
    });
    let lines = div().flex_1().min_w_0().flex().flex_col().gap(u(2.));
    div()
        .id(("side-row", i))
        .debug_selector(move || format!("side-row-{i}"))
        .flex()
        .flex_none()
        .items_start()
        .gap(u(8.))
        .pl(u(8. + r.depth as f32 * ROW_INSET))
        .pr(u(8.))
        .py(u(7.))
        .rounded(u(8.))
        .cursor_pointer()
        .when(r.on, |d| d.bg(color(SIDE_ROW_ON)))
        .when(!r.on, |d| d.hover(|s| s.bg(color(SIDE_ROW_HOVER))))
        .on_click(move |_, w, cx| open(w, cx))
        .child(
            lines
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(ROW_GAP))
                        .child(side_mark(r.mark, false))
                        .child(one_line(name).flex_1().child(r.name))
                        .children(whose),
                )
                .children((!r.now.is_empty()).then(|| {
                    let ink = if r.mark.hot() {
                        SIDE_HOT_TEXT
                    } else {
                        SIDE_NOTE
                    };
                    one_line(text(TYPE_LABEL, ink))
                        .when(r.mono, |d| d.line_height(u(SHELL_LIST_LINE)))
                        .pl(u(ROW_INSET))
                        .child(r.now)
                }))
                .children((!r.nums.is_empty()).then(|| {
                    text(TYPE_META, TEXT_PLACEHOLDER)
                        .pl(u(ROW_INSET))
                        .child(r.nums)
                })),
        )
        .children(stop)
        .into_any_element()
}

/// What stands under the head of a window that shows an agent or a shell.
#[derive(Clone, Debug, PartialEq)]
pub struct SideFacts {
    /// What it was asked, on one line.
    pub task: SharedString,
    pub mark: SideMark,
    /// "Running", "Needs you".
    pub state: SharedString,
    pub steps: Vec<(SharedString, PlanMark)>,
    /// "8 tools \u{b7} 12m \u{b7} Haiku 5.5".
    pub nums: SharedString,
    /// Why it cannot go on.
    pub why: Option<SharedString>,
}

pub fn side_facts(f: SideFacts) -> Div {
    let line = |ink: u32| text(TYPE_SIDE_FACTS, ink).line_height(gpui::relative(1.45));
    let steps = f.steps.into_iter().map(|(name, m)| {
        let (ink, dot) = match m {
            PlanMark::Done => (SIDE_NOTE, SIDE_DONE),
            PlanMark::Doing => (SIDE_STEP_DOING, SIDE_STEP_DOING_DOT),
            PlanMark::Todo => (SIDE_STEP_TODO, SIDE_STEP_TODO_DOT),
        };
        let ring = div()
            .flex_none()
            .size(u(8.))
            .rounded_full()
            .border(u(1.5))
            .border_color(color(dot))
            .when(m != PlanMark::Todo, |d| d.bg(color(dot)));
        div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(ring)
            .child(line(ink).child(name))
    });
    let hot = f.mark.hot();
    let state = div()
        .flex()
        .items_center()
        .gap(u(7.))
        .child(side_mark(f.mark, false))
        .child(
            line(if hot { SIDE_HOT_TEXT } else { TEXT })
                .font_weight(WEIGHT_SEMIBOLD)
                .child(f.state),
        );
    div()
        .debug_selector(|| "side-facts".to_string())
        .flex_none()
        .flex()
        .flex_col()
        .gap(u(7.))
        .pt(u(9.))
        .px(u(20.))
        .pb(u(10.))
        .border_b_1()
        .border_color(color(SIDE_FACTS_LINE))
        .child(
            line(TEXT_PLACEHOLDER)
                .w_full()
                .overflow_hidden()
                .text_ellipsis()
                .child(f.task),
        )
        .child(
            div()
                .flex()
                .gap(u(14.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(u(14.))
                        .gap_y(u(4.))
                        .child(state)
                        .children(steps),
                )
                .child(line(SIDE_NOTE).flex_none().child(f.nums)),
        )
        .children(
            f.why
                .map(|w| line(SIDE_HOT_TEXT).whitespace_normal().child(w)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_is_as_wide_as_its_padding_square_gap_and_words() {
        // 9 + 9 padding, 7 square, 6 gap, 8 mono chars of 7.2.
        assert!((side_chip_width("3 agents") - 88.6).abs() < 1e-3);
    }
}
