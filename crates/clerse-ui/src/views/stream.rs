//! Dot stream, the canvas's cursor effect (the owner's preview): grid dots behind a nozzle that
//! eases after the pointer swell and turn brick, then shrink back and fade. Fast strokes are
//! wider, an old tail breaks into droplets, a click on bare canvas splashes.
//!
//! Pure (no gpui): which dots are lit, how strongly, how old. The view feeds it the pointer
//! (`aim` / `leave` / `splash`), calls `step` once per frame for as long as it returns true, and
//! paints `lit`. Positions are in grid space: world px measured from a grid dot, so cell (i, j)
//! is the dot at (i, j) * DOT_GRID and the same dots light at any zoom. Time is in seconds.

use std::collections::HashMap;

use clerse_theme::motion::STREAM_LIFE_MS;
use clerse_theme::tokens::DOT_GRID as G;

/// Seconds a lit dot takes to fade.
const LIFE: f64 = STREAM_LIFE_MS as f64 / 1e3;
/// The nozzle closes this share of its gap to the pointer every 1/60 s.
const EASE: f32 = 0.16;
/// Stroke radius in grid steps: a slow stroke, and what a fast one (`FAST` px/s and up) adds.
const RADIUS: f32 = 2.3;
const RADIUS_FAST: f32 = 1.9;
const FAST: f32 = 1400.;
/// A pointer silent for this long counts as gone (gpui sends no leave event): the nozzle starts
/// again under it instead of drawing a stroke from where it was.
const GAP: f64 = 0.25;

#[derive(Debug, Clone, Copy)]
struct Cell {
    born: f64,
    /// 1 on the stroke's centre line, down to 0 at its sides.
    strength: f32,
    /// 0..1, fixed per cell; low ones go out early, which breaks an old tail into droplets.
    seed: f32,
}

/// One lit dot to paint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lit {
    pub i: i32,
    pub j: i32,
    /// 1 = a fresh dot on the centre line; falls to 0 with age and towards the stroke's sides.
    pub glow: f32,
    /// 0 = fresh, 1 = gone.
    pub age: f32,
}

#[derive(Debug, Default)]
pub struct Stream {
    cells: HashMap<(i32, i32), Cell>,
    /// Where the pointer is; None while it is off the bare canvas.
    target: Option<(f32, f32)>,
    aimed: f64,
    nozzle: (f32, f32),
    stepped: f64,
    /// Cells made so far: varies their seeds, so the same dots do not always go out first.
    made: u32,
}

impl Stream {
    /// The pointer moved to `at` on bare canvas.
    pub fn aim(&mut self, at: (f32, f32), now: f64) {
        if self.target.is_none() || now - self.aimed > GAP {
            self.nozzle = at;
        }
        self.target = Some(at);
        self.aimed = now;
    }

    /// The pointer went over a window or off the canvas: nothing new lights, lit dots fade out.
    pub fn leave(&mut self) {
        self.target = None;
    }

    /// A click on bare canvas: a disc of dots and a few droplets around it.
    pub fn splash(&mut self, at: (f32, f32), now: f64) {
        self.stamp(at, G * 2.8, now);
        let salt = self.made;
        for q in 0..8 {
            let angle = noise(q, 0, salt) * std::f32::consts::TAU;
            let d = G * (3. + 1.5 * noise(q, 1, salt));
            let drop = (at.0 + angle.cos() * d, at.1 + angle.sin() * d);
            self.stamp(drop, G * 0.9, now - 0.15 * noise(q, 2, salt) as f64);
        }
    }

