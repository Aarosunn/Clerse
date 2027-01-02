use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    App, Bounds, Div, ElementId, Hsla, InteractiveElement, IntoElement, Live, ParentElement,
    RenderOnce, SharedString, Styled, Window, canvas, div, fill, point, relative, size,
};

pub trait KeepsPress: InteractiveElement + Sized {
    fn keeps_press(self) -> Self {
        self.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
}

impl<E: InteractiveElement> KeepsPress for E {}

pub(super) fn newest<T: Default + 'static>(
    key: ElementId,
    now: T,
    window: &mut Window,
) -> std::rc::Rc<std::cell::RefCell<T>> {
    let cell = window.with_global_id(key, |key, window| {
        window.with_element_state(
            key,
            |cell: Option<std::rc::Rc<std::cell::RefCell<T>>>, _| {
                let cell = cell.unwrap_or_default();
                (cell.clone(), cell)
            },
        )
    });
    *cell.borrow_mut() = now;
    cell
}

pub(super) fn newest_handler<H: Clone + 'static>(
    key: ElementId,
    now: H,
    through: impl FnOnce(std::rc::Rc<std::cell::RefCell<H>>) -> H,
    window: &mut Window,
) -> H {
    type Kept<H> = (std::rc::Rc<std::cell::RefCell<H>>, H);
    window.with_global_id(key, |key, window| {
        window.with_element_state(key, |kept: Option<Kept<H>>, _| {
            let (cell, handler) = kept.unwrap_or_else(|| {
                let cell = std::rc::Rc::new(std::cell::RefCell::new(now.clone()));
                (cell.clone(), through(cell))
            });
            *cell.borrow_mut() = now;
            (handler.clone(), (cell, handler))
        })
    })
}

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

pub(super) fn close_x(ink: u32, group: &'static str) -> Div {
    text(TYPE_CLOSE_X, ink)
        .line_height(relative(1.))
        .group_hover(group, |s| s.text_color(color(TEXT)))
        .child("\u{d7}")
}

#[derive(IntoElement)]
pub struct Kbd {
    label: SharedString,
    soft: bool,
    large: bool,
}

pub fn kbd(label: impl Into<SharedString>) -> Kbd {
    Kbd {
        label: label.into(),
        soft: false,
        large: false,
    }
}

impl Kbd {
    pub fn soft(mut self) -> Self {
        self.soft = true;
        self
    }
    pub fn large(mut self) -> Self {
        self.soft = true;
        self.large = true;
        self
    }
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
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
        mono(TYPE_KEYCAP, TEXT_HINT)
            .h(u(18.))
            .min_w(u(18.))
            .px(u(4.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(4.5))
            .flex_none()
            .border_1()
            .border_color(color(KEYCAP_BORDER))
            .child(cap(TEXT_HINT))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotState {
    None,
    Waiting,
    Running,
    Idle,
    OnAccent,
}

pub fn dot(state: DotState) -> Div {
    let core = match state {
        DotState::OnAccent => 8.,
        _ => 6.5,
    };
    dot_sized(state, core)
}

pub fn dot_sized(state: DotState, core: f32) -> Div {
    let d = div().flex_none().size(u(core)).rounded_full();
    match state {
        DotState::None => div().w(u(0.)),
        DotState::Waiting => d.bg(color(PRIMARY_WARM)),
        DotState::Idle => d.bg(color(TEXT_FAINT)),
        DotState::OnAccent => d.bg(color(TEXT)),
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

pub(super) fn breathing_dot(ink: Hsla) -> Live {
    motion::pulse_live(motion::BREATH, move |bounds, t, window, _| {
        let b = motion::breath(t);
        let fill = ink.opacity(1. - 0.65 * b);
        motion::paint_dot(window, bounds, bounds.size.width * (1. - 0.3 * b), fill);
    })
    .size_full()
}

pub(super) fn ringing_dot(d: f32, ink: Hsla, ring: Hsla) -> Live {
    const SPREAD: f32 = 5.;
    motion::pulse_live(motion::PING, move |bounds, t, window, _| {
        let p = (t / 0.7).min(1.);
        let k = bounds.size.width / (d + 2. * SPREAD);
        let faded = ring.opacity(1. - p);
        motion::paint_dot(window, bounds, k * (d + 2. * SPREAD * p), faded);
        motion::paint_dot(window, bounds, k * d, ink);
    })
    .absolute()
    .inset(u(-SPREAD))
}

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

#[derive(IntoElement, Clone, Debug, Default, PartialEq)]
pub struct ContextMeter {
    pub agent: AgentLook,
    pub share: Option<f32>,
    pub inherited: Option<f32>,
    pub limit: Option<f32>,
    pub warn: bool,
    pub label: SharedString,
    pub open: bool,
}

pub const METER_GROUP: &str = "context-meter";

impl ContextMeter {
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
        let limit = self.limit;
        let track = self.agent.grey(CHAT_METER);
        let (number, hovered) = (self.number_ink(false), self.number_ink(true));
        let bars = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let k = b.size.height / METER_H;
                let dot = f32::from(k) * window.scale_factor();
                let mut stripe = |x: f32, w: f32, over: f32, c: u32| {
                    let at = b.origin + point(k * x, -k * over);
                    let h = b.size.height + k * (2. * over);
                    window.paint_quad(fill(Bounds::new(at, size(k * w, h)), color(c)));
                };
                let mut bar = |x: f32, w: f32, c: u32| stripe(x, w, 0., c);
                let whole = |v: f32| (v * dot).round() / dot;
                let wide = whole(METER_BAR).max(1. / dot);
                let filled = share.map(|_| (now * METER_W).max(wide));
                for i in 0..(METER_W / METER_STEP).ceil() as usize {
                    let x = whole(i as f32 * METER_STEP);
                    if filled.is_none_or(|filled| x + wide > filled) {
                        bar(x, wide.min(METER_W - x), track);
                    }
                }
                if let Some(filled) = filled {
                    bar(0., filled, TEXT);
                }
                if let Some(base) = base {
                    bar(0., (base * METER_W).max(METER_BASE_MIN), METER_BASE);
                }
                if let Some(limit) = limit {
                    let w = whole(METER_MARK).max(1. / dot);
                    let x = whole(limit * (METER_W - w));
                    stripe(x, w, METER_MARK_OVER, TEXT_SECONDARY);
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

#[derive(IntoElement)]
pub struct Swap {
    key: ElementId,
    value: SharedString,
    child: Div,
    motion: motion::Motion,
    rise: f32,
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
        rise: motion::SWAP_RISE,
    }
}

impl Swap {
    pub fn rise(mut self, rise: f32) -> Self {
        self.rise = rise;
        self
    }
}

#[derive(Default)]
struct Swaps {
    value: SharedString,
    count: usize,
}

impl Swaps {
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
            move |d, t| d.top(u(self.rise * (1. - t))).opacity(t),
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
