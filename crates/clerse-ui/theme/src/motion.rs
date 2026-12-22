//! Motion: every duration, wait and curve of the artifact by the name of what moves
//! ([`MOTIONS`], [`WAITS`]), and the few ways to play one.
//!
//! - [`play`]: once, when an element appears (a CSS `animation`).
//! - [`glide`]: a value of an element that is rebuilt every frame follows its target (a CSS
//!   `transition`): retargeted half way, it goes on from where it is.
//! - [`Tween`]: the same for state you keep yourself; positions, sizes, opacity, colours.
//! - [`pulse`]: for as long as the element is drawn. [`drain`], [`linger`]: a clock, a turn's time.
//!
//! Reduced motion (`CLERSE_NO_MOTION=1`, or the desktop's setting) is handled here: each of
//! these then gives the end state and asks for no frames. Code with a clock of its own asks
//! [`Motion::dur`] or [`disabled`].
//!
//! Rules: motion never blocks input (keys act on the target state at once), and it lives in the
//! views, never in the model (an animation must not force a re-derive per frame). Nothing is
//! redrawn at rest, except under a [`pulse`].
//!
//! Which v0.2.0 row uses what (besides the shared ones at the top of the table):
//!
//! | Row | Motions |
//! |---|---|
//! | P1 landing box | `BOX_*`, `HELD_*` |
//! | P2 sections, camera | `TILE_*`, `RELAX`, `BRANCH_NUDGE`, `CHAT_LIFT`, `CHAT_DROP`, `CAM_*` |
//! | P3 Views windows | `WINDOW_FLY`, `CARD_*`, `TAB_*`, `SYMBOL_TINT`, `LINK_MARCH`, `STAGE_FADE`, `HINT` |
//! | P4 branches | `BRANCH_*`, `BRANCHED`, `WINDOW_FOLD*`, `MESSAGE_PULL`, `MESSAGE_FLASH`, `FLASH_*`, `PILL_SWAP` |
//! | P5 agents | `EYE_TURN`, `LEFT_POPUP_*`, `FAN_*`, `TAB_*`, `CARD_IN`, `CAM_ROOM` |
//! | P6 shells | as P5 |
//! | P7 composer | `MENU_*`, `SUGGEST_*`, `EFFORT_FADE`, `MODE_SWAP`, `CONTEXT_*`, `SEND_RECOIL`, `COMPOSER_GLIDE`, `RECALL`, `QUEUE_*` |
//! | P8 in the chat | `MESSAGE_IN`, `WORD_*`, `TOOL_*`, `PLAN_*`, `TURN_*`, `WAIT_*`, `CAM_GO` (full screen, and back after a left popup), `CAM_ROOM` |
//! | P9 `/clear` | `CLEAR_*` |
//!
//! Not here: the artifact's recorded demo (`demo.css`, `demo.js`), which the app does not have,
//! and the launch and working mark ([`crate::mark`]), which is drawn from its own clock.

mod curves;
mod old;
mod reduced;
mod table;
#[cfg(test)]
mod tests;
mod tween;

pub use curves::*;
pub use old::*;
pub use reduced::{desktop_asks, disabled, dur, follow_desktop};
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

// ---- how far things move (design px, unless said otherwise) ----

/// How far a small menu rises or drops while it fades in.
pub const RISE: f32 = 4.;
/// How far a sent message rises into place (`bump`: `translateY(12px)`).
pub const BUMP_RISE: f32 = 12.;
/// How far a reply's first words rise, in ems (`wordup`: `top: .4em`).
pub const WORD_UP_EM: f32 = 0.4;
/// How low the composer starts when it settles after a send. The page also scales it to .994; a
/// box this size shows no difference.
pub const SEND_RECOIL_DROP: f32 = 3.;
pub const QUEUE_IN_RISE: f32 = 4.;
pub const QUEUE_MORE_RISE: f32 = 3.;
/// A branch window's slide from the left (`bwIn`), and a View card's rise (`tfIn`).
pub const BRANCH_IN_SLIDE: f32 = 26.;
pub const CARD_IN_RISE: f32 = 8.;
/// A pill's new word (`pillSwap`).
pub const SWAP_RISE: f32 = 4.;
/// A held chat's scale, about 30 % across and 10 % down (`.cwin.lifted`).
pub const LIFT_SCALE: f32 = 1.012;
pub const LIFT_ORIGIN: (f32, f32) = (0.3, 0.1);
pub const KEYS_RISE: f32 = 16.;
pub const WAIT_POP_RISE: f32 = 8.;
pub const WAIT_POP_SCALE: f32 = 0.985;
/// The selected row's agents pill comes from this far left, at this much of its size (`cmAgPop`).
pub const ROW_CHIP_SLIDE: f32 = 8.;
pub const ROW_CHIP_SCALE: f32 = 0.8;
/// A grown count at the top of its swell.
pub const COUNT_BUMP_SCALE: f32 = 1.5;
/// `/clear`: messages below this one start together with it.
pub const CLEAR_STAGGER_MAX: usize = 8;

