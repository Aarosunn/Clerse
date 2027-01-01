mod curves;
mod reduced;
mod table;
#[cfg(test)]
mod tests;
mod tween;

pub use curves::*;
pub use reduced::{desktop_asks, disabled, dur, follow_desktop, force_on};
pub use table::*;
pub use tween::{Mix, Tween};

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, AnyElement, App, Bounds, ElementId, Hsla, IntoElement, Live, Pixels,
    ScaledPixels, TransformationMatrix, Window, fill, live, percentage, point, size,
};

use crate::icons::Icon;

pub(crate) const IDLES_FOR: Duration = Duration::from_secs(15);
pub const RISE: f32 = 4.;
pub const BUMP_RISE: f32 = 12.;
pub const WORD_UP_EM: f32 = 0.4;
const SEND_RECOIL_DROP: f32 = 3.;
const SEND_RECOIL_LOW: f32 = 0.4;
pub const QUEUE_IN_RISE: f32 = 4.;
pub const QUEUE_MORE_RISE: f32 = 3.;
pub const BRANCH_IN_SLIDE: f32 = 26.;
pub const CARD_IN_RISE: f32 = 8.;
pub const SWAP_RISE: f32 = 4.;
pub const LIFT_SCALE: f32 = 1.012;
pub const LIFT_ORIGIN: (f32, f32) = (0.3, 0.1);
pub const KEYS_RISE: f32 = 16.;
pub const WAIT_POP_RISE: f32 = 8.;
pub const WAIT_POP_SCALE: f32 = 0.985;
pub const ROW_CHIP_SLIDE: f32 = 8.;
pub const ROW_CHIP_SCALE: f32 = 0.8;
pub const COUNT_BUMP_SCALE: f32 = 1.5;
pub const CLEAR_STAGGER_MAX: usize = 8;

pub fn bump(e: f32) -> (f32, f32) {
    let e = e.clamp(0., 1.);
    ((1. - e) * BUMP_RISE, e)
}

pub fn breath(t: f32) -> f32 {
    ease_soft(1. - (2. * t.clamp(0., 1.) - 1.).abs())
}

pub fn linger_opacity(t: f32) -> f32 {
    (t / 0.1).min((1. - t) / 0.3).clamp(0., 1.)
}

pub fn rule_out(ms: f32) -> (f32, f32) {
    (1. - RULE_FADE.at(ms), 1. - RULE_FOLD.at(ms))
}

pub fn wait_leave(ms: f32) -> (f32, f32) {
    (1. - WAIT_LEAVE_FADE.at(ms), 1. - WAIT_LEAVE_FOLD.at(ms))
}

const CHAT_GONE_BY: f32 = 0.45;
const CHAT_COMES_FROM: f32 = 0.3;

pub fn chat_leaves(t: f32) -> f32 {
    1. - (t / CHAT_GONE_BY).clamp(0., 1.)
}

pub fn chat_comes(t: f32) -> f32 {
    ((t - CHAT_COMES_FROM) / (1. - CHAT_COMES_FROM)).clamp(0., 1.)
}

pub const STREAM_LIFE_MS: u64 = 700;

pub fn count_bump(t: f32) -> f32 {
    up_and_back(ease_slide, t)
}

pub fn talk_bump(ms: f64) -> f32 {
    let t = (ms / TALK_BUMP_MS as f64) as f32;
    if disabled() || t >= 1. {
        return 0.;
    }
    up_and_back(ease_lift, t)
}

fn up_and_back(ease: Ease, t: f32) -> f32 {
    if t < 0.4 {
        ease(t / 0.4)
    } else {
        1. - ease((t - 0.4) / 0.6)
    }
}

fn hold_then_fade(m: Motion, ms: f64) -> f32 {
    const HOLD: f32 = 0.35;
    let t = (ms / m.ms as f64) as f32;
    1. - (m.ease)((t - HOLD) / (1. - HOLD))
}

pub fn branch_flash(ms: f64) -> f32 {
    hold_then_fade(BRANCH_FLASH, ms)
}

pub fn new_part_light(age: Duration) -> f32 {
    if age >= Duration::from_millis(NEW_PART.ms) {
        0.
    } else if disabled() {
        1.
    } else {
        hold_then_fade(NEW_PART, age.as_secs_f64() * 1000.)
    }
}

pub fn card_flash(ms: f64, hold_ms: u64) -> f32 {
    if ms < hold_ms as f64 { 1. } else { 0. }
}

