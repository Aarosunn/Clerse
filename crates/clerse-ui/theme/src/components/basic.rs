//! Small atoms: keycap, dot, badge, checkbox, toggle, slider, context meter.

use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, Window, canvas, div, fill, point, px, relative, size,
};

/// A ring `w` wide, `gap` outside the box of the positioned element it is put in, whose corners
/// have `radius` (design px). A border: gpui draws nothing for a shadow without blur, which is
/// how the page draws its rings.
pub(super) fn ring(gap: f32, w: f32, radius: f32) -> Div {
    let out = gap + w;
    div()
        .absolute()
        .top(u(-out))
        .right(u(-out))
        .bottom(u(-out))
        .left(u(-out))
        .rounded(u(radius + out))
        .border(u(w))
}

/// The x that closes a list or a panel: a character of the UI face, as on the page
/// (`.cside-x`, `.tp-x`, `.cx-x`: `&times;` at 15 px), thinner than the icon. It lights with `group`.
pub(super) fn close_x(ink: u32, group: &'static str) -> Div {
    text(TYPE_CLOSE_X, ink)
        .line_height(relative(1.))
        .group_hover(group, |s| s.text_color(color(TEXT)))
        .child("\u{d7}")
}

/// A keycap: 18 x 18 minimum, hairline outline, Geist Mono. `on_warm` is for keys inside the
/// warm primary button, whose outline and text are lighter.
#[derive(IntoElement)]
pub struct Kbd {
    label: SharedString,
    warm: bool,
    dim: bool,
    soft: bool,
    large: bool,
}

pub fn kbd(label: impl Into<SharedString>) -> Kbd {
    Kbd {
        label: label.into(),
        warm: false,
        dim: false,
        soft: false,
        large: false,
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
    /// The soft keycap of the Hub's status bar (`? keys`): 20 x 20 minimum, no outline, a raised
    /// fill, the text colour.
    pub fn soft(mut self) -> Self {
        self.soft = true;
        self
    }
    /// The soft keycap at the size of a keys sheet's (`.cm-keys .cm-kbd`): 24 high, 12 px label.
    pub fn large(mut self) -> Self {
        self.soft = true;
        self.large = true;
        self
    }
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        // The return key is drawn, not typed (menu.js `kbd`).
        let cap = |c: u32| match self.label.as_ref() {
            "\u{21b5}" => icon(Icon::CornerDownLeft, u(11.), color(c)).into_any_element(),
            _ => self.label.clone().into_any_element(),
        };
        if self.soft {
            let (size, side, px, radius) = if self.large {
                (TYPE_KEYCAP_LARGE, 24., 7., 6.)
            } else {
                (TYPE_KEYCAP, 20., 6., 5.)
            };
            return mono(size, TEXT)
                .h(u(side))
                .min_w(u(side))
                .px(u(px))
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(radius))
                .flex_none()
                .bg(color(KEYCAP_SOFT))
                .child(cap(TEXT));
        }
        let (border, c) = if self.warm {
            (TEXT_SECONDARY, TEXT)
        } else {
            (KEYCAP_BORDER, TEXT_HINT)
        };
        let base = mono(TYPE_KEYCAP, c)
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
        base.child(cap(if self.dim { TEXT_FAINT } else { c }))
    }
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

/// A status dot at its natural size: waiting, idle and done 6.5, running a 13 px ring round the
/// core (canvas-1 Parked dots, canvas-2/3 running dots).
pub fn dot(state: DotState) -> Div {
    let core = match state {
        DotState::OnAccent => 8.,
        _ => 6.5,
    };
    dot_sized(state, core)
}

