//! What the chat window, the workbench and the camera still call by its v0.1.0 name. The row that
//! rewrites such a file uses the table instead, and takes the name out here.

use super::*;

/// The app's own beats, from before the artifact had one for the thing: a popover, a window that
/// just appears, a short camera move; the long camera move.
pub const FAST_MS: u64 = 120;
pub const BASE_MS: u64 = 180;
pub const SLOW_MS: u64 = 260;

pub fn fast() -> Duration {
    dur(FAST_MS)
}
pub fn base() -> Duration {
    dur(BASE_MS)
}

/// The app's own ease-out (quintic: quick start, soft landing) for those beats.
pub fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(5)
}

pub const BUMP_MS: u64 = MESSAGE_IN.ms;
pub const WORD_UP_MS: u64 = WORD_UP.ms;
pub const COMPOSER_GLIDE_MS: u64 = COMPOSER_GLIDE.ms;
pub const SEND_RECOIL_MS: u64 = SEND_RECOIL.ms;
pub const QUEUE_SLIDE_MS: u64 = QUEUE_SLIDE.ms;
pub const CLEAR_FADE_MS: u64 = CLEAR_OUT.ms;
pub const CLEAR_COMPOSER_MS: u64 = CLEAR_COMPOSER.ms;
pub const FOLD_MS: u64 = TOOL_FOLD.ms;
pub const UNFOLD_MS: u64 = TOOL_UNFOLD.ms;
pub const DRAWER_IN_MS: u64 = DRAWER_IN.ms;
pub const DRAWER_OUT_MS: u64 = DRAWER_OUT.ms;
pub const STAGE_FADE_MS: u64 = STAGE_FADE.ms;
pub const SPLASH_OUT_MS: u64 = SPLASH_OUT.total_ms();

/// The leaving splash's opacity at linear time `t` (0..1) of [`SPLASH_OUT_MS`].
pub fn splash_out(t: f32) -> f32 {
    1. - SPLASH_OUT.at(t * SPLASH_OUT_MS as f32)
}

pub fn hub_fade_out() -> Duration {
    HUB_OUT.dur()
}

pub fn ease_hub_out(t: f32) -> f32 {
    ease_out(t)
}

/// [`play`] with the app's own ease-out over `d`.
pub fn animate<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    d: Duration,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    animate_eased(el, id, d, ease, f)
}

/// [`play`] over a bare duration (zero: the end state) and curve.
pub fn animate_eased<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    d: Duration,
    ease: Ease,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    let ms = d.as_millis() as u64;
    let m = Motion {
        ms,
        delay_ms: 0,
        ease,
    };
    play(el, id, m, f)
}

/// [`play`] with a wait of `delay_ms` first (a stagger).
pub fn animate_delayed<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    delay_ms: u64,
    ms: u64,
    ease: Ease,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    play(el, id, Motion { ms, delay_ms, ease }, f)
}