pub const WINDOW_FADE: Motion = Motion {
    ms: 180,
    delay_ms: 0,
    ease: ease_out_quint,
};
pub const OUTLINE_SHRINKS: Motion = Motion {
    ms: 200,
    delay_ms: 0,
    ease: ease_out_quint,
};
pub const REMOTE_GROWS: Motion = Motion {
    ms: 220,
    delay_ms: 0,
    ease: ease_lift,
};
pub const REMOTE_WORDS: Motion = Motion {
    ms: 200,
    delay_ms: 0,
    ease: ease_out,
};
pub const LINK_COPIED_MS: u64 = 1600;
pub const MAKE_ROOM: Motion = Motion {
    ms: 200,
    delay_ms: 0,
    ease: ease_out_quint,
};
pub const COMMAND_PAGE: Motion = Motion {
    ms: 260,
    delay_ms: 0,
    ease: ease_out_quint,
};
pub const HINT_SWAP: Motion = Motion {
    ms: 220,
    delay_ms: 0,
    ease: ease_lift,
};
pub const SWITCH: Motion = Motion {
    ms: 180,
    delay_ms: 0,
    ease: ease_quick,
};
pub const TALK_OPENS: Motion = Motion {
    ms: 240,
    delay_ms: 0,
    ease: ease_lift,
};
pub const TALK_FOLDS: Motion = Motion {
    ms: 220,
    delay_ms: 0,
    ease: ease_in_out,
};
pub const TALK_SLIDES: Motion = TALK_OPENS;
pub const TALK_CARET: Motion = Motion {
    ms: 200,
    delay_ms: 0,
    ease: ease_quick,
};
pub const TALK_WORDS: Motion = Motion {
    ms: 150,
    delay_ms: 0,
    ease: ease_css,
};
pub const TALK_HOVER: Motion = Motion {
    ms: 160,
    delay_ms: 0,
    ease: ease_css,
};
pub const TALK_COMES: Motion = REMOTE_WORDS;
pub const TALK_STAYS_MS: u64 = 900;
pub const TALK_BUMP_MS: u64 = 380;
pub const TALK_LINE_COMES: Motion = Motion {
    ms: 220,
    delay_ms: 0,
    ease: ease_out,
};
pub const TALK_ROOM: Motion = TALK_LINE_COMES;
pub const VIEWS_STAY_MS: u64 = 2500;

pub fn views_fade(comes: bool) -> Motion {
    let (ms, ease): (u64, Ease) = match (disabled(), comes) {
        (true, _) => (150, linear),
        (false, true) => (200, ease_soft),
        (false, false) => (700, ease_soft),
    };
    Motion {
        ms,
        delay_ms: 0,
        ease,
    }
}
pub const REFUSED_STAYS_MS: u64 = 6000;
pub const CAMERA_REVEAL_MS: u64 = 180;
pub const CAMERA_FOLLOW_MS: u64 = 180;
pub const CAMERA_FIT_MS: u64 = 260;
const CURSOR_BLINK_MS: f64 = 1100.;

pub fn cursor_shows(ms: f64) -> bool {
    disabled() || ms.rem_euclid(CURSOR_BLINK_MS) < CURSOR_BLINK_MS / 2.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Fade,
    Branch,
    Card,
}

impl Entry {
    pub fn ms(self) -> u64 {
        match self {
            Entry::Fade => WINDOW_FADE.ms,
            Entry::Branch => BRANCH_IN.ms,
            Entry::Card => CARD_IN.ms,
        }
    }

