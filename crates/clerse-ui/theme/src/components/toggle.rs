use super::*;
use crate::motion::Mix;
use gpui::{Div, ParentElement, Styled, div};

const SIZE: (f32, f32) = (36., 20.);
const KNOB: f32 = 12.;
const AIR: f32 = 3.;
const WAY: f32 = 16.;

pub fn toggle(on: f32, knob: Div) -> Div {
    let rest = gpui::Hsla {
        a: 0.,
        ..color(TEXT_FAINT)
    };
    div()
        .relative()
        .flex_none()
        .w(u(SIZE.0))
        .h(u(SIZE.1))
        .rounded(u(SIZE.1 / 2.))
        .border_1()
        .border_color(color(KEYCAP_BORDER).mix(color(TEXT_FAINT), on))
        .bg(rest.mix(color(TEXT_FAINT), on))
        .child(
            knob.absolute()
                .left(u(AIR + WAY * on))
                .top(u(AIR))
                .size(u(KNOB))
                .rounded(u(KNOB / 2.))
                .bg(color(TEXT_HINT).mix(color(TEXT), on)),
        )
}