    /// Advance to `now`: the nozzle eases after the pointer and lights the dots along the way;
    /// dead dots are dropped. Returns whether another frame is needed (a dot is still lit or the
    /// nozzle has not caught up), so nothing runs at rest.
    pub fn step(&mut self, now: f64) -> bool {
        let dt = (now - self.stepped).clamp(0., 0.05) as f32;
        self.stepped = now;
        let mut chasing = false;
        if let Some(t) = self.target {
            let from = self.nozzle;
            // Per-second easing, so the lag is the same at any frame rate.
            let k = 1. - (1. - EASE).powf(dt * 60.);
            let to = (from.0 + (t.0 - from.0) * k, from.1 + (t.1 - from.1) * k);
            self.nozzle = to;
            let dist = (to.0 - from.0).hypot(to.1 - from.1);
            if dist > 0.5 {
                let speed = dist / dt.max(1. / 240.);
                let rad = G * (RADIUS + RADIUS_FAST * (speed / FAST).min(1.));
                let n = (dist / (G / 3.)).ceil() as usize;
                for q in 1..=n {
                    let f = q as f32 / n as f32;
                    let at = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
                    self.stamp(at, rad, now);
                }
            }
            chasing = (t.0 - to.0).abs() + (t.1 - to.1).abs() > 0.3;
        }
        self.cells.retain(|_, c| now - c.born < LIFE);
        chasing || !self.cells.is_empty()
    }

    /// The dots to paint at `now`.
    pub fn lit(&self, now: f64) -> Vec<Lit> {
        self.cells
            .iter()
            .filter_map(|(&(i, j), c)| {
                let age = ((now - c.born) / LIFE) as f32;
                if age >= 1. || c.seed < age * 0.75 - 0.1 {
                    return None;
                }
                let glow = (1. - age).powf(1.4) * c.strength;
                // Under 1% is invisible: not worth a quad.
                (glow > 0.01).then_some(Lit { i, j, glow, age })
            })
            .collect()
    }

    /// Light the dots within `rad` of `at`: full strength at the centre, nothing at the rim.
    fn stamp(&mut self, at: (f32, f32), rad: f32, now: f64) {
        let r = (rad / G).ceil() as i32;
        let (ci, cj) = ((at.0 / G).round() as i32, (at.1 / G).round() as i32);
        for i in ci - r..=ci + r {
            for j in cj - r..=cj + r {
                let d = (i as f32 * G - at.0).hypot(j as f32 * G - at.1);
                if d > rad {
                    continue;
                }
                let strength = (1. - d / rad).powf(0.9);
                match self.cells.get_mut(&(i, j)) {
                    // A lit dot starts over only for something stronger than what is left of it.
                    Some(c) => {
                        let left = (1. - ((now - c.born) / LIFE) as f32).max(0.);
                        if strength >= c.strength * left {
                            (c.born, c.strength) = (now, strength);
                        }
                    }
                    None => {
                        self.made = self.made.wrapping_add(1);
                        let seed = noise(i, j, self.made);
                        let cell = Cell {
                            born: now,
                            strength,
                            seed,
                        };
                        self.cells.insert((i, j), cell);
                    }
                }
            }
        }
    }
}