    pub fn at(self, t: f32) -> (f32, f32, f32) {
        match self {
            Entry::Fade => ((WINDOW_FADE.ease)(t), 0., 0.),
            Entry::Branch => {
                let e = (BRANCH_IN.ease)(t);
                (e, -BRANCH_IN_SLIDE * (1. - e), 0.)
            }
            Entry::Card => {
                let e = (CARD_IN.ease)(t);
                (e, 0., CARD_IN_RISE * (1. - e))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearSchedule {
    pub item_delays_ms: Vec<u64>,
    pub fade_ms: u64,
    pub lines_ms: u64,
}

impl ClearSchedule {
    pub fn new(item_count: usize, reduced_motion: bool) -> Self {
        if reduced_motion {
            return Self {
                item_delays_ms: vec![0; item_count],
                fade_ms: 0,
                lines_ms: 0,
            };
        }
        let item_delays_ms = (0..item_count)
            .map(|i| (i.min(CLEAR_STAGGER_MAX) as u64) * CLEAR_STAGGER_MS)
            .collect();
        Self {
            item_delays_ms,
            fade_ms: CLEAR_OUT.ms,
            lines_ms: CLEAR_LINE.ms,
        }
    }

    pub fn out_total_ms(&self, branches: bool) -> u64 {
        let items_end = self
            .item_delays_ms
            .last()
            .copied()
            .unwrap_or(0)
            .saturating_add(self.fade_ms);
        items_end.max(if branches { self.lines_ms } else { 0 })
    }
}

pub fn clear_label(ms: f32) -> (bool, f32) {
    let out = CLEAR_LINE.ms as f32;
    if ms < out {
        (false, 1. - CLEAR_LABEL_OUT.at(ms))
    } else {
        (true, CLEAR_LABEL_IN.at(ms - out))
    }
}

pub fn send_recoil(ms: f32) -> f32 {
    let (k, ease) = (ms / SEND_RECOIL.ms as f32, SEND_RECOIL.ease);
    let low = SEND_RECOIL_LOW;
    SEND_RECOIL_DROP
        * if k < low {
            ease((k / low).max(0.))
        } else {
            1. - ease(((k - low) / (1. - low)).min(1.))
        }
}

pub fn play<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    m: Motion,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    timeline(el, id, m.total_ms(), move |el, ms| f(el, m.at(ms)))
}

pub fn timeline<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    total_ms: u64,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    let total = total_ms as f32;
    if disabled() || total_ms == 0 {
        return f(el, total).into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(total_ms)),
        move |el, t| f(el, t * total),
    )
    .into_any_element()
}

pub fn glide<T: Mix + 'static>(
    key: impl Into<ElementId>,
    target: T,
    m: Motion,
    window: &mut Window,
    cx: &mut App,
) -> T {
    let state = window.use_keyed_state(key.into(), cx, |_, _| Tween::at_rest(target));
    let now = now_ms();
    let tween = state.update(cx, |t, _| {
        t.go(target, now, m);
        *t
    });
    if tween.running(now) {
        window.request_animation_frame();
    }
    tween.value(now)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static HELD: Cell<Option<f64>> = const { Cell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn hold_clock(ms: f64) {
    HELD.set(Some(ms));
}

pub fn now() -> Instant {
    gpui::motion_now()
}

pub fn since(at: Instant) -> Duration {
    now().saturating_duration_since(at)
}

pub fn now_ms() -> f64 {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(held) = HELD.get() {
        return held;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    since(*START.get_or_init(now)).as_secs_f64() * 1000.
}

#[derive(Clone, Default)]
pub struct Redraw(Rc<Cell<bool>>);

impl Redraw {
    pub fn after(&self, left: Duration, window: &mut Window, cx: &mut App) {
        if left.is_zero() {
            window.request_animation_frame();
            return;
        }
        if self.0.replace(true) {
            return;
        }
        let (waiting, view) = (self.0.clone(), window.current_view());
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(left).await;
                waiting.set(false);
                cx.update(|_, cx| cx.notify(view)).ok();
            })
            .detach();
    }
}

pub fn linger<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if disabled() {
        return f(el, 1.).into_any_element();
    }
    timeline(el, id, TURN_LINGER.ms, move |el, ms| {
        f(el, linger_opacity(ms / TURN_LINGER.ms as f32))
    })
}

pub fn pulse_live(
    m: Motion,
    paint: impl Fn(Bounds<Pixels>, f32, &mut Window, &mut App) + 'static,
) -> Live {
    static START: OnceLock<Instant> = OnceLock::new();
    live(move |bounds, window, cx| {
        if disabled() {
            return paint(bounds, 0., window, cx);
        }
        let ms = START.get_or_init(Instant::now).elapsed().as_millis() % m.ms as u128;
        paint(bounds, ms as f32 / m.ms as f32, window, cx);
        window.request_animation_frame();
    })
}

pub fn paint_dot(window: &mut Window, bounds: Bounds<Pixels>, d: Pixels, color: Hsla) {
    let dot = Bounds::centered_at(bounds.center(), size(d, d));
    window.paint_quad(fill(dot, color).corner_radii(d / 2.));
}

pub fn turning(icon: Icon, m: Motion, color: Hsla) -> Live {
    pulse_live(m, move |bounds, t, window, cx| {
        let center = bounds.center().scale(window.scale_factor());
        let turn = TransformationMatrix::unit()
            .translate(center)
            .rotate(percentage(t).into())
            .translate(point(
                ScaledPixels::from(0.) - center.x,
                ScaledPixels::from(0.) - center.y,
            ));
        (window.paint_svg(bounds, icon.path().into(), None, turn, color, cx)).ok();
    })
}

pub fn drain<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    ms: u64,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if disabled() || ms == 0 {
        return f(el, 0.).into_any_element();
    }
    el.with_animation(id, Animation::new(Duration::from_millis(ms)), f)
        .into_any_element()
}
