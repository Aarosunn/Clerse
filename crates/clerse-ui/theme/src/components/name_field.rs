use super::*;
use gpui::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

const H: f32 = 20.;
pub(super) const NAME_FIELD_PAD: f32 = 6.;
const RADIUS: f32 = 5.;
const RING: f32 = 1.5;
const AIR: f32 = 18.;
const MIN_W: f32 = 96.;
const MAX_W: f32 = 320.;
pub(super) const CARET_W: f32 = 1.5;

pub(super) fn text_width(
    text: &SharedString,
    size: f32,
    weight: gpui::FontWeight,
    window: &Window,
) -> f32 {
    let k = f32::from(window.rem_size()) / 16.;
    let run = gpui::TextRun {
        len: text.len(),
        font: gpui::Font {
            weight,
            ..gpui::font(ui_font())
        },
        color: color(TEXT),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = (window.text_system()).shape_line(text.clone(), px(size * k), &[run], None);
    f32::from(line.width) / k
}

pub(super) fn typed_width(
    typed: &SharedString,
    size: f32,
    weight: gpui::FontWeight,
    room: f32,
    window: &Window,
) -> f32 {
    field_width(text_width(typed, size, weight, window), room)
}

fn field_width(text_w: f32, room: f32) -> f32 {
    (text_w + AIR).clamp(MIN_W, MAX_W).min(room.max(0.))
}

pub fn name_field(text: impl Into<SharedString>, input: impl IntoElement) -> NameField {
    NameField {
        input: input.into_any_element(),
        text: text.into(),
        size: TYPE_NAME_FIELD,
        weight: WEIGHT_MEDIUM,
        room: MAX_W,
        idle: false,
    }
}

pub(super) fn typed_line(size: f32, typed: &str, placeholder: &str, caret: bool) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .flex()
        .items_center()
        .children((!typed.is_empty()).then(|| text(size, TEXT).child(sh(typed))))
        .children(caret.then(|| {
            div()
                .w(u(CARET_W))
                .h(u(17.))
                .flex_none()
                .bg(color(ACCENT_TEXT))
        }))
        .children((typed.is_empty()).then(|| text(size, TEXT_HINT).child(sh(placeholder))))
}

pub(super) fn end_in_sight(line: Div) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .justify_end()
        .child(line.min_w_full().flex_none())
}

pub fn typed_name_field(typed: &str, placeholder: &str, on: bool) -> NameField {
    let shown = if typed.is_empty() { placeholder } else { typed };
    let line = typed_line(TYPE_NAME_FIELD, typed, placeholder, on).font_weight(WEIGHT_MEDIUM);
    let field = name_field(shown.to_string(), end_in_sight(line));
    NameField { idle: !on, ..field }
}

#[derive(IntoElement)]
pub struct NameField {
    input: AnyElement,
    text: SharedString,
    size: f32,
    weight: gpui::FontWeight,
    room: f32,
    idle: bool,
}

impl NameField {
    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub(super) fn font(mut self, size: f32, weight: gpui::FontWeight) -> Self {
        self.size = size;
        self.weight = weight;
        self
    }

    pub(super) fn room(mut self, w: f32) -> Self {
        self.room = w;
        self
    }

    pub(super) fn width(&self, window: &Window) -> f32 {
        typed_width(&self.text, self.size, self.weight, self.room, window)
    }
}

impl RenderOnce for NameField {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let line = if self.idle {
            KEYCAP_BORDER
        } else {
            NAME_FIELD_RING
        };
        let ring = ring(0., RING, RADIUS).border_color(color(line));
        text_w(self.size, TEXT, self.weight)
            .id("name-field")
            .w(u(self.width(window)))
            .max_w_full()
            .min_w_0()
            .h(u(H))
            .px(u(NAME_FIELD_PAD))
            .flex()
            .items_center()
            .rounded(u(RADIUS))
            .bg(color(NAME_FIELD_FILL))
            .relative()
            .child(ring)
            .cursor_text()
            .when(!self.idle, |d| {
                d.keeps_press().on_click(|_, _, cx| cx.stop_propagation())
            })
            .child(div().w_full().min_w_0().overflow_hidden().child(self.input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_is_as_wide_as_its_text_within_96_and_320_and_its_header() {
        assert_eq!(field_width(150., 400.), 168.);
        assert_eq!(field_width(10., 400.), 96.);
        assert_eq!(field_width(900., 400.), 320.);
        assert_eq!(field_width(150., 120.), 120., "never past its header");
        assert_eq!(field_width(150., -5.), 0.);
    }
}
