//! What a background shell has beside an agent's pieces (`side_list`, `side_mark`): the rows over
//! its output, the button that goes back to the end of it, the line a chat gets when one ended,
//! and the question before a branch with running ones goes (artifact `.sh-q`, `.shwin`, `.sh-end`,
//! `.tnews`).

use super::*;
use gpui::{
    AnyElement, App, Bounds, BoxShadow, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, live, point, px,
};
use std::cell::RefCell;
use std::rc::Rc;

/// A small button of words alone ("Stop", "Tell Claude"). The caller names it, says where it stands
/// and what a click does. A press on it is not one on what it lies on.
pub fn quiet_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    ink: u32,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let sel = id.clone();
    text_w(TYPE_SIDE_FACTS, ink, WEIGHT_MEDIUM)
        .id(gpui::ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .flex_none()
        .h(u(SHELL_ROW_H))
        .px(u(8.))
        .rounded(u(6.))
        .flex()
        .items_center()
        .cursor_pointer()
        .hover(|s| s.bg(color(QUIET_BUTTON_HOVER)).text_color(color(TEXT)))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label.into())
}

/// How long something has run, or ran.
#[derive(Clone)]
pub enum RunTime {
    /// The whole seconds until now, and how they are written. It is asked every frame, and written
    /// when they change.
    Going(Rc<dyn Fn() -> i64>, fn(i64) -> String),
    Over(SharedString),
}

/// The time of a running shell, right-aligned in the line it is in: it goes on while the window
/// around it keeps its drawing. It asks for no frame of its own.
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
                // A frame without it is drawn again with the next second.
                let _ = line.paint(at, b.size.height, window, cx);
            }
        },
    )
    .flex_none()
    .w(u(RUN_CLOCK_W))
    .h(u(SHELL_ROW_H))
    .into_any_element()
}

/// The rows over a shell's output: its command on one line, then how it stands, for how long, and
/// `stop` while it runs.
pub fn shell_facts(
    command: SharedString,
    mark: SideMark,
    state: SharedString,
    time: RunTime,
    stop: Option<AnyElement>,
) -> Div {
    let line = |ink: u32| text(TYPE_SIDE_FACTS, ink).line_height(gpui::relative(1.45));
    let hot = mark.hot();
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
        RunTime::Over(s) => line(SIDE_NOTE).flex_none().child(s).into_any_element(),
    };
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
        .child(task)
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(14.))
                .min_h(u(SHELL_ROW_H))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(u(7.))
                        .child(side_mark(mark, false))
                        .child(
                            line(if hot { SIDE_HOT_TEXT } else { TEXT })
                                .font_weight(WEIGHT_SEMIBOLD)
                                .child(state),
                        ),
                )
                .child(time)
                .children(stop.map(|s| div().flex_none().mr(u(-8.)).child(s))),
        )
}

/// "↓ 3 new lines", "↓ Latest": over the output's end while it is scrolled up.
pub fn to_end_button(label: impl Into<SharedString>) -> Stateful<Div> {
    text_w(TYPE_SIDE_FACTS, TEXT, WEIGHT_MEDIUM)
        .id("shell-end")
        .debug_selector(|| "shell-end".to_string())
        .absolute()
        .right(u(16.))
        .bottom(u(12.))
        .h(u(SHELL_ROW_H))
        .px(u(8.))
        .rounded(u(6.))
        .flex()
        .items_center()
        .cursor_pointer()
        .bg(color(TO_END_BG))
        .shadow(vec![BoxShadow {
            color: color_a(TO_END_SHADOW_A),
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
        }])
        .hover(|s| s.bg(color(QUIET_BUTTON_HOVER)))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label.into())
}

/// A chat's quiet line about a shell. One that ended by itself: `end` is the button that has the model
/// told, or [`shell_told`]. One that runs with rights the chat no longer has: `end` is its Stop. A
/// running reply from which nothing comes says so in the same way, with an empty `end`.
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

/// What stands there once it was told.
pub fn shell_told(k: f32, words: impl Into<SharedString>) -> Div {
    text(TYPE_LABEL * k, SHELL_NEWS).child(words.into())
}

/// An answer of a [`question_sheet`]: no key, and none is put before the others.
pub fn question_answer(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    text_w(TYPE_PERM, TEXT, WEIGHT_MEDIUM)
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .px(u(12.))
        .py(u(8.))
        .rounded(u(8.))
        .bg(color(TO_END_BG))
        .cursor_pointer()
        .hover(|s| s.bg(color(QUIET_BUTTON_HOVER)))
        .child(label.into())
}

/// A question over everything, its answers one below the other ([`question_answer`]).
pub fn question_sheet(question: impl Into<SharedString>, answers: Vec<AnyElement>) -> Div {
    div()
        .debug_selector(|| "question-sheet".to_string())
        .w(u(QUESTION_SHEET_W))
        .p(u(16.))
        .flex()
        .flex_col()
        .gap(u(12.))
        .rounded(u(12.))
        .bg(color(PERM_CARD_BG))
        .border_1()
        .border_color(color(PERM_CARD_LINE))
        .child(
            text(TYPE_PERM, PERM_CARD_TEXT)
                .line_height(gpui::relative(1.45))
                .whitespace_normal()
                .child(question.into()),
        )
        .child(div().flex().flex_col().gap(u(6.)).children(answers))
}