// ---- shapes: motions with more than a start and an end ----

/// A sent message at eased progress `e`: (offset down, opacity).
pub fn bump(e: f32) -> (f32, f32) {
    let e = e.clamp(0., 1.);
    ((1. - e) * BUMP_RISE, e)
}

/// How deep into a breath phase `t` of a loop is: 0 at both ends, 1 half way, each half on CSS
/// `ease-in-out` ([`BREATH`], [`WAIT_PULSE`]).
pub fn breath(t: f32) -> f32 {
    ease_soft(1. - (2. * t.clamp(0., 1.) - 1.).abs())
}

/// Opacity of a turn's time at progress `t` of [`TURN_LINGER`]: in by 10%, there until 70%,
/// gone at the end.
pub fn linger_opacity(t: f32) -> f32 {
    (t / 0.1).min((1. - t) / 0.3).clamp(0., 1.)
}

/// A removed rule's row `ms` after it went: (opacity, height fraction left).
pub fn rule_out(ms: f32) -> (f32, f32) {
    (1. - RULE_FADE.at(ms), 1. - RULE_FOLD.at(ms))
}

/// An answered Waiting row `ms` after the answer: (opacity, height fraction left).
pub fn wait_leave(ms: f32) -> (f32, f32) {
    (1. - WAIT_LEAVE_FADE.at(ms), 1. - WAIT_LEAVE_FOLD.at(ms))
}

/// How long the settled mark stays after the launch has played (`wsplash`: done at `END + 0.5` s).
pub const SPLASH_HOLD_MS: u64 = 500;
/// How long a lit dot of the canvas's dot stream takes to fade (`LIFE = 0.7` s).
pub const STREAM_LIFE_MS: u64 = 700;

/// How far (0..1) into its swell a bumped count is at linear time `t` of [`COUNT_BUMP`]: up by
/// 40 %, then back. CSS applies the curve to each keyframe segment.
pub fn count_bump(t: f32) -> f32 {
    if t < 0.4 {
        ease_slide(t / 0.4)
    } else {
        1. - ease_slide((t - 0.4) / 0.6)
    }
}

/// How strong a branch window's flash is `ms` after the jump: held for the first 35 % of
/// [`BRANCH_FLASH`], then gone.
pub fn branch_flash(ms: f64) -> f32 {
    const HOLD: f32 = 0.35;
    let t = (ms / BRANCH_FLASH.ms as f64) as f32;
    1. - (BRANCH_FLASH.ease)((t - HOLD) / (1. - HOLD))
}

/// How strong a View card's flash is `ms` after the jump, with its class on for `hold_ms`: the
/// page's `bFlashM` holds past that, so the card is lit and then goes out at once.
pub fn card_flash(ms: f64, hold_ms: u64) -> f32 {
    if ms < hold_ms as f64 { 1. } else { 0. }
}

/// How a window comes onto the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A chat, or one unfolding: a short fade.
    Fade,
    /// A branch window: in from the left.
    Branch,
    /// A View card: up into place.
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

    /// At linear time `t`: (opacity, offset right, offset down), offsets in design px.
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

/// The `/clear` schedule: each message's wait, and how long everything takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearSchedule {
    pub item_delays_ms: Vec<u64>,
    pub fade_ms: u64,
    pub lines_ms: u64,
    pub composer_ms: u64,
}

impl ClearSchedule {
    pub fn new(item_count: usize, reduced_motion: bool) -> Self {
        if reduced_motion {
            return Self {
                item_delays_ms: vec![0; item_count],
                fade_ms: 0,
                lines_ms: 0,
                composer_ms: 0,
            };
        }
        let item_delays_ms = (0..item_count)
            .map(|i| (i.min(CLEAR_STAGGER_MAX) as u64) * CLEAR_STAGGER_MS)
            .collect();
        Self {
            item_delays_ms,
            fade_ms: CLEAR_OUT.ms,
            lines_ms: CLEAR_LINE.ms,
            composer_ms: CLEAR_COMPOSER.ms,
        }
    }

