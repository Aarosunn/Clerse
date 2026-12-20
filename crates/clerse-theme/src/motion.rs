//! Motion tokens: the only durations and easing the UI animates with (gpui's own `Animation`).
//!
//! Kill switch: `CLERSE_NO_MOTION=1` makes every duration 0 (screenshots, tests that compare
//! pixels). With a zero duration nothing is wrapped in an animation at all ([`animate`] applies
//! the end state directly), so a still frame is exactly the resting design.
//!
//! Rules: motion never blocks input (keys act on the target state at once), and it lives in the
//! views, never in the model (an animation must not force a re-derive per frame).

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{Animation, AnimationExt, AnyElement, App, ElementId, IntoElement, Window};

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

/// One breath of a live status pill's dot (owner's preview `pillBreath`).
pub const BREATH_MS: u64 = 1400;
/// One ping of a waiting status pill's ring (owner's preview `pillPing`).
pub const PING_MS: u64 = 1600;

/// 0 → 1 → 0 over one phase, soft at both ends: how far into a breath phase `t` is.
pub fn breath(t: f32) -> f32 {
    (1. - (t * std::f32::consts::TAU).cos()) / 2.
}

/// How long a finished turn's time shows under its reply before it fades (owner's preview
/// `tdur`).
pub const LINGER_MS: u64 = 3400;

/// Opacity of something that shows briefly at progress `t`: in by 10%, there until 70%, gone
/// at the end.
pub fn linger_opacity(t: f32) -> f32 {
    (t / 0.1).min((1. - t) / 0.3).clamp(0., 1.)
}

/// Play `f(element, opacity)` once over [`LINGER_MS`], keyed by `id`: the element appears,
/// stays and fades out. With motion off it just stays (`f(el, 1.0)`).
pub fn linger<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if disabled() {
        return f(el, 1.).into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(LINGER_MS)),
        move |el, t| f(el, linger_opacity(t)),
    )
    .into_any_element()
}

/// Settings > Permissions (menu.css `pmPop`, `.rule.out`): the choice's menu dropping in, and
/// a removed always-allowed tool's row fading (its first [`RULE_FADE_MS`]) and folding shut
/// (from [`RULE_FOLD_AT_MS`] to the end).
pub const CHOICE_MS: u64 = 160;
pub const RULE_OUT_MS: u64 = 400;
pub const RULE_FADE_MS: u64 = 200;
pub const RULE_FOLD_AT_MS: u64 = 100;

/// A removed rule's row at linear time `t` of [`RULE_OUT_MS`]: (opacity, height fraction left).
pub fn rule_out(t: f32) -> (f32, f32) {
    let ms = t.clamp(0., 1.) * RULE_OUT_MS as f32;
    let fold = (ms - RULE_FOLD_AT_MS as f32) / (RULE_OUT_MS - RULE_FOLD_AT_MS) as f32;
    (
        1. - (ms / RULE_FADE_MS as f32).min(1.),
        1. - ease(fold.clamp(0., 1.)),
    )
}

/// The splash: how long the settled mark stays after the launch has played (artifact
/// `wsplash`: done at `END + 0.5` s), then, once it leaves, a beat still opaque (the Home under
/// it draws first) and the fade (`.wsplash` `transition: opacity .35s ease`).
pub const SPLASH_HOLD_MS: u64 = 500;
pub const SPLASH_OUT_DELAY_MS: u64 = 120;
pub const SPLASH_FADE_MS: u64 = 350;
/// The whole leave: the beat, then the fade.
pub const SPLASH_OUT_MS: u64 = SPLASH_OUT_DELAY_MS + SPLASH_FADE_MS;
/// A press or key this long after the splash appears skips it (artifact: listeners armed after
/// 50 ms).
pub const SPLASH_SKIP_AFTER_MS: u64 = 50;

/// The leaving splash's opacity at linear time `t` (0..1) of [`SPLASH_OUT_MS`]: opaque through
/// the beat, then CSS `ease` down to 0.
pub fn splash_out(t: f32) -> f32 {
    let ms = t.clamp(0., 1.) * SPLASH_OUT_MS as f32;
    let fade = (ms - SPLASH_OUT_DELAY_MS as f32) / SPLASH_FADE_MS as f32;
    1. - cubic_bezier((0.25, 0.1, 0.25, 1.), fade.clamp(0., 1.))
}

