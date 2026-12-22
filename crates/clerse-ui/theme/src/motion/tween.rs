//! A value on its way somewhere that can change its mind: a CSS `transition` for state that
//! outlives its element. Pure (time comes from the caller), `Copy`, and nothing is allocated.

use super::{Ease, Motion, disabled, ease_css};
use gpui::{Hsla, Rgba};
use std::time::Duration;

/// What a [`Tween`] can carry.
pub trait Mix: Copy + PartialEq {
    /// `self` at `e` 0, `to` at `e` 1; a spring's `e` runs past 1.
    fn mix(self, to: Self, e: f32) -> Self;
}

impl Mix for f32 {
    fn mix(self, to: Self, e: f32) -> Self {
        self + (to - self) * e
    }
}

/// A position, a size, a rect (`[x, y, w, h]`).
impl<const N: usize> Mix for [f32; N] {
    fn mix(self, to: Self, e: f32) -> Self {
        std::array::from_fn(|i| self[i].mix(to[i], e))
    }
}

/// As CSS mixes colours: in sRGB with the alpha multiplied in, so a colour that comes out of
/// `transparent` does not pass through grey.
impl Mix for Rgba {
    fn mix(self, to: Self, e: f32) -> Self {
        let a = self.a.mix(to.a, e).clamp(0., 1.);
        if a == 0. {
            return Rgba { a, ..to };
        }
        let ch = |x: f32, y: f32| ((x * self.a).mix(y * to.a, e) / a).clamp(0., 1.);
        Rgba {
            r: ch(self.r, to.r),
            g: ch(self.g, to.g),
            b: ch(self.b, to.b),
            a,
        }
    }
}

impl Mix for Hsla {
    fn mix(self, to: Self, e: f32) -> Self {
        Rgba::from(self).mix(Rgba::from(to), e).into()
    }
}

/// The owner asks for a frame while [`Tween::running`], and for none after: nothing redraws at
/// rest.
#[derive(Clone, Copy, Debug)]
pub struct Tween<T = f32> {
    from: T,
    to: T,
    /// Where turning back would go, and how much of a full run this one is: a transition
    /// turned round half way takes half the time back (CSS Transitions, "reversing").
    back: T,
    share: f32,
    start_ms: f64,
    ms: f64,
    ease: Ease,
}

impl<T: Mix> Tween<T> {
    /// At rest at `value`.
    pub fn at_rest(value: T) -> Self {
        Tween {
            from: value,
            to: value,
            back: value,
            share: 1.,
            start_ms: 0.,
            ms: 0.,
            ease: ease_css,
        }
    }

    /// Head for `to` as `m` says, from wherever it is at `now_ms`; with motion off it is there.
    /// The same target again changes nothing, so it can be called every frame.
    pub fn go(&mut self, to: T, now_ms: f64, m: Motion) {
        if disabled() {
            *self = Self::at_rest(to);
        } else {
            self.retarget(to, now_ms, m);
        }
    }

    /// [`Tween::go`] over a bare duration and curve, whatever the motion setting says.
    pub fn head_for(&mut self, to: T, now_ms: f64, d: Duration, ease: Ease) {
        let ms = d.as_millis() as u64;
        self.retarget(
            to,
            now_ms,
            Motion {
                ms,
                delay_ms: 0,
                ease,
            },
        );
    }

    fn retarget(&mut self, to: T, now_ms: f64, m: Motion) {
        if to == self.to {
            return;
        }
        let here = self.value(now_ms);
        let (back, share) = if self.running(now_ms) && to == self.back {
            let done = (self.ease)(self.time(now_ms)) * self.share + 1. - self.share;
            (self.to, done.abs().min(1.))
        } else {
            (here, 1.)
        };
        *self = Tween {
            from: here,
            to,
            back,
            share,
            start_ms: now_ms + m.delay_ms as f64,
            ms: m.ms as f64 * share as f64,
            ease: m.ease,
        };
    }

    pub fn target(&self) -> T {
        self.to
    }

    fn time(&self, now_ms: f64) -> f32 {
        ((now_ms - self.start_ms) / self.ms).clamp(0., 1.) as f32
    }

    pub fn value(&self, now_ms: f64) -> T {
        if self.running(now_ms) {
            self.from.mix(self.to, (self.ease)(self.time(now_ms)))
        } else {
            self.to
        }
    }

    /// Still waiting or moving. False from the moment it stands on its target.
    pub fn running(&self, now_ms: f64) -> bool {
        self.ms > 0. && now_ms < self.start_ms + self.ms
    }
}
