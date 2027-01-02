use super::*;
use gpui::{
    AnyElement, App, Bounds, BoxShadow, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Stateful, StatefulInteractiveElement, Styled, TextAlign, Window, div, live,
    point, px,
};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn quiet_face(label: impl Into<SharedString>, ink: u32) -> Div {
    text_w(TYPE_SIDE_FACTS, ink, WEIGHT_MEDIUM)
        .flex_none()
        .h(u(SHELL_ROW_H))
        .px(u(8.))
        .rounded(u(6.))
        .flex()
        .items_center()
        .child(label.into())
}

pub fn quiet_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    ink: u32,
    agent: AgentLook,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let sel = id.clone();
    quiet_face(label, ink)
        .id(gpui::ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .cursor_pointer()
        .hover(move |s| {
            s.bg(color(agent.grey(QUIET_BUTTON_HOVER)))
                .text_color(color(TEXT))
        })
        .keeps_press()
}

#[derive(Clone)]
pub enum RunTime {
    Going(Rc<dyn Fn() -> i64>, fn(i64) -> String),
    Over(SharedString),
}

fn run_clock(secs: Rc<dyn Fn() -> i64>, say: fn(i64) -> String) -> AnyElement {
    let kept: RefCell<Option<(i64, Pixels, gpui::ShapedLine)>> = RefCell::new(None);
    live(
        move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let now = secs();
            let size = b.size.height * (TYPE_SIDE_FACTS / SHELL_ROW_H);
            let mut kept = kept.borrow_mut();
            if kept.as_ref().is_none_or(|k| (k.0, k.1) != (now, size)) {
                let words: SharedString = say(now).into();
                let run = gpui::TextRun {
                    len: words.len(),
                    font: gpui::font(ui_font()),
                    color: color(SIDE_NOTE),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = (window.text_system()).shape_line(words, size, &[run], None);
                *kept = Some((now, size, line));
            }
            if let Some((_, _, line)) = &*kept {
                let at = point(b.right() - line.width, b.top());
                let _ = line.paint(at, b.size.height, TextAlign::Left, None, window, cx);
            }
        },
    )
    .flex_none()
    .w(u(RUN_CLOCK_W))
    .h(u(SHELL_ROW_H))
    .into_any_element()
}

pub(super) fn facts_frame(agent: AgentLook) -> Div {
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
        .border_color(color(agent.grey(SIDE_FACTS_LINE)))
}

pub(super) fn facts_state(mark: SideMark, word: SharedString) -> Div {
    let ink = if mark.hot() { SIDE_HOT_TEXT } else { TEXT };
    div()
        .flex()
        .items_center()
        .gap(u(7.))
        .child(side_mark(mark, false))
        .child(
            text(TYPE_SIDE_FACTS, ink)
                .line_height(gpui::relative(1.45))
                .font_weight(WEIGHT_SEMIBOLD)
                .child(word),
        )
}

pub(super) fn facts_row(state: Div, rest: impl IntoElement, stop: Option<AnyElement>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(14.))
        .min_h(u(SHELL_ROW_H))
        .child(state)
        .child(rest)
        .children(stop.map(|s| div().flex_none().mr(u(-8.)).child(s)))
}

pub fn shell_facts(
    command: SharedString,
    mark: SideMark,
    state: SharedString,
    time: RunTime,
    stop: Option<AnyElement>,
    agent: AgentLook,
) -> Div {
    let tip = command.clone();
    let task = mono(TYPE_SIDE_FACTS, SHELL_COMMAND)
        .id("shell-command")
        .line_height(gpui::relative(1.45))
        .w_full()
        .overflow_hidden()
        .text_ellipsis()
        .tooltip(text_tip(tip))
        .child(command);
    let time = match time {
        RunTime::Going(secs, say) => run_clock(secs, say),
        RunTime::Over(s) => text(TYPE_SIDE_FACTS, SIDE_NOTE)
            .line_height(gpui::relative(1.45))
            .flex_none()
            .child(s)
            .into_any_element(),
    };
    let state = facts_state(mark, state).flex_1().min_w_0();
    facts_frame(agent)
        .child(task)
        .child(facts_row(state, time, stop))
}

pub fn to_end_label(new_lines: u64) -> String {
    match new_lines {
        0 => "\u{2193} Latest".to_string(),
        1 => "\u{2193} 1 new line".to_string(),
        n => format!("\u{2193} {n} new lines"),
    }
}

pub fn to_end_button(label: impl Into<SharedString>, agent: AgentLook) -> Stateful<Div> {
    quiet_face(label, TEXT)
        .id("shell-end")
        .debug_selector(|| "shell-end".to_string())
        .absolute()
        .right(u(16.))
        .bottom(u(12.))
        .cursor_pointer()
        .bg(color(agent.grey(TO_END_BG)))
        .shadow(vec![BoxShadow {
            color: color_a(TO_END_SHADOW_A),
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
            inset: false,
        }])
        .hover(move |s| s.bg(color(agent.grey(QUIET_BUTTON_HOVER))))
        .keeps_press()
}

pub fn shell_news(k: f32, words: impl Into<SharedString>, end: impl IntoElement) -> Div {
    text(TYPE_LABEL * k, SHELL_NEWS)
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(10.))
        .min_h(u(SHELL_ROW_H))
        .child(
            div()
                .min_w_0()
                .whitespace_normal()
                .line_height(gpui::relative(1.45))
                .child(words.into()),
        )
        .child(div().flex_none().child(end))
}

pub struct NewsOf {
    pub lead: Option<&'static str>,
    pub name: SharedString,
    pub says: &'static str,
}

pub fn news_of(k: f32, of: NewsOf, end: Option<AnyElement>) -> Div {
    let whole = |words: &'static str| div().flex_none().child(words);
    let end = end.map(|end| div().flex_none().ml_auto().pl(u(10.)).child(end));
    text(TYPE_LABEL * k, SHELL_NEWS)
        .w_full()
        .flex()
        .items_center()
        .gap(u(NEWS_SPACE * TYPE_LABEL * k))
        .min_h(u(SHELL_ROW_H))
        .line_height(gpui::relative(1.45))
        .whitespace_nowrap()
        .children(of.lead.map(whole))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(color(TEXT_SECONDARY))
                .child(of.name),
        )
        .child(whole(of.says))
        .children(end)
}

const NEWS_SPACE: f32 = 0.28;

pub fn shell_told(k: f32, words: impl Into<SharedString>) -> Div {
    text(TYPE_LABEL * k, SHELL_NEWS).child(words.into())
}

pub fn question_answer(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    text_w(TYPE_PERM, TEXT, WEIGHT_MEDIUM)
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .px(u(12.))
        .py(u(8.))
        .rounded(u(8.))
        .bg(color(TO_END_BG.claude))
        .cursor_pointer()
        .hover(|s| s.bg(color(QUIET_BUTTON_HOVER.claude)))
        .child(label.into())
}

pub fn question_sheet(question: impl Into<SharedString>, answers: Vec<AnyElement>) -> Div {
    div()
        .debug_selector(|| "question-sheet".to_string())
        .w(u(QUESTION_SHEET_W))
        .p(u(16.))
        .flex()
        .flex_col()
        .gap(u(12.))
        .rounded(u(12.))
        .bg(color(PERM_CARD_BG.claude))
        .border_1()
        .border_color(color(PERM_CARD_LINE.claude))
        .child(
            text(TYPE_PERM, PERM_CARD_TEXT)
                .line_height(gpui::relative(1.45))
                .whitespace_normal()
                .child(question.into()),
        )
        .child(div().flex().flex_col().gap(u(6.)).children(answers))
}