/// Dot stream (cursor effect on the canvas dots): how long a lit dot takes to fade.
pub const STREAM_LIFE_MS: u64 = 700;

/// Floating pill scrollbar hold before fading out (C38, `artifact/ux.html` `floatBar`: 1100 ms).
pub const SCROLL_FADE_MS: u64 = 1100;

/// First send glides the composer from centre to bottom (M9, artifact `420 ms`).
pub const COMPOSER_GLIDE_MS: u64 = 420;

/// A queued message sliding out when the turn ends (M70, artifact `380 ms`).
pub const QUEUE_SLIDE_MS: u64 = 380;

/// `/clear` motion tokens (M72, artifact `clearSoft`):
/// messages fade & lift 260 ms with 18 ms stagger (capped at 8 items),
/// branch lines retract 700 ms, composer glides 600 ms.
pub const CLEAR_FADE_MS: u64 = 260;
pub const CLEAR_STAGGER_MS: u64 = 18;
pub const CLEAR_STAGGER_MAX: usize = 8;
pub const CLEAR_LINES_MS: u64 = 700;
pub const CLEAR_COMPOSER_MS: u64 = 600;

/// Pure `/clear` animation schedule (M72): item stagger delays, line retract, composer glide.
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
            fade_ms: CLEAR_FADE_MS,
            lines_ms: CLEAR_LINES_MS,
            composer_ms: CLEAR_COMPOSER_MS,
        }
    }

    pub fn out_total_ms(&self) -> u64 {
        let items_end = self
            .item_delays_ms
            .last()
            .copied()
            .unwrap_or(0)
            .saturating_add(self.fade_ms);
        items_end.max(self.lines_ms)
    }
}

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

/// The sidebar's collapse and expand (preview `280ms cubic-bezier(.4,0,.2,1)`).
pub const SIDEBAR_MS: u64 = 280;

pub fn sidebar() -> Duration {
    dur(SIDEBAR_MS)
}

/// Hub and sheet cross-fade (`ux-menu.js`: 170 ms in on `cubic-bezier(.2,0,0,1)`, 140 ms out on
/// CSS `ease-out`).
pub const HUB_FADE_IN_MS: u64 = 170;
pub const HUB_FADE_OUT_MS: u64 = 140;

pub fn hub_fade_in() -> Duration {
    dur(HUB_FADE_IN_MS)
}

pub fn hub_fade_out() -> Duration {
    dur(HUB_FADE_OUT_MS)
}

/// CSS `cubic-bezier(.2, 0, 0, 1)` (Hub / sheet fade-in).
pub fn ease_hub_in(t: f32) -> f32 {
    cubic_bezier((0.2, 0., 0., 1.), t)
}

/// CSS `ease-out` = `cubic-bezier(0, 0, .58, 1)` (Hub / sheet fade-out).
pub fn ease_hub_out(t: f32) -> f32 {
    cubic_bezier((0., 0., 0.58, 1.), t)
}

/// "New collection" inline field slide (`ux-menu.css` `.cm-slide`: 280 ms in, 220 ms out) and
/// Waiting sheet open / collapse (`ux-menu.css` `.wtsheet`: 380 ms open, 520 ms answered collapse)
/// on `cubic-bezier(.32, .72, 0, 1)`.
pub const SLIDE_OPEN_MS: u64 = 280;
pub const SLIDE_CLOSE_MS: u64 = 220;
pub const WAIT_OPEN_MS: u64 = 380;
pub const WAIT_LEAVE_MS: u64 = 520;
pub const WAIT_LEAVE_FADE_MS: u64 = 200;
pub const WAIT_LEAVE_FOLD_AT_MS: u64 = 120;
pub const WAIT_LEAVE_FOLD_MS: u64 = 380;

pub fn slide_open() -> Duration {
    dur(SLIDE_OPEN_MS)
}

pub fn slide_close() -> Duration {
    dur(SLIDE_CLOSE_MS)
}

pub fn wait_open() -> Duration {
    dur(WAIT_OPEN_MS)
}

pub fn wait_leave_dur() -> Duration {
    dur(WAIT_LEAVE_MS)
}

/// CSS `cubic-bezier(.32, .72, 0, 1)` (collection field slide, Waiting row open / collapse).
pub fn ease_slide(t: f32) -> f32 {
    cubic_bezier((0.32, 0.72, 0., 1.), t)
}

