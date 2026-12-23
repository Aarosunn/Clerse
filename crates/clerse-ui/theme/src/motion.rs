//! Every duration, wait and curve by the name of what moves ([`MOTIONS`], [`WAITS`]), and the ways
//! to play one: [`play`] once, [`glide`] and [`Tween`] towards a target, [`pulse_live`] for as long
//! as the element is drawn. With reduced motion each gives the end state and asks for no frames.
//! Motion lives in the views, never in the model: keys act on the target state at once.

mod curves;
mod old;
mod reduced;
mod table;
#[cfg(test)]
mod tests;
mod tween;

pub use curves::*;
pub use old::*;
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

// How far things move, in design px unless said otherwise.

pub const RISE: f32 = 4.;
pub const BUMP_RISE: f32 = 12.;
/// In ems.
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
/// Messages below this one start together with it.
pub const CLEAR_STAGGER_MAX: usize = 8;

/// `e`: eased progress. Returns (offset down, opacity).
pub fn bump(e: f32) -> (f32, f32) {
    let e = e.clamp(0., 1.);
    ((1. - e) * BUMP_RISE, e)
}

/// `t`: the phase of a loop, 0..1. 0 at both ends, 1 half way.
pub fn breath(t: f32) -> f32 {
    ease_soft(1. - (2. * t.clamp(0., 1.) - 1.).abs())
}

/// `t`: progress of [`TURN_LINGER`].
pub fn linger_opacity(t: f32) -> f32 {
    (t / 0.1).min((1. - t) / 0.3).clamp(0., 1.)
}

/// (opacity, height fraction left) `ms` after it went.
pub fn rule_out(ms: f32) -> (f32, f32) {
    (1. - RULE_FADE.at(ms), 1. - RULE_FOLD.at(ms))
}

/// (opacity, height fraction left) `ms` after the answer.
pub fn wait_leave(ms: f32) -> (f32, f32) {
    (1. - WAIT_LEAVE_FADE.at(ms), 1. - WAIT_LEAVE_FOLD.at(ms))
}

pub const SPLASH_HOLD_MS: u64 = 500;
pub const STREAM_LIFE_MS: u64 = 700;

/// How far (0..1) into its swell a bumped count is at linear time `t`. CSS applies the curve to
/// each keyframe segment.
pub fn count_bump(t: f32) -> f32 {
    if t < 0.4 {
        ease_slide(t / 0.4)
    } else {
        1. - ease_slide((t - 0.4) / 0.6)
    }
}

/// 0..1, `ms` after the jump.
pub fn branch_flash(ms: f64) -> f32 {
    const HOLD: f32 = 0.35;
    let t = (ms / BRANCH_FLASH.ms as f64) as f32;
    1. - (BRANCH_FLASH.ease)((t - HOLD) / (1. - HOLD))
}

/// 0..1, `ms` after the jump; it goes out at once after `hold_ms`.
pub fn card_flash(ms: f64, hold_ms: u64) -> f32 {
    if ms < hold_ms as f64 { 1. } else { 0. }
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
            Entry::Fade => BASE_MS,
            Entry::Branch => BRANCH_IN.ms,
            Entry::Card => CARD_IN.ms,
        }
    }

    /// `t`: linear time. (opacity, offset right, offset down), offsets in design px.
    pub fn at(self, t: f32) -> (f32, f32, f32) {
        match self {
            Entry::Fade => (ease(t), 0., 0.),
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

/// Each message's wait, and how long everything takes.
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

    /// Until its last message has faded and, with an open branch cut loose (`branches`), until that
    /// branch's line has gone too.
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

/// `ms` after a branch's message was cleared: (it is the new label, opacity).
pub fn clear_label(ms: f32) -> (bool, f32) {
    let out = CLEAR_LINE.ms as f32;
    if ms < out {
        (false, 1. - CLEAR_LABEL_OUT.at(ms))
    } else {
        (true, CLEAR_LABEL_IN.at(ms - out))
    }
}

/// Design px, `ms` after a send.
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

/// Plays `f(element, progress)` once, keyed by `id` (a new id plays it again). Progress is eased, 0
/// through the wait, and past 1 where the curve is. With motion off: `f(el, 1.0)`.
pub fn play<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    m: Motion,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    timeline(el, id, m.total_ms(), move |el, ms| f(el, m.at(ms)))
}

/// Plays `f(element, ms since it appeared)` once over `total_ms`, for several motions on one clock
/// (each part asks its own [`Motion::at`]). With motion off, `f` gets the end.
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

/// The value on its way to `target`, remembered under `key`. The first draw is at rest on the
/// target. Asks for frames only while it moves. Call while rendering.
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

/// Stops [`now_ms`] at `ms` on this thread.
#[cfg(any(test, feature = "test-support"))]
pub fn hold_clock(ms: f64) {
    HELD.set(Some(ms));
}

/// The clock all motion runs on: never read `Instant::now()` for what moves on the screen. In tests
/// it moves only by `advance_clock`.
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

/// Draws a view again later. Keep one per thing from frame to frame.
#[derive(Clone, Default)]
pub struct Redraw(Rc<Cell<bool>>);

impl Redraw {
    /// Draws the current view again once `left` is over; zero is the next frame. Only one timer
    /// runs at a time: if things have changed when it ends, that render asks again.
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
                // An error is a window that has closed.
                cx.update(|_, cx| cx.notify(view)).ok();
            })
            .detach();
    }
}

/// Plays `f(element, opacity)` once, keyed by `id`: it appears, stays and fades out. With motion
/// off it just stays.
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

/// Repeats `paint(bounds, phase)` in every frame for as long as this is drawn, without rendering
/// the view it is in. The phase runs 0..1 every round of `m`, linearly. With motion off it is
/// painted once, at phase 0, which must be its rest state.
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
        // An error is an icon that is not there; `every_icon_loads` sees to that.
        (window.paint_svg(bounds, icon.path().into(), turn, color, cx)).ok();
    })
}

/// Drains `f(element, progress)` linearly over `ms`. Keyed by `id`: a new id starts it over. With
/// motion off, or nothing left, it is drawn at progress 0.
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
