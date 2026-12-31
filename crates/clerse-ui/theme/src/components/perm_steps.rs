use super::command_steps::{cant_summarize, inked, pressable_words, risk_mark};
use super::*;
use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    StyledText, div, prelude::FluentBuilder,
};
use std::ops::Range;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub enum AskedCommand {
    Steps(Arc<[AskedLine]>),
    AsWritten {
        risk: Option<Risk>,
        parts: Arc<[StepPart]>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskedLine {
    pub text: SharedString,
    pub inks: Vec<(Range<usize>, StepInk)>,
    pub parts: Arc<[StepPart]>,
    pub risk: Option<Risk>,
    pub kind: AskedLineKind,
}

pub struct PartPress {
    pub id: String,
    pub on_press: PressPart,
}

pub(super) struct CommandWords {
    pub text: StyledText,
    pub pressable: Option<PressableParts>,
}

impl CommandWords {
    pub(super) fn new(
        text: StyledText,
        parts: &Arc<[StepPart]>,
        n: usize,
        press: Option<&PartPress>,
    ) -> Self {
        CommandWords {
            text,
            pressable: press.map(|press| PressableParts {
                id: format!("{}-{n}", press.id),
                parts: parts.clone(),
                on_press: press.on_press.clone(),
            }),
        }
    }

    pub(super) fn drawn(self) -> AnyElement {
        match self.pressable {
            Some(pressable) => pressable_words(self.text, pressable).into_any_element(),
            None => self.text.into_any_element(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskedLineKind {
    Step,
    LedStep,
    Heredoc,
}

impl AskedLine {
    pub(super) fn words(&self, n: usize, press: Option<&PartPress>) -> CommandWords {
        CommandWords::new(inked(&self.text, &self.inks), &self.parts, n, press)
    }

    pub(super) fn row(&self, n: usize, words: CommandWords) -> Div {
        let row = div()
            .debug_selector(move || format!("perm-step-{n}"))
            .flex()
            .flex_wrap()
            .gap_x(u(PERM_RISK_GAP));
        let row = match self.kind {
            AskedLineKind::Step => row,
            AskedLineKind::LedStep => row.pl(u(PERM_LED_IN)),
            AskedLineKind::Heredoc => row.pl(u(PERM_HEREDOC_IN)).text_color(color(TEXT_SECONDARY)),
        };
        row.child(
            div()
                .flex_auto()
                .min_w_0()
                .max_w_full()
                .child(words.drawn()),
        )
        .children(self.risk.map(|risk| perm_risk(risk, "perm-risk")))
    }
}

pub(super) fn perm_risk(risk: Risk, name: &'static str) -> Div {
    risk_mark(1., risk, name).h(u(PERM_COMMAND_LINE))
}

impl AskedCommand {
    pub(super) fn beside_the_title(&self) -> Option<Div> {
        let (risk, is_as_written) = match self {
            AskedCommand::AsWritten { risk, .. } => (*risk, true),
            AskedCommand::Steps(lines) => match &lines[..] {
                [one] => (one.risk, false),
                _ => (None, false),
            },
        };
        (risk.is_some() || is_as_written).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(PERM_NOTES_GAP))
                .children(risk.map(|risk| perm_risk(risk, "perm-risk")))
                .when(is_as_written, |d| d.child(cant_summarize(1.)))
        })
    }
}