/// A status dot whose core is `core` design px wide (a running dot's ring is twice that).
pub fn dot_sized(state: DotState, core: f32) -> Div {
    let d = div().flex_none().size(u(core)).rounded_full();
    match state {
        DotState::None => div().w(u(0.)),
        DotState::Waiting => d.bg(color(PRIMARY_WARM)),
        DotState::Idle | DotState::Done => d.bg(color(TEXT_FAINT)),
        DotState::OnAccent => d.bg(color(TEXT)),
        // The ring overhangs the core without taking layout width (canvas-1 title x).
        DotState::Running => div()
            .relative()
            .flex_none()
            .size(u(core))
            .child(
                div()
                    .absolute()
                    .left(u(-core / 2.))
                    .top(u(-core / 2.))
                    .size(u(core * 2.))
                    .rounded_full()
                    .bg(color(KEYCAP_BORDER)),
            )
            .child(d.absolute().top_0().left_0().bg(color(TEXT_SECONDARY))),
    }
}

/// Count badge on the rail's inbox: warm orange disc, grows for two digits.
pub fn badge(n: u32) -> Div {
    text_w(10., TEXT, WEIGHT_SEMIBOLD)
        .h(u(16.))
        .min_w(u(16.))
        .px(u(if n >= 10 { 4.5 } else { 0. }))
        .flex_none()
        .rounded_full()
        .bg(color(PRIMARY_WARM))
        .flex()
        .items_center()
        .justify_center()
        .child(SharedString::from(n.to_string()))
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

/// Slider: 4 px track, filled up to `fraction` (0..1), 16 px thumb. `width` in design px. The
/// fill and thumb are the accent's outline and text tones (menu.css `.slider`).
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
                        .bg(color(ACCENT_OUTLINE)),
                ),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left(u((width - thumb) * f))
                .size(u(thumb))
                .rounded_full()
                .bg(color(ACCENT_TEXT)),
        )
}

/// The context meter in the text box (index.html `.cmeter`, `.cnum`): how much of the model's
/// window the chat fills, and the number beside it.
#[derive(IntoElement, Clone, Debug, Default, PartialEq)]
pub struct ContextMeter {
    /// The filled share, 0 to 1. `None`: not known, nothing is filled.
    pub share: Option<f32>,
    /// A branch: the share that was there before its first message, drawn grey.
    pub inherited: Option<f32>,
    /// The CLI is about to compact: amber.
    pub warn: bool,
    /// "11.8k"; empty while not known.
    pub label: SharedString,
    /// Its panel is open: the number is bright, as under the pointer ([`METER_GROUP`]).
    pub open: bool,
}

/// The hover group a [`ContextMeter`] brightens its number with.
pub const METER_GROUP: &str = "context-meter";

impl ContextMeter {
    /// The colour of the number, with the pointer (`hovered`) on the meter or not. Amber stays: on
    /// the page `.cctx.warn .cnum` comes after the rule for the open and the hovered one.
    fn number_ink(&self, hovered: bool) -> u32 {
        if self.warn {
            WARN_AMBER
        } else if self.open || hovered {
            TEXT
        } else {
            TEXT_HINT
        }
    }
}

impl RenderOnce for ContextMeter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let share = self.share.map(|s| s.clamp(0., 1.));
        let to = share.unwrap_or(0.);
        let now = motion::glide("context-meter", to, motion::CONTEXT_METER, window, cx);
        let base = self.inherited.map(|s| s.clamp(0., 1.));
        let lit = if self.warn { WARN_AMBER } else { TEXT };
        let (number, hovered) = (self.number_ink(false), self.number_ink(true));
        // One element, not a box per bar: it is laid out in every frame of the chat it is in.
        let bars = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let k = b.size.height / METER_H;
                let dot = f32::from(k) * window.scale_factor();
                let mut bar = |x: f32, w: f32, c: u32| {
                    let at = b.origin + point(k * x, px(0.));
                    window.paint_quad(fill(Bounds::new(at, size(k * w, b.size.height)), color(c)));
                };
                // Whole device pixels, the same for each: rounded on its own, one bar in eight
                // came out half as wide as the others in a small chat.
                let wide = (METER_BAR * dot).round().max(1.) / dot;
                for i in 0..(METER_W / METER_STEP).ceil() as usize {
                    let x = (i as f32 * METER_STEP * dot).round() / dot;
                    bar(x, wide.min(METER_W - x), METER_TRACK);
                }
                if share.is_some() {
                    bar(0., (now * METER_W).max(METER_BAR), lit);
                }
                if let Some(base) = base {
                    bar(0., (base * METER_W).max(METER_BASE_MIN), METER_BASE);
                }
            },
        )
        .flex_none()
        .w(u(METER_W))
        .h(u(METER_H));
        div().flex().items_center().gap(u(9.)).child(bars).child(
            mono(TYPE_KEYCAP, number)
                .group_hover(METER_GROUP, move |s| s.text_color(color(hovered)))
                .child(self.label),
        )
    }
}

