use super::*;

pub const FAST_MS: u64 = 120;
pub const BASE_MS: u64 = 180;
pub const SLOW_MS: u64 = 260;

pub fn fast() -> Duration {
    dur(FAST_MS)
}
pub fn base() -> Duration {
    dur(BASE_MS)
}

/// Quintic: quick start, soft landing.
pub fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(5)
}

pub const BUMP_MS: u64 = MESSAGE_IN.ms;
pub const WORD_UP_MS: u64 = WORD_UP.ms;
pub const QUEUE_SLIDE_MS: u64 = QUEUE_SLIDE.ms;
pub const CLEAR_FADE_MS: u64 = CLEAR_OUT.ms;
pub const FOLD_MS: u64 = TOOL_FOLD.ms;
pub const UNFOLD_MS: u64 = TOOL_UNFOLD.ms;
pub const DRAWER_OUT_MS: u64 = DRAWER_OUT.ms;
pub const SPLASH_OUT_MS: u64 = SPLASH_OUT.total_ms();

/// `t`: linear time (0..1) of [`SPLASH_OUT_MS`].
pub fn splash_out(t: f32) -> f32 {
    1. - SPLASH_OUT.at(t * SPLASH_OUT_MS as f32)
}

pub fn animate<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    d: Duration,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    animate_eased(el, id, d, ease, f)
}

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
