use super::over_words::OverWords;
use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, Div, HighlightStyle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, Window,
    div, relative,
};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandSays {
    Described(String),
    AsWritten { cant_tell: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    WritesOutside,
    RunsBuiltText,
    RunsDownload,
    RunsAsRoot,
    DeletesFiles,
}

impl Risk {
    fn says(self) -> &'static str {
        match self {
            Risk::WritesOutside => "writes outside the project",
            Risk::RunsBuiltText => "runs built text",
            Risk::RunsDownload => "runs a download",
            Risk::RunsAsRoot => "runs as root",
            Risk::DeletesFiles => "deletes files",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CommandHead<'a> {
    pub says: &'a CommandSays,
    pub risk: Option<Risk>,
    pub is_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepInk {
    Name,
    Quiet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPart {
    pub at: Range<usize>,
    pub named: SharedString,
    pub says: Option<SharedString>,
}

pub type PressPart = Rc<dyn Fn(&StepPart, &mut Window, &mut App)>;

pub struct PressableParts {
    pub id: String,
    pub parts: Arc<[StepPart]>,
    pub on_press: PressPart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandLine {
    Step {
        text: SharedString,
        inks: Vec<(Range<usize>, StepInk)>,
        parts: Arc<[StepPart]>,
        risk: Option<Risk>,
        is_led: bool,
    },
    Heredoc {
        text: SharedString,
        lines: usize,
        risk: Option<Risk>,
    },
    CantTell,
}

pub(super) fn fold_arrow(size: f32, is_open: bool) -> impl gpui::IntoElement {
    let arrow = match is_open {
        true => Icon::ChevronDown,
        false => Icon::ChevronRight,
    };
    icon(arrow, u(size), color(TEXT_HINT))
}

pub(super) fn cant_summarize(k: f32) -> Div {
    text(TYPE_COMMAND_NOTE * k, TEXT_PLACEHOLDER)
        .debug_selector(|| "tool-cant-summarize".to_string())
        .flex_none()
        .child("can't summarize")
}

pub(super) fn risk_mark(k: f32, risk: Risk, name: &'static str) -> Div {
    text(TYPE_COMMAND_NOTE * k, WARN_AMBER)
        .debug_selector(|| name.to_string())
        .flex_none()
        .flex()
        .items_center()
        .gap(u(5. * k))
        .child(icon(Icon::TriangleAlert, u(13. * k), color(WARN_AMBER)))
        .child(risk.says())
}

pub fn command_steps(
    k: f32,
    agent: AgentLook,
    lines: impl IntoIterator<Item = AnyElement>,
    output: Option<AnyElement>,
) -> Div {
    let lines = div().flex_1().min_w_0().flex().flex_col().children(lines);
    div()
        .mt(u(4. * k))
        .mb(u(2. * k))
        .ml(u(COMMAND_STEPS_IN * k))
        .px(u(12. * k))
        .py(u(9. * k))
        .rounded(u(8.))
        .bg(color(agent.grey(COMMAND_STEPS_BG)))
        .flex()
        .items_start()
        .gap(u(14. * k))
        .child(lines)
        .children(output)
}

fn step_words(size: f32, ink: u32) -> Div {
    mono(size, ink)
        .line_height(relative(COMMAND_STEP_LINE))
        .w_full()
        .whitespace_normal()
}

pub(super) fn inked(text: &SharedString, inks: &[(Range<usize>, StepInk)]) -> StyledText {
    let look = |ink| match ink {
        StepInk::Name => (CREAM, Some(WEIGHT_MEDIUM)),
        StepInk::Quiet => (TEXT_HINT, None),
    };
    let marks = inks.iter().map(|(at, ink)| {
        let (ink, font_weight) = look(*ink);
        let style = HighlightStyle {
            color: Some(color(ink)),
            font_weight,
            ..Default::default()
        };
        (at.clone(), style)
    });
    StyledText::new(text.clone()).with_highlights(marks)
}

pub fn command_step(
    k: f32,
    text: &SharedString,
    inks: &[(Range<usize>, StepInk)],
    risk: Option<Risk>,
    pressable: Option<PressableParts>,
) -> Div {
    let styled = inked(text, inks);
    let words = step_words(TYPE_COMMAND_STEP * k, CODE_TEXT);
    let words = match pressable {
        Some(pressable) => words.flex().child(pressable_words(styled, pressable)),
        None => words.child(styled),
    };
    let mark = risk.map(|risk| {
        risk_mark(k, risk, "step-risk").h(u(TYPE_COMMAND_STEP * COMMAND_STEP_LINE * k))
    });
    div()
        .flex()
        .items_start()
        .gap(u(14. * k))
        .child(words.min_w_0())
        .children(mark)
}

pub(super) fn pressable_words(words: StyledText, pressable: PressableParts) -> Div {
    let PressableParts {
        id,
        parts,
        on_press,
    } = pressable;
    let layout = words.layout().clone();
    let all = 0..parts.last().map_or(0, |part| part.at.end);
    let told = parts
        .iter()
        .filter_map(|p| Some((p.at.clone(), p.says.clone()?)));
    let (places, says): (Vec<_>, Vec<_>) = told.unzip();
    let name = id.clone();
    let tips = OverWords::new(layout.clone(), places, move |i, row, place| {
        place
            .id(SharedString::from(format!("{id}-{i}-{row}")))
            .tooltip(text_tip_clear_of_answers(says[i].clone()))
            .into_any_element()
    });
    let row_name = name.clone();
    let presses = OverWords::new(layout.clone(), vec![all], move |_, row, place| {
        let (layout, parts, on_press) = (layout.clone(), parts.clone(), on_press.clone());
        let name = format!("{row_name}-row-{row}");
        place
            .debug_selector(move || name)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                let (Ok(at) | Err(at)) = layout.index_for_position(e.position);
                let after = parts.partition_point(|part| part.at.start <= at);
                if let Some(part) = parts.get(after.saturating_sub(1)) {
                    on_press(part, w, cx);
                }
            })
            .into_any_element()
    });
    div()
        .debug_selector(move || name)
        .relative()
        .min_w_0()
        .child(words)
        .child(presses)
        .child(tips)
}

pub fn heredoc_head(k: f32, fold: impl IntoElement, risk: Option<Risk>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(14. * k))
        .child(fold)
        .children(risk.map(|risk| risk_mark(k, risk, "step-risk")))
}

pub fn heredoc_fold(k: f32, lines: usize, is_open: bool, agent: AgentLook) -> Div {
    let lines = match lines {
        1 => "heredoc, 1 line".to_string(),
        n => format!("heredoc, {n} lines"),
    };
    mono(TYPE_COMMAND_NOTE * k, TEXT_SECONDARY)
        .line_height(relative(COMMAND_STEP_LINE))
        .self_start()
        .flex()
        .items_center()
        .gap(u(6. * k))
        .ml(u(-5. * k))
        .my(u(k))
        .pl(u(5. * k))
        .pr(u(9. * k))
        .py(u(k))
        .rounded(u(6.))
        .bg(color(agent.grey(CHAT_BOX)))
        .cursor_pointer()
        .hover(|s| s.text_color(color(TEXT)))
        .child(fold_arrow(13. * k, is_open))
        .child(lines)
}

pub fn heredoc_text(k: f32, text: &SharedString) -> Div {
    step_words(TYPE_COMMAND_STEP * k, TEXT_SECONDARY)
        .pl(u(14. * k))
        .py(u(2. * k))
        .child(text.clone())
}

pub fn command_cant_tell(k: f32) -> Div {
    text(TYPE_COMMAND_STEP * k, TEXT_PLACEHOLDER)
        .debug_selector(|| "tool-cant-tell".to_string())
        .w_full()
        .whitespace_normal()
        .line_height(relative(1.4))
        .mt(u(6. * k))
        .child("Clerse can't tell what this runs.")
}

pub fn output_button(k: f32, id: String, agent: AgentLook) -> Stateful<Div> {
    quiet_button(id, "output", TEXT_PLACEHOLDER, agent)
        .text_size(u(TYPE_COMMAND_NOTE * k))
        .h(u(TYPE_COMMAND_STEP * COMMAND_STEP_LINE * k))
        .mr(u(-6. * k))
}
