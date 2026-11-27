//! Small atoms: keycap, dot, badge, checkbox, toggle, slider, context meter.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    relative,
};

/// A keycap: 18 x 18 minimum, hairline outline, Geist Mono. `on_warm` is for keys inside the
/// warm primary button, whose outline and text are lighter.
#[derive(IntoElement)]
pub struct Kbd {
    label: SharedString,
    warm: bool,
    dim: bool,
}

pub fn kbd(label: impl Into<SharedString>) -> Kbd {
    Kbd {
        label: label.into(),
        warm: false,
        dim: false,
    }
}

impl Kbd {
    /// Keycap inside a warm (orange) button.
    pub fn on_warm(mut self) -> Self {
        self.warm = true;
        self
    }
    /// Keycap with no outline, only a faint label (the key of a focused/primary button).
    pub fn bare(mut self) -> Self {
        self.dim = true;
        self
    }
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (border, c) = if self.warm {
            (TEXT_SECONDARY, TEXT)
        } else {
            (KEYCAP_BORDER, TEXT_HINT)
        };
        let base = mono(11., c)
            .h(u(18.))
            .min_w(u(18.))
            .px(u(4.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(4.5))
            .flex_none();
        let base = if self.dim {
            base.text_color(color(TEXT_FAINT))
        } else {
            base.border_1().border_color(color(border))
        };
        base.child(self.label)
    }
}

/// A keycap holding an icon (the return key).
pub fn kbd_icon(i: Icon) -> Div {
    div()
        .h(u(18.))
        .min_w(u(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(4.5))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .flex_none()
        .child(icon(i, u(11.), color(TEXT_HINT)))
}

/// State of a thread: the small dot beside its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotState {
    /// Nothing is drawn (the slot keeps no width).
    None,
    /// Waiting on you: warm orange.
    Waiting,
    /// Running: a grey dot in a halo.
    Running,
    /// Idle: faint grey.
    Idle,
    /// Done: hint grey.
    Done,
    /// On the selected tab: near-white on the accent fill.
    OnAccent,
}

/// A status dot `size` design px wide (the halo of `Running` is inside that size).
pub fn dot(state: DotState, size: f32) -> Div {
    let d = div().flex_none().size(u(size)).rounded_full();
    match state {
        DotState::None => div().w(u(0.)),
        DotState::Waiting => d.bg(color(PRIMARY_WARM)),
        DotState::Idle => d.bg(color(TEXT_FAINT)),
        DotState::Done => d.bg(color(TEXT_HINT)),
        DotState::OnAccent => d.bg(color(TEXT)),
        DotState::Running => d
            .bg(color(KEYCAP_BORDER))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(u(size * 0.5))
                    .rounded_full()
                    .bg(color(TEXT_SECONDARY)),
            ),
    }
}

/// Count badge on the rail's inbox: warm orange disc, small number.
pub fn badge(n: u32) -> Div {
    text_w(10., TEXT, WEIGHT_SEMIBOLD)
        .size(u(16.))
        .flex_none()
        .rounded_full()
        .bg(color(PRIMARY_WARM))
        .flex()
        .items_center()
        .justify_center()
        .child(SharedString::from(n.to_string()))
}

/// 16 px checkbox: empty outline, or filled with a check.
pub fn checkbox(checked: bool) -> Div {
    let b = div()
        .size(u(16.))
        .flex_none()
        .rounded(u(4.))
        .flex()
        .items_center()
        .justify_center();
    if checked {
        b.bg(color(CHECKBOX_FILL))
            .child(icon(Icon::Check, u(12.), color(MENU_CARD)))
    } else {
        b.border_1().border_color(color(CHECKBOX_BORDER))
    }
}

/// 36 x 21 toggle. On: light track, dark knob at the right. Off: dark track, grey knob at the left.
pub fn toggle(on: bool) -> Div {
    let knob = div()
        .size(u(15.))
        .rounded_full()
        .bg(color(if on { MENU_CARD } else { TEXT_HINT }));
    let t = div()
        .w(u(36.))
        .h(u(21.))
        .flex_none()
        .rounded_full()
        .px(u(3.))
        .flex()
        .items_center()
        .bg(color(if on { TOGGLE_ON } else { KEYCAP_BORDER }));
    if on {
        t.justify_end().child(knob)
    } else {
        t.justify_start().child(knob)
    }
}

/// Slider: 4 px track, filled up to `fraction` (0..1), 16 px thumb. `width` in design px.
pub fn slider(fraction: f32, width: f32) -> Div {
    let f = fraction.clamp(0., 1.);
    let thumb = 16.;
    div()
        .w(u(width))
        .h(u(thumb))
        .flex_none()
        .relative()
        .child(
            div()
                .absolute()
                .top(u((thumb - 4.) / 2.))
                .left_0()
                .right_0()
                .h(u(4.))
                .rounded_full()
                .bg(color(SLIDER_TRACK))
                .child(
                    div()
                        .h_full()
                        .w(relative(f))
                        .rounded_full()
                        .bg(color(TEXT_SECONDARY)),
                ),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left(u((width - thumb) * f))
                .size(u(thumb))
                .rounded_full()
                .bg(color(TEXT)),
        )
}

/// Context meter: ten 3 x 11 bars, the first `filled` bright, then the "11.8k" label in mono.
pub fn context_meter(filled: usize, label: &str) -> Div {
    let bars = (0..10).map(|i| {
        div()
            .w(u(3.))
            .h(u(11.))
            .flex_none()
            .rounded(u(1.))
            .bg(color(if i < filled { TEXT_SECONDARY } else { TAG_FILL }))
    });
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(div().flex().items_center().gap(u(2.)).children(bars))
        .child(mono(11., TEXT_HINT).child(SharedString::from(label.to_string())))
}

/// Anything that can sit in a row: lets callers pass `AnyElement`s without ceremony.
pub fn any(e: impl IntoElement) -> AnyElement {
    e.into_any_element()
}