/// An answered Waiting row at linear time `t` of [`WAIT_LEAVE_MS`]: `(opacity, height fraction
/// left)`. Fades out over the first [`WAIT_LEAVE_FADE_MS`], collapses over [`WAIT_LEAVE_FOLD_MS`]
/// starting at [`WAIT_LEAVE_FOLD_AT_MS`] (`ux-menu.css` `.wr.out`).
pub fn wait_leave(t: f32) -> (f32, f32) {
    let ms = t.clamp(0., 1.) * WAIT_LEAVE_MS as f32;
    let fold = (ms - WAIT_LEAVE_FOLD_AT_MS as f32) / WAIT_LEAVE_FOLD_MS as f32;
    (
        1. - (ms / WAIT_LEAVE_FADE_MS as f32).min(1.),
        1. - ease_slide(fold.clamp(0., 1.)),
    )
}

/// A section's tiles moving by themselves (UX page `glideTo`): a fold, a drop, a flip, the default
/// layout. Every rect tweens over this, ease-out cubic.
pub const TILE_GLIDE_MS: u64 = 260;
/// A View card that comes back into its Views window fades in (UX page `glideTo`, `ease-out`).
pub const TILE_FADE_MS: u64 = 200;
/// Sections pushed out of each other's way glide there (UX page `relax`, ease-out cubic).
pub const RELAX_MS: u64 = 300;
/// A chat picked up by its head lifts a touch (UX page `.cwin.lifted`, `.16s`) and eases back
/// down when let go (`.cwin.dropped`, `.22s`), both on `cubic-bezier(.2, .8, .3, 1)`, scaled
/// about 30% across and 10% down.
pub const LIFT_MS: u64 = 160;
pub const DROP_MS: u64 = 220;
pub const LIFT_SCALE: f32 = 1.012;
pub const LIFT_ORIGIN: (f32, f32) = (0.3, 0.1);

/// Ease-out cubic, `1 - (1 - t)^3` (the section glide and the relax push).
pub fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// CSS `cubic-bezier(.2, .8, .3, 1)` (a chat's lift and drop).
pub fn ease_lift(t: f32) -> f32 {
    cubic_bezier((0.2, 0.8, 0.3, 1.), t)
}

/// CSS `cubic-bezier(.4, 0, .2, 1)` (the standard in-out curve): eased progress for time `t`.
pub fn ease_in_out(t: f32) -> f32 {
    cubic_bezier((0.4, 0., 0.2, 1.), t)
}

/// CSS `cubic-bezier(.3, 1.5, .5, 1)`: runs past 1 and settles back (the rail logo's turn, index.html
/// `logoTurn`).
pub fn ease_overshoot(t: f32) -> f32 {
    cubic_bezier((0.3, 1.5, 0.5, 1.), t)
}

/// The rail's Add drawer extending from the rail (UX `rlExt`: 280 ms in on
/// `cubic-bezier(.2, .9, .25, 1)`, 180 ms back in on `ease-in`).
pub const DRAWER_IN_MS: u64 = 280;
pub const DRAWER_OUT_MS: u64 = 180;

/// CSS `cubic-bezier(.2, .9, .25, 1)` (the Add drawer coming out).
pub fn ease_drawer_in(t: f32) -> f32 {
    cubic_bezier((0.2, 0.9, 0.25, 1.), t)
}

/// CSS `ease-in` = `cubic-bezier(.42, 0, 1, 1)` (the Add drawer going back).
pub fn ease_drawer_out(t: f32) -> f32 {
    cubic_bezier((0.42, 0., 1., 1.), t)
}

/// CSS `ease` = `cubic-bezier(.25, .1, .25, 1)` (a chevron turning, a backdrop dimming).
pub fn ease_css(t: f32) -> f32 {
    cubic_bezier((0.25, 0.1, 0.25, 1.), t)
}

/// No easing (CSS `linear`).
pub fn linear(t: f32) -> f32 {
    t.clamp(0., 1.)
}

/// A number on its way from one value to another (a CSS `transition`): retargeting starts from
/// where it is now, so a change of mind never jumps. Times are on [`now_ms`]'s clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    at_ms: f64,
}

