//! The one field a name is edited in, wherever the name stands (UX page `.sx-in`): a chat's,
//! branch's, View's or Views window's tab, a section's tab, the crumb.

use super::*;
use gpui::{
    AnyElement, App, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

/// Its height, side padding (the text starts this far in) and corner radius.
const H: f32 = 20.;
pub(super) const NAME_FIELD_PAD: f32 = 6.;
const RADIUS: f32 = 5.;
const RING: f32 = 1.5;
/// Room for the caret and the padding beside the text, and the least and most width.
const AIR: f32 = 18.;
const MIN_W: f32 = 96.;
const MAX_W: f32 = 320.;

/// The width of `text` in the UI font, design px.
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

/// How wide the field is for a text `text_w` wide in a header with room for `room`.
fn field_width(text_w: f32, room: f32) -> f32 {
    (text_w + AIR).clamp(MIN_W, MAX_W).min(room.max(0.))
}

/// A name's field: `input` (a text input) holding `text`, in a tab's own type.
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

/// The text of a field the app holds itself (the Hub's): what was typed or the placeholder, with
/// the caret at its end while the field has the keys.
pub(super) fn typed_line(size: f32, typed: &str, placeholder: &str, caret: bool) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .flex()
        .items_center()
        .children((!typed.is_empty()).then(|| text(size, TEXT).child(sh(typed))))
        .children(caret.then(|| div().w(u(1.5)).h(u(17.)).flex_none().bg(color(ACCENT_TEXT))))
        .children((typed.is_empty()).then(|| text(size, TEXT_HINT).child(sh(placeholder))))
}

/// A name's field without a text input: the app holds what was typed. A text longer than the
/// field shows its end, where the caret is. Not `on`: it waits for a click, its outline faint.
pub fn typed_name_field(typed: &str, placeholder: &str, on: bool) -> NameField {
    let shown = if typed.is_empty() { placeholder } else { typed };
    let line = typed_line(TYPE_NAME_FIELD, typed, placeholder, on)
        .font_weight(WEIGHT_MEDIUM)
        .min_w_full()
        .flex_none();
    let field = name_field(shown.to_string(), div().flex().justify_end().child(line));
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
    /// The type of the name it stands for, where that is not a tab's (a section, the crumb).
    pub(super) fn font(mut self, size: f32, weight: gpui::FontWeight) -> Self {
        self.size = size;
        self.weight = weight;
        self
    }

    /// The most width its header has for it. A parent that shrinks its children needs none.
    pub(super) fn room(mut self, w: f32) -> Self {
        self.room = w;
        self
    }

    /// Its width now: it grows with the text.
    pub(super) fn width(&self, window: &Window) -> f32 {
        let text = text_width(&self.text, self.size, self.weight, window);
        field_width(text, self.room)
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
            // A tab with less room than that shrinks it: it ends before the slope.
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
            // A press in it places the caret: it never holds the header or clicks it. An idle
            // one leaves the click to its row, which gives it the keys.
            .when(!self.idle, |d| {
                d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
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
