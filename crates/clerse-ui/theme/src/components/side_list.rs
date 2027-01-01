use super::shell::{facts_frame, facts_row, facts_state};
use super::views_list::list_head;
use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct SideChip {
    pub id: SharedString,
    pub text: SharedString,
    pub tip: SharedString,
    pub hot: bool,
    pub running: bool,
    pub open: bool,
}

pub fn side_chip_width(text: &str) -> f32 {
    2. * MODE_PILL_PAD
        + SIDE_CHIP_EYE
        + MODE_PILL_GAP
        + text.chars().count() as f32 * TYPE_MONO_SMALL * 0.6
}

pub fn side_chip(c: SideChip, agent: AgentLook, on_click: RingHandler) -> AnyElement {
    let (bg, ink) = match (c.hot, c.open) {
        (true, _) => (BRICK, CREAM),
        (_, true) => (agent.grey(SIDE_CHIP_ON), TEXT),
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
        .when(!hot, |d| d.hover(|s| s.bg(color(agent.grey(SIDE_CHIP_ON)))))
        .tooltip(text_tip(c.tip))
        .keeps_press()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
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

#[derive(Clone, Debug, PartialEq)]
pub struct SideRow {
    pub id: i64,
    pub depth: usize,
    pub mark: SideMark,
    pub name: SharedString,
    pub mono: bool,
    pub icon: Option<(Icon, SharedString)>,
    pub now: SharedString,
    pub nums: SharedString,
    pub stop: bool,
    pub silent: bool,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideListHit {
    Row(usize),
    Stop(usize),
    All,
    Close,
}

pub struct SideWords {
    pub title: &'static str,
    pub note: SharedString,
    pub empty: &'static str,
    pub all: Option<&'static str>,
}

pub fn side_list(
    words: SideWords,
    rows: Vec<SideRow>,
    agent: AgentLook,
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
            .hover(move |s| {
                s.bg(color(agent.grey(SIDE_ROW_HOVER)))
                    .text_color(color(TEXT))
            })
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
        list_row(i, r, agent, open, stop)
    });
    div()
        .flex()
        .flex_col()
        .gap(u(LEFT_POPUP_GAP))
        .child(
            (div().flex().flex_col().gap(u(LEFT_POPUP_GAP - 6.)))
                .child(list_head(
                    words.title,
                    "side-close",
                    "Close the list",
                    agent,
                    Rc::new(close),
                ))
                .children(top),
        )
        .child(super::views_list::list_rows(
            "side-list",
            list,
            none.then_some(words.empty),
        ))
}

const ROW_INSET: f32 = SIDE_MARK + ROW_GAP;
const ROW_GAP: f32 = 7.;
const LONG_NAME: usize = 24;

fn list_row(
    i: usize,
    r: SideRow,
    agent: AgentLook,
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
    let whole = (!r.mono && r.name.chars().count() > LONG_NAME).then(|| r.name.clone());
    let name = one_line(name)
        .flex_1()
        .id("side-name")
        .when_some(whole, |d, name| d.tooltip(text_tip(name)))
        .child(r.name);
    let stop = r.stop.then(|| {
        quiet_button(format!("side-stop-{}", r.id), "Stop", SIDE_NOTE, agent)
            .mt(u(-2.))
            .mr(u(-4.))
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                stop(w, cx);
            })
    });
    let lines = div().flex_1().min_w_0().flex().flex_col().gap(u(2.));
    div()
        .id(ElementId::NamedInteger("side-row".into(), r.id as u64))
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
        .when(r.on, |d| d.bg(color(agent.grey(SIDE_ROW_ON))))
        .when(!r.on, |d| {
            d.hover(move |s| s.bg(color(agent.grey(SIDE_ROW_HOVER))))
        })
        .on_click(move |_, w, cx| open(w, cx))
        .child(
            lines
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(ROW_GAP))
                        .child(match r.silent {
                            true => silent_mark(),
                            false => side_mark(r.mark, false),
                        })
                        .child(name)
                        .children(whose),
                )
                .children((!r.now.is_empty()).then(|| {
                    let ink = if r.mark.hot() || r.silent {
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

#[derive(Clone, Debug, PartialEq)]
pub struct SideFacts {
    pub task: SharedString,
    pub mark: SideMark,
    pub state: SharedString,
    pub steps: Vec<(SharedString, PlanMark)>,
    pub nums: SharedString,
    pub why: Option<SharedString>,
}

pub fn side_facts(f: SideFacts, stop: Option<AnyElement>, agent: AgentLook) -> Div {
    let line = |ink: u32| text(TYPE_SIDE_FACTS, ink).line_height(gpui::relative(1.45));
    let steps = f
        .steps
        .into_iter()
        .map(|(name, m)| {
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
        })
        .collect::<Vec<_>>();
    let state = facts_state(f.mark, f.state).flex_none();
    let nums = line(SIDE_NOTE)
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_right()
        .child(f.nums);
    facts_frame(agent)
        .child(
            line(TEXT_PLACEHOLDER)
                .w_full()
                .overflow_hidden()
                .text_ellipsis()
                .child(f.task),
        )
        .child(facts_row(state, nums, stop))
        .when(!steps.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(u(14.))
                    .gap_y(u(4.))
                    .children(steps),
            )
        })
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
        assert!((side_chip_width("3 agents") - 88.6).abs() < 1e-3);
    }
}
