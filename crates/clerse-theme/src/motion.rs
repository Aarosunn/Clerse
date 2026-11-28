//! Motion tokens: the only durations and easing the UI animates with (gpui's own `Animation`).
//!
//! Kill switch: `CLERSE_NO_MOTION=1` makes every duration 0 (screenshots, tests that compare
//! pixels). With a zero duration nothing is wrapped in an animation at all ([`animate`] applies
//! the end state directly), so a still frame is exactly the resting design.
//!
//! Rules: motion never blocks input (keys act on the target state at once), and it lives in the
//! views, never in the model (an animation must not force a re-derive per frame).

use std::sync::OnceLock;
use std::time::Duration;

use gpui::{Animation, AnimationExt, AnyElement, ElementId, IntoElement};

/// Small things appearing: popovers, hover-level swaps, cross-fades.
pub const FAST_MS: u64 = 120;
/// Windows appearing or unfolding, short camera moves.
pub const BASE_MS: u64 = 180;
/// Long camera moves (fit on open, Tidy).
pub const SLOW_MS: u64 = 260;
/// How far a popover rises while it fades in (design px).
pub const RISE: f32 = 4.;

/// A message arriving in an open window (owner's preview, after Claude's web app).
pub const BUMP_MS: u64 = 340;
/// How far (design px) a sent message rises into place.
pub const BUMP_RISE: f32 = 14.;

/// A sent message at eased progress `t`: (offset down in design px, opacity). It rises from
/// BUMP_RISE, just overshoots (about 1 px up) and lands; it is opaque by 60%.
pub fn bump(t: f32) -> (f32, f32) {
    let t = t.clamp(0., 1.);
    ((1. - t) * (BUMP_RISE - 24. * t), (t / 0.6).min(1.))
}

/// The splash fading out once the launch has played and the daemon answers.
pub const SPLASH_OUT_MS: u64 = SLOW_MS;

/// `CLERSE_NO_MOTION=1` (read once).
pub fn disabled() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    *OFF.get_or_init(|| std::env::var("CLERSE_NO_MOTION").is_ok_and(|v| v == "1"))
}

/// `ms` as a duration, or zero when motion is off.
pub fn dur(ms: u64) -> Duration {
    if disabled() {
        Duration::ZERO
    } else {
        Duration::from_millis(ms)
    }
}

pub fn fast() -> Duration {
    dur(FAST_MS)
}
pub fn base() -> Duration {
    dur(BASE_MS)
}
pub fn slow() -> Duration {
    dur(SLOW_MS)
}

/// The one standard ease-out (quintic: quick start, soft landing).
pub fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(5)
}

/// Play `f(element, eased 0..1)` once over `d`, keyed by `id` (a new id restarts it). With `d`
/// zero the element is drawn at its end state (`f(el, 1.0)`) and nothing animates.
pub fn animate<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    d: Duration,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if d.is_zero() {
        return f(el, 1.).into_any_element();
    }
    el.with_animation(id, Animation::new(d).with_easing(ease), f)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bump_rises_overshoots_a_little_and_lands() {
        assert_eq!(bump(0.), (BUMP_RISE, 0.));
        assert_eq!(bump(1.), (0., 1.));
        let lowest = (0..=100)
            .map(|i| bump(i as f32 / 100.).0)
            .fold(f32::MAX, f32::min);
        assert!((-1.5..-0.5).contains(&lowest), "{lowest}");
    }

    #[test]
    fn ease_runs_zero_to_one_and_lands_softly() {
        assert_eq!(ease(0.), 0.);
        assert_eq!(ease(1.), 1.);
        assert!(ease(0.5) > 0.9, "ease-out: most of the way by the middle");
        assert!(ease(2.) == 1. && ease(-1.) == 0.);
    }
}