/// A repeatable stand-in for a random number in 0..1 (an integer hash; no `rand` dependency,
/// and tests stay deterministic).
fn noise(a: i32, b: i32, salt: u32) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1)
        ^ (b as u32).wrapping_mul(0x85EB_CA77)
        ^ salt.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1. / 60.;

    /// The pointer jumps from (0, 0) to `to` and rests there; frames run until `until`.
    fn stroke(to: (f32, f32), until: f64) -> Stream {
        let mut s = Stream::default();
        s.aim((0., 0.), 0.);
        s.step(0.);
        s.aim(to, FRAME);
        let mut now = FRAME;
        while now < until {
            s.step(now);
            now += FRAME;
        }
        s
    }

    fn glow(s: &Stream, now: f64, i: i32, j: i32) -> f32 {
        let lit = s.lit(now);
        lit.iter()
            .find(|c| (c.i, c.j) == (i, j))
            .map_or(0., |c| c.glow)
    }

    #[test]
    fn nothing_is_lit_and_no_frame_is_asked_for_at_rest() {
        let mut s = Stream::default();
        assert!(!s.step(1.));
        assert!(s.lit(1.).is_empty());
        // A pointer that only arrived has nothing behind it yet.
        s.aim((50., 50.), 1.);
        assert!(!s.step(1.1));
        assert!(s.lit(1.1).is_empty());
    }

    #[test]
    fn a_stroke_lights_the_dots_along_it_strongest_on_its_centre_line() {
        // Along y = 0 from x = 0 to 240 (dot columns 0..=10).
        let s = stroke((240., 0.), 0.15);
        let g = |i, j| glow(&s, 0.15, i, j);
        assert!(g(5, 0) > 0.5, "the centre line is lit: {}", g(5, 0));
        assert!(g(5, 0) > g(5, 1) && g(5, 1) > g(5, 2), "the sides fade");
        assert_eq!(g(5, 1), g(5, -1), "evenly on both sides");
        // Beyond the widest stroke (2.3 + 1.9 grid steps) nothing lights; nor far behind it.
        assert_eq!(g(5, 5), 0.);
        assert_eq!(g(-5, 0), 0.);
        // The trail: dots near the start were lit first, so they are further into their fade.
        assert!(s.cells[&(1, 0)].born < s.cells[&(8, 0)].born);
    }

    #[test]
    fn a_fast_stroke_is_wider_than_a_slow_one() {
        // Slow: the pointer creeps 2 px per frame. Fast: it jumps 600 px.
        let mut slow = Stream::default();
        slow.aim((0., 0.), 0.);
        let mut now = 0.;
        for n in 0..120 {
            slow.aim((n as f32 * 2., 0.), now);
            slow.step(now);
            now += FRAME;
        }
        let width = |s: &Stream, now: f64, i: i32| s.lit(now).iter().filter(|c| c.i == i).count();
        let fast = stroke((600., 0.), 0.2);
        // A column each stroke passed a moment ago.
        assert!(width(&slow, now, 9) > 0);
        assert!(width(&fast, 0.2, 12) > width(&slow, now, 9));
    }

    #[test]
    fn lit_dots_fade_out_and_the_frames_stop() {
        let mut s = stroke((240., 0.), 0.3);
        let (early, later) = (glow(&s, 0.3, 9, 0), glow(&s, 0.5, 9, 0));
        assert!(early > 0. && later < early, "it fades: {early} {later}");
        let mut now = 0.3;
        let mut frames = 0;
        while s.step(now) {
            now += FRAME;
            frames += 1;
            assert!(frames < 240, "still asking for frames after 4 s");
        }
        assert!(s.lit(now).is_empty() && s.cells.is_empty());
        // The pointer still rests on the canvas: that alone keeps nothing running.
        assert!(!s.step(now + 1.));
    }

    #[test]
    fn a_pointer_that_left_does_not_streak_back_in() {
        let far = |s: &Stream, now: f64| {
            s.lit(now)
                .iter()
                .filter(|c| (8..30).contains(&c.i) && (8..30).contains(&c.j))
                .count()
        };
        // It left (over a window) and comes back 960 px away, at once.
        let mut s = stroke((48., 0.), 0.1);
        s.leave();
        s.aim((960., 960.), 0.1);
        s.step(0.1 + FRAME);
        s.aim((990., 960.), 0.1 + FRAME);
        let now = 0.1 + 2. * FRAME;
        s.step(now);
        assert_eq!(far(&s, now), 0, "no stroke across the gap");
        assert!(glow(&s, now, 40, 40) > 0., "it starts again there");
        // No leave event (it left the app window), but it was silent for a while: the same.
        let mut s = stroke((48., 0.), 0.1);
        s.aim((960., 960.), 0.1 + 2. * GAP);
        s.step(0.1 + 2. * GAP + FRAME);
        assert_eq!(far(&s, 0.1 + 2. * GAP + FRAME), 0);
    }

    #[test]
    fn a_click_splashes_a_disc_and_droplets() {
        let mut s = Stream::default();
        s.splash((240., 240.), 5.);
        assert!(glow(&s, 5., 10, 10) > 0.9, "strongest under the click");
        let lit = s.lit(5.);
        let from_click = |c: &Lit| (c.i as f32 * G - 240.).hypot(c.j as f32 * G - 240.);
        assert!(lit.iter().filter(|c| from_click(c) <= G * 2.8).count() > 12);
        assert!(lit.iter().any(|c| from_click(c) > G * 2.8), "droplets");
        assert!(lit.iter().all(|c| from_click(c) < G * 5.5));
        // It fades like any stroke and then asks for no more frames.
        assert!(s.step(5.1));
        assert!(!s.step(5. + LIFE + 0.01));
    }
}
