//! The artifact's curves. A curve is a plain `fn(f32) -> f32` from time (0..1) to progress.

/// How far along a motion is at time `t` (0..1).
pub type Ease = fn(f32) -> f32;

/// The CSS `cubic-bezier(x1, y1, x2, y2)` curve at time `t` (0..1).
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
    // Solve x(s) = t by bisection (x only climbs for these control points), then read y(s).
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
    /// CSS `ease-in`: what closes.
    ease_in(0.42, 0., 1., 1.);
    /// CSS `ease-out`.
    ease_out(0., 0., 0.58, 1.);
    /// CSS `ease-in-out`: the breathing dots and borders.
    ease_soft(0.42, 0., 0.58, 1.);
    /// The page's main curve: windows, tabs, popups, pills.
    ease_lift(0.2, 0.8, 0.3, 1.);
    /// The landing box, and a window flying into its place or its symbol.
    ease_land(0.2, 0.8, 0.25, 1.);
    /// What comes out of the rail or the sidebar.
    ease_drawer(0.2, 0.9, 0.25, 1.);
    /// Menus, the context panel and its lists unrolling.
    ease_unroll(0.16, 1., 0.3, 1.);
    /// Messages and the first words of a reply.
    ease_bump(0.22, 0.7, 0.3, 1.);
    /// `/clear`, a tool line folding, the sidebar.
    ease_in_out(0.4, 0., 0.2, 1.);
    /// The Hub's and Waiting's slides and folds.
    ease_slide(0.32, 0.72, 0., 1.);
    /// The Hub's quick cross-fade and small menus.
    ease_quick(0.2, 0., 0., 1.);
    /// The turning eye (btw loader, a working agent).
    ease_look(0.5, 0.1, 0.5, 0.9);
    /// The idle mark's hover, tilt and drift.
    ease_float(0.37, 0., 0.63, 1.);
    /// The fan's buttons: runs a little past 1 and settles.
    ease_spring(0.2, 0.9, 0.3, 1.2);
    /// The logo's turn: runs well past 1 and settles.
    ease_overshoot(0.3, 1.5, 0.5, 1.);
}

/// No easing (CSS `linear`).
pub fn linear(t: f32) -> f32 {
    t.clamp(0., 1.)
}

/// `1 - (1 - t)^3`: the page's scripted glides (tiles, pushes, most camera moves).
pub fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// `0.5 - 0.5 cos(pi t)` (the page's `glide`): slow start, slow stop, for zoom and fit.
pub fn ease_glide(t: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * t.clamp(0., 1.)).cos()
}