impl Tween {
    /// At rest on `v`.
    pub fn new(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            at_ms: f64::NEG_INFINITY,
        }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Head for `to` from wherever the value is at `now`; the same target changes nothing.
    pub fn retarget(&mut self, to: f32, now: f64, ms: u64, ease: fn(f32) -> f32) {
        if to != self.to {
            *self = Self {
                from: self.value(now, ms, ease),
                to,
                at_ms: now,
            };
        }
    }

    pub fn value(&self, now: f64, ms: u64, ease: fn(f32) -> f32) -> f32 {
        if !self.running(now, ms) {
            return self.to;
        }
        let t = ((now - self.at_ms) / ms as f64) as f32;
        self.from + (self.to - self.from) * ease(t)
    }

    pub fn running(&self, now: f64, ms: u64) -> bool {
        self.from != self.to && now - self.at_ms < ms as f64
    }
}

/// Milliseconds on a clock that only moves forward, for [`Tween`] timestamps.
pub fn now_ms() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

/// The value of a CSS-like `transition` of `target`, kept in the window under `id`: the first
/// sighting is at rest, a later change of `target` glides there over `ms`. Asks for frames
/// while it moves. With motion off it is `target`. Call while rendering.
pub fn tween(
    id: impl Into<ElementId>,
    target: f32,
    ms: u64,
    ease: fn(f32) -> f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    if disabled() {
        return target;
    }
    let state = window.use_keyed_state(id.into(), cx, |_, _| Tween::new(target));
    let now = now_ms();
    let (value, running) = state.update(cx, |t, _| {
        t.retarget(target, now, ms, ease);
        (t.value(now, ms, ease), t.running(now, ms))
    });
    if running {
        window.request_animation_frame();
    }
    value
}

/// The `?` keys sheet (`ux-menu.css` `cmKeysFade` / `cmKeysUp`): the dim fades in on CSS `ease`
/// while the panel rises [`KEYS_RISE`] on [`ease_slide`] and fades in.
pub const KEYS_DIM_MS: u64 = 200;
pub const KEYS_PANEL_MS: u64 = 320;
pub const KEYS_RISE: f32 = 16.;

/// The Waiting sheet popping in (`wtPop`, on [`ease_slide`]): up [`WAIT_POP_RISE`] from
/// [`WAIT_POP_SCALE`], fading in.
pub const WAIT_POP_MS: u64 = 260;
pub const WAIT_POP_RISE: f32 = 8.;
pub const WAIT_POP_SCALE: f32 = 0.985;

/// The Hub logo turning into place on entering (`cmTurn`, on [`ease_overshoot`]).
pub const HUB_TURN_MS: u64 = 420;

/// The icon sidebar's bulge (`.cm-ext`): out on [`ease_drawer_in`], back on [`ease_drawer_out`],
/// gliding to another row on [`ease_drawer_in`] while its label cross-fades; the row's icon
/// grows with it.
pub const BULGE_OPEN_MS: u64 = 240;
pub const BULGE_CLOSE_MS: u64 = 180;
pub const BULGE_GLIDE_MS: u64 = 220;
pub const BULGE_LABEL_MS: u64 = 160;
pub const BULGE_ICON_MS: u64 = 220;

/// The expanding sidebar's labels (`lblIn`): hidden for the first 130 ms, then in over 130.
pub const LABEL_IN_DELAY_MS: u64 = 130;
pub const LABEL_IN_MS: u64 = 130;

/// The labels' opacity `ms` after an expand started.
pub fn label_in(ms: f32) -> f32 {
    ((ms - LABEL_IN_DELAY_MS as f32) / LABEL_IN_MS as f32).clamp(0., 1.)
}

/// A collection's count that just grew (`cmBump`): swells and tints by 40%, then back.
pub const COUNT_BUMP_MS: u64 = 500;
pub const COUNT_BUMP_SCALE: f32 = 1.5;

/// How far (0..1) into its swell a bumped count is at linear time `t`: CSS applies the curve to
/// each keyframe segment.
pub fn count_bump(t: f32) -> f32 {
    if t < 0.4 {
        ease_slide(t / 0.4)
    } else {
        1. - ease_slide((t - 0.4) / 0.6)
    }
}

/// Settings > Usage fold (`.cm-ufold`): height and chevron, and the faster fade.
pub const FOLD_MS: u64 = 260;
pub const FOLD_FADE_MS: u64 = 200;
pub const CHEVRON_MS: u64 = 200;