    /// How long the old thread stays: until its last message has faded and, with an open branch
    /// cut loose (`branches`), until that branch's line has gone too. Between two tiles of a
    /// section no line is drawn (as in the artifact), but everything after still waits for it.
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

/// What a cut-loose branch's head shows `ms` after its message was cleared: the label it had goes
/// out while the line does, then the one that says what was cleared comes in.
/// (it is the new label, opacity).
pub fn clear_label(ms: f32) -> (bool, f32) {
    let out = CLEAR_LINE.ms as f32;
    if ms < out {
        (false, 1. - CLEAR_LABEL_OUT.at(ms))
    } else {
        (true, CLEAR_LABEL_IN.at(ms - out))
    }
}

// ---- playing them ----

/// Play `f(element, progress)` once as `m` says, keyed by `id` (a new id plays it again):
/// progress is eased, 0 through the wait, and past 1 where the curve is. With motion off the
/// element is drawn at its end state (`f(el, 1.0)`).
pub fn play<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    m: Motion,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    timeline(el, id, m.total_ms(), move |el, ms| f(el, m.at(ms)))
}

/// Play `f(element, ms since it appeared)` once over `total_ms`: for an element with several
/// motions on one clock (each part asks its own [`Motion::at`]). With motion off, `f` gets the end.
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

/// The value on its way to `target` as `m` says, for an element that is rebuilt every frame;
/// remembered under `key`. The first draw is at rest on the target. Asks for frames only while
/// it moves. Call while rendering.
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

thread_local! {
    static HELD: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Stops [`now_ms`] at `ms` on this thread, for tests that count frames: a scroll pill that fades
/// while they count would add as many as the machine is slow.
#[doc(hidden)]
pub fn hold_clock(ms: f64) {
    HELD.set(Some(ms));
}

/// Now, on the clock all motion runs on: read this (or [`since`], [`now_ms`]) and never
/// `Instant::now()` for what moves on the screen. In tests it moves only by `advance_clock`.
pub fn now() -> Instant {
    gpui::motion_now()
}

/// How long ago `at` was, on the clock of [`now`].
pub fn since(at: Instant) -> Duration {
    now().saturating_duration_since(at)
}

/// Milliseconds on the clock of [`now`], for [`Tween`], scrollbars and other timestamps.
pub fn now_ms() -> f64 {
    if let Some(held) = HELD.get() {
        return held;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    since(*START.get_or_init(now)).as_secs_f64() * 1000.
}

/// Draws a view again later, for something that stays as it is until then and changes by itself.
/// Keep one per thing from frame to frame.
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

/// Play `f(element, opacity)` once over [`TURN_LINGER`], keyed by `id`: the element appears,
/// stays and fades out. With motion off it just stays (`f(el, 1.0)`).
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

/// Repeat `f(element, phase)` for as long as the element is drawn: the phase runs 0..1 every
/// round of `m`, linearly (shape it in `f`: the motion's own curve, or [`breath`]). Keyed by
/// `id`. With motion off the element is drawn at phase 0, which must be its rest state.
///
/// While one of these is on screen the view it is in, and those around it, are rendered every
/// frame: for a state that can last, use [`pulse_live`].
pub fn pulse<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    m: Motion,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if disabled() {
        return f(el, 0.).into_any_element();
    }
    el.with_animation(id, Animation::new(Duration::from_millis(m.ms)).repeat(), f)
        .into_any_element()
}

/// A [`pulse`] of something that needs no layout: `paint(bounds, phase)` in every frame, without
/// rendering the view it is in. For a state that can last: a running turn or tool. All that
/// repeat the same `m` are in step. With motion off it is painted once, at phase 0.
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

/// A dot in the middle of `bounds`, for [`pulse_live`].
pub fn paint_dot(window: &mut Window, bounds: Bounds<Pixels>, d: Pixels, color: Hsla) {
    let dot = Bounds::centered_at(bounds.center(), size(d, d));
    window.paint_quad(fill(dot, color).corner_radii(d / 2.));
}

/// `icon` turning on the spot, once a round of `m`; as large as the element.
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

/// Drain `f(element, progress)` linearly over `ms` (a countdown bar running out with its
/// clock, menu.js `drain`: `transition: width {secs}s linear`). Keyed by `id`: a new id starts
/// it over from progress 0. With motion off, or nothing left, it is drawn at progress 0: the
/// scene's own value, which the 1 s ticker moves.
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