/// Overlay shown over a chat window while dragging files onto it (M60, artifact `.play .cdrop`).
pub fn drop_overlay() -> Div {
    div()
        .debug_selector(|| "chat-drop-overlay".into())
        .absolute()
        .inset(u(10.))
        .rounded(u(10.))
        .border_2()
        .border_dashed()
        .border_color(color(ACCENT))
        .bg(color_a(DROP_OVERLAY_BG_A))
        .flex()
        .items_center()
        .justify_center()
        .child(
            text(TYPE_BODY, DROP_OVERLAY_TEXT)
                .font_weight(WEIGHT_SEMIBOLD)
                .child("Drop files or images to attach"),
        )
}

/// Anything that can sit in a row: lets callers pass `AnyElement`s without ceremony.
pub fn any(e: impl IntoElement) -> AnyElement {
    e.into_any_element()
}

/// A pill whose word changes slides the new one up into place (UX page `pillSwap`). The first
/// draw is still: only a change plays, every time.
#[derive(IntoElement)]
pub struct Swap {
    key: ElementId,
    value: SharedString,
    child: Div,
    motion: motion::Motion,
}

pub fn swap(
    key: impl Into<ElementId>,
    value: impl Into<SharedString>,
    motion: motion::Motion,
    child: Div,
) -> Swap {
    Swap {
        key: key.into(),
        value: value.into(),
        child,
        motion,
    }
}

/// The value last drawn and how many times it has changed.
#[derive(Default)]
struct Swaps {
    value: SharedString,
    count: usize,
}

impl Swaps {
    /// Draw `value`; the number of the swap to play (0: none yet).
    fn see(&mut self, value: &SharedString) -> usize {
        if self.value != *value {
            self.value = value.clone();
            self.count += 1;
        }
        self.count
    }
}

impl RenderOnce for Swap {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = self.value.clone();
        let state = window.use_keyed_state(self.key.clone(), cx, |_, _| Swaps { value, count: 0 });
        let count = state.update(cx, |s, _| s.see(&self.value));
        if count == 0 {
            return self.child.into_any_element();
        }
        motion::play(
            self.child.relative(),
            (self.key, count.to_string()),
            self.motion,
            |d, t| d.top(u(motion::SWAP_RISE * (1. - t))).opacity(t),
        )
    }
}

#[cfg(test)]
mod swap_tests {
    use super::*;

    #[test]
    fn the_context_number_is_bright_when_open_or_hovered_and_amber_when_nearly_full() {
        let of = |open, warn| {
            let m = ContextMeter {
                open,
                warn,
                ..Default::default()
            };
            (m.number_ink(false), m.number_ink(true))
        };
        assert_eq!(of(false, false), (TEXT_HINT, TEXT));
        assert_eq!(of(true, false), (TEXT, TEXT));
        assert_eq!(of(false, true), (WARN_AMBER, WARN_AMBER));
        assert_eq!(of(true, true), (WARN_AMBER, WARN_AMBER));
    }

    #[test]
    fn a_swap_plays_on_each_change_and_not_on_the_first_draw() {
        let mut s = Swaps {
            value: "ask".into(),
            count: 0,
        };
        assert_eq!(s.see(&"ask".into()), 0);
        assert_eq!(s.see(&"plan".into()), 1);
        assert_eq!(s.see(&"plan".into()), 1);
        assert_eq!(s.see(&"ask".into()), 2);
    }
}