/// The cost chart's tooltip glide and bar dimming (`.cs-tip`, `.cs-col`).
pub const COST_TIP_MS: u64 = 120;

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
    let t = t.clamp(0., 1.);
    // Solve x(s) = t by bisection (x is monotonic for these control points), then read y(s).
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

/// Play `f(element, eased 0..1)` once over `d`, keyed by `id` (a new id restarts it). With `d`
/// zero the element is drawn at its end state (`f(el, 1.0)`) and nothing animates.
pub fn animate<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    d: Duration,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    animate_eased(el, id, d, ease, f)
}

/// [`animate`] with another easing curve.
pub fn animate_eased<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    d: Duration,
    easing: fn(f32) -> f32,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if d.is_zero() {
        return f(el, 1.).into_any_element();
    }
    el.with_animation(id, Animation::new(d).with_easing(easing), f)
        .into_any_element()
}

/// Repeat `f(element, phase)` for as long as the element is drawn: the phase runs 0..1 every
/// `period_ms`, linearly (shape it in `f`, e.g. with [`breath`]). Keyed by `id`. With motion
/// off nothing animates: the element is drawn at phase 0, which must be its rest state.
///
/// While one of these is on screen the window repaints every frame (gpui has no cheaper
/// repeat), so use it only for states that should catch the eye; it never re-derives a scene.
pub fn pulse<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    period_ms: u64,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if disabled() {
        return f(el, 0.).into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(period_ms)).repeat(),
        f,
    )
    .into_any_element()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// C28 (artifact `wsplash`): the leaving splash stays opaque 120 ms, then fades over 350 ms
    /// with CSS `ease` (fast early: past halfway at a third of the fade).
    #[test]
    fn the_splash_waits_a_beat_then_eases_out() {
        let at = |ms: f32| splash_out(ms / SPLASH_OUT_MS as f32);
        assert_eq!((at(0.), at(120.)), (1., 1.));
        assert!(at(120. + 350. / 3.) < 0.5);
        assert!(at(400.) > 0. && at(400.) < at(300.));
        assert_eq!(at(470.), 0.);
    }

    #[test]
    fn the_sidebar_curve_starts_at_0_ends_at_1_and_only_climbs() {
        assert!(ease_in_out(0.).abs() < 1e-3 && (ease_in_out(1.) - 1.).abs() < 1e-3);
        // cubic-bezier(.4,0,.2,1) at t=.5 is about .8 (CSS reference value).
        assert!(
            (ease_in_out(0.5) - 0.8).abs() < 0.03,
            "{}",
            ease_in_out(0.5)
        );
        let mut last = 0.;
        for i in 0..=20 {
            let y = ease_in_out(i as f32 / 20.);
            assert!(y >= last - 1e-4);
            last = y;
        }
    }

    #[test]
    fn the_logo_turn_curve_overshoots_and_lands_on_one() {
        assert!(ease_overshoot(0.).abs() < 1e-3 && (ease_overshoot(1.) - 1.).abs() < 1e-3);
        let top = (0..=100)
            .map(|i| ease_overshoot(i as f32 / 100.))
            .fold(0., f32::max);
        assert!(top > 1.05, "{top}");
    }

    #[test]
    fn a_lingering_thing_comes_in_stays_and_goes() {
        assert_eq!(linger_opacity(0.), 0.);
        assert_eq!(linger_opacity(0.1), 1.);
        assert_eq!(linger_opacity(0.5), 1.);
        assert!((linger_opacity(0.7) - 1.).abs() < 1e-5);
        assert!((linger_opacity(0.85) - 0.5).abs() < 1e-5);
        assert_eq!(linger_opacity(1.), 0.);
    }

    #[test]
    fn a_breath_starts_and_ends_at_rest() {
        assert_eq!(breath(0.), 0.);
        assert!((breath(0.5) - 1.).abs() < 1e-6);
        assert!(breath(1.).abs() < 1e-6);
        assert!(breath(0.25) > 0.4 && breath(0.25) < 0.6);
    }

    #[test]
    fn a_tween_rests_until_retargeted_and_turns_from_where_it_is() {
        let mut t = Tween::new(2.);
        assert_eq!(t.value(0., 100, linear), 2.);
        assert!(!t.running(0., 100));
        t.retarget(4., 1000., 100, linear);
        assert_eq!(t.value(1050., 100, linear), 3.);
        assert!(t.running(1050., 100));
        // A change of mind starts from here, and the same target does not restart it.
        t.retarget(0., 1050., 100, linear);
        t.retarget(0., 1090., 100, linear);
        assert_eq!(t.value(1100., 100, linear), 1.5);
        assert_eq!(t.value(1150., 100, linear), 0.);
        assert!(!t.running(1150., 100));
    }

    #[test]
    fn css_ease_and_linear_run_zero_to_one() {
        assert!(ease_css(0.) == 0. && ease_css(1.) == 1.);
        assert!((ease_css(0.5) - 0.8).abs() < 0.03, "{}", ease_css(0.5));
        assert_eq!((linear(0.25), linear(2.)), (0.25, 1.));
    }

    #[test]
    fn an_expanding_label_waits_130_ms_then_fades_in() {
        assert_eq!((label_in(0.), label_in(130.)), (0., 0.));
        assert_eq!(label_in(195.), 0.5);
        assert_eq!(label_in(260.), 1.);
    }

    #[test]
    fn a_count_bump_peaks_at_40_percent_and_rests_at_both_ends() {
        assert_eq!(count_bump(0.), 0.);
        assert!((count_bump(0.4) - 1.).abs() < 1e-3);
        assert!(count_bump(1.).abs() < 1e-3);
        assert!(count_bump(0.2) > 0.5 && count_bump(0.7) < 0.5);
    }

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

    /// menu.css `.rule.out`: opacity .2s; height .3s after a .1s delay.
    #[test]
    fn a_removed_rule_fades_in_its_first_half_and_folds_from_its_first_quarter() {
        assert_eq!(rule_out(0.), (1., 1.));
        let (o, h) = rule_out(0.25);
        assert!((o - 0.5).abs() < 1e-6 && h == 1., "{o} {h}");
        let (o, h) = rule_out(0.5);
        assert!(o == 0. && h > 0. && h < 1., "{o} {h}");
        assert_eq!(rule_out(1.), (0., 0.));
    }

    #[test]
    fn clear_schedule_matches_ux_timings_and_reduced_motion() {
        let s = ClearSchedule::new(10, false);
        assert_eq!(s.fade_ms, 260);
        assert_eq!(s.lines_ms, 700);
        assert_eq!(s.composer_ms, 600);
        assert_eq!(s.item_delays_ms[0], 0);
        assert_eq!(s.item_delays_ms[1], 18);
        assert_eq!(s.item_delays_ms[8], 144);
        assert_eq!(s.item_delays_ms[9], 144, "stagger caps at 8 items");
        assert_eq!(s.out_total_ms(), 700);

        let r = ClearSchedule::new(5, true);
        assert_eq!(r.fade_ms, 0);
        assert_eq!(r.lines_ms, 0);
        assert_eq!(r.composer_ms, 0);
        assert!(r.item_delays_ms.iter().all(|&d| d == 0));
    }

    #[test]
    fn hub_cross_fade_curves_and_durations_match_ux_menu() {
        assert_eq!((HUB_FADE_IN_MS, HUB_FADE_OUT_MS), (170, 140));
        for f in [ease_hub_in, ease_hub_out, ease_slide] {
            assert!(f(0.).abs() < 1e-3 && (f(1.) - 1.).abs() < 1e-3);
            assert!(f(0.5) > 0.5 && f(0.5) < 1., "{}", f(0.5));
        }
    }

    /// ux-menu.css `.wr.out`: opacity fades over 200 ms; height collapses over 380 ms after a
    /// 120 ms delay, total 520 ms.
    #[test]
    fn answered_waiting_row_fades_then_collapses_over_520_ms() {
        assert_eq!(WAIT_LEAVE_MS, 520);
        assert_eq!(wait_leave(0.), (1., 1.));
        let (o, h) = wait_leave(100. / WAIT_LEAVE_MS as f32);
        assert!((o - 0.5).abs() < 1e-5 && (h - 1.).abs() < 1e-5, "{o} {h}");
        let (o, h) = wait_leave(200. / WAIT_LEAVE_MS as f32);
        assert!(o.abs() < 1e-5 && h > 0. && h < 1., "{o} {h}");
        assert_eq!(wait_leave(1.), (0., 0.));
    }
}
