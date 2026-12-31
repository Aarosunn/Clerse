use super::command_steps::{cant_summarize, inked, risk_mark};
use super::*;
use gpui::{
    Div, InteractiveElement, ParentElement, SharedString, Styled, StyledText, div,
    prelude::FluentBuilder,
};
use std::ops::Range;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub enum AskedCommand {
    Steps(Arc<[AskedLine]>),
    AsWritten { risk: Option<Risk> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskedLine {
    pub text: SharedString,
    pub inks: Vec<(Range<usize>, StepInk)>,
    pub risk: Option<Risk>,
    pub kind: AskedLineKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskedLineKind {
    Step,
    LedStep,
    Heredoc,
}

impl AskedLine {
    pub(super) fn words(&self) -> StyledText {
        inked(&self.text, &self.inks)
    }

    pub(super) fn row(&self, n: usize, words: StyledText) -> Div {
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
        row.child(div().flex_auto().min_w_0().max_w_full().child(words))
            .children(self.risk.map(|risk| perm_risk(risk, "perm-risk")))
    }
}

pub(super) fn perm_risk(risk: Risk, name: &'static str) -> Div {
    risk_mark(1., risk, name).h(u(PERM_COMMAND_LINE))
}

impl AskedCommand {
    pub(super) fn beside_the_title(&self) -> Option<Div> {
        let (risk, is_as_written) = match self {
            AskedCommand::AsWritten { risk } => (*risk, true),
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
