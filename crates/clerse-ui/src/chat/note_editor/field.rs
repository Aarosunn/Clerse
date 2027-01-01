use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    Save,
    Send,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub max_chars: usize,
    pub hint: &'static str,
    pub size: f32,
    pub line: f32,
    pub min_h: f32,
    pub max_h: Option<f32>,
    pub enter: Enter,
    pub caret: u32,
    pub math: bool,
}

impl Field {
    pub fn composer(min_h: f32, max_h: f32) -> Self {
        Field {
            max_chars: usize::MAX,
            hint: "",
            size: TYPE_BODY,
            line: COMPOSER_LINE,
            min_h,
            max_h: Some(max_h),
            enter: Enter::Send,
            caret: ACCENT_TEXT,
            math: true,
        }
    }

    pub(super) fn lines(&self, roomy: Option<f32>) -> gpui::Div {
        let (size, min_h) = match roomy {
            Some(grown) => (ROOMY_SIZE, ROOMY_MIN_H - ROOMY_GROWTH * (1. - grown)),
            None => (self.size, self.min_h),
        };
        ui::text(size, TEXT)
            .line_height(relative(self.line))
            .w_full()
            .min_h(u(min_h))
            .whitespace_normal()
    }

    /// What a box without the caret shows: the words, as large and where the editor has them.
    pub fn still(
        &self,
        words: SharedString,
        (ink, agent): (u32, ui::AgentLook),
        roomy: Option<f32>,
        scroll: &gpui::ScrollHandle,
    ) -> gpui::Stateful<gpui::Div> {
        let drawn = match ui::FormulaText::of("still-words", &words, agent).filter(|_| self.math) {
            Some(formulas) => formulas.into_any_element(),
            None => words.into_any_element(),
        };
        let lines = self.lines(roomy).text_color(color(ink)).child(drawn);
        scrolled(self.max_h, scroll, lines)
    }
}

pub(super) fn scrolled(
    max_h: Option<f32>,
    scroll: &gpui::ScrollHandle,
    lines: impl IntoElement,
) -> gpui::Stateful<gpui::Div> {
    gpui::div()
        .id("note-field")
        .w_full()
        .when_some(max_h, |d, h| d.max_h(u(h)))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(lines)
}

const ROOMY_SIZE: f32 = 15.5;
const ROOMY_MIN_H: f32 = 110.;
const CHAT_MIN_H: f32 = 21.;
pub(crate) const CHAT_MAX_H: f32 = 110.;
pub(crate) const ROOMY_GROWTH: f32 = ROOMY_MIN_H - ROOMY_SIZE * COMPOSER_LINE;

pub const COMPOSER_LINE: f32 = 1.5;

pub fn chat_box() -> Field {
    Field::composer(CHAT_MIN_H, CHAT_MAX_H)
}

pub fn btw_box() -> Field {
    Field::composer(3. * 21. + 16. - 22., 180. - 22.)
}
