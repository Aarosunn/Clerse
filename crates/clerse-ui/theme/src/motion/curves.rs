//! A curve is a plain `fn(f32) -> f32` from time (0..1) to progress.

pub type Ease = fn(f32) -> f32;

/// The CSS `cubic-bezier(x1, y1, x2, y2)`.
fn cubic_bezier((x1, y1, x2, y2): (f32, f32, f32, f32), t: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let b = |a: f32, b: f32, s: f32| {
        3. * a * (1. - s).powi(2) * s + 3. * b * (1. - s) * s * s + s.powi(3)
    };
    let (mut lo, mut hi) = (0_f32, 1_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.;
        if b(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    b(y1, y2, (lo + hi) / 2.)
}

macro_rules! beziers {
    ($($(#[$doc:meta])* $name:ident($x1:literal, $y1:literal, $x2:literal, $y2:literal);)+) => {
        $($(#[$doc])* pub fn $name(t: f32) -> f32 {
            cubic_bezier(($x1, $y1, $x2, $y2), t)
        })+
    };
}

beziers! {
    /// CSS `ease`, and any `transition` that names no curve.
    ease_css(0.25, 0.1, 0.25, 1.);
    ease_in(0.42, 0., 1., 1.);
    ease_out(0., 0., 0.58, 1.);
    ease_soft(0.42, 0., 0.58, 1.);
    ease_lift(0.2, 0.8, 0.3, 1.);
    ease_land(0.2, 0.8, 0.25, 1.);
    ease_drawer(0.2, 0.9, 0.25, 1.);
    ease_unroll(0.16, 1., 0.3, 1.);
    ease_bump(0.22, 0.7, 0.3, 1.);
    ease_in_out(0.4, 0., 0.2, 1.);
    ease_slide(0.32, 0.72, 0., 1.);
    ease_quick(0.2, 0., 0., 1.);
    ease_look(0.5, 0.1, 0.5, 0.9);
    ease_float(0.37, 0., 0.63, 1.);
    /// Runs a little past 1 and settles.
    ease_spring(0.2, 0.9, 0.3, 1.2);
    /// Runs well past 1 and settles.
    ease_overshoot(0.3, 1.5, 0.5, 1.);
}

pub fn linear(t: f32) -> f32 {
    t.clamp(0., 1.)
}

pub fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

pub fn ease_glide(t: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * t.clamp(0., 1.)).cos()
}
