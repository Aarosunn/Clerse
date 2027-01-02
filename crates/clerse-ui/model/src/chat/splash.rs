use std::time::{Duration, Instant};

use clerse_theme::{mark, motion};

pub struct Splash {
    started: Option<Instant>,
    rest: Option<f32>,
    out: Duration,
    leaving: Option<Instant>,
    still: bool,
    frozen: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashPhase {
    Launch,
    Waiting,
    Leaving,
    Gone,
}

impl Default for Splash {
    fn default() -> Self {
        Splash {
            started: None,
            rest: None,
            out: motion::SPLASH_OUT.dur(),
            leaving: None,
            still: false,
            frozen: None,
        }
    }
}

impl Splash {
    pub fn start(&mut self, now: Instant) {
        self.started.get_or_insert(now);
    }

    pub fn freeze(&mut self, seconds: f32) {
        self.frozen = Some(seconds);
    }

    pub fn still(&mut self) {
        (self.still, self.out) = (true, Duration::ZERO);
    }

    fn elapsed(&self, now: Instant) -> f32 {
        self.started
            .map_or(0., |t| now.saturating_duration_since(t).as_secs_f32())
    }

    fn seconds(&self, now: Instant) -> f32 {
        let t = self.elapsed(now);
        self.frozen
            .unwrap_or_else(|| self.rest.map_or(t, |rest| t.min(rest)))
    }

    pub fn pose(&self, now: Instant) -> Option<mark::MarkPose> {
        let hovering = self.frozen.unwrap_or_else(|| self.elapsed(now));
        (!self.still || self.frozen.is_some())
            .then(|| mark::launch_pose(self.seconds(now), hovering))
    }

    pub fn until_late(&self, now: Instant) -> Option<Duration> {
        let left = mark::NEXT_SPIN - self.seconds(now);
        (left >= 0.).then(|| Duration::from_secs_f32(left))
    }

    pub fn phase(&mut self, now: Instant, loaded: bool) -> SplashPhase {
        let leaving = match self.leaving {
            _ if self.frozen.is_some() => return SplashPhase::Launch,
            Some(t) => t,
            None => {
                let t = self.elapsed(now);
                self.rest = match self.rest {
                    _ if !loaded => None,
                    _ if self.still => Some(0.),
                    None => Some(mark::rest_after(t)),
                    rest => rest,
                };
                if self.rest.is_none_or(|rest| t < rest) {
                    return match self.until_late(now) {
                        Some(_) => SplashPhase::Launch,
                        None => SplashPhase::Waiting,
                    };
                }
                *self.leaving.insert(now)
            }
        };
        if now < leaving + self.out {
            SplashPhase::Leaving
        } else {
            SplashPhase::Gone
        }
    }

    pub fn skip(&mut self, now: Instant) -> bool {
        if !self.skippable(now) {
            return false;
        }
        self.rest = Some(mark::rest_after(self.elapsed(now)));
        self.leaving = Some(now);
        true
    }

    pub fn skippable(&self, now: Instant) -> bool {
        let armed = Duration::from_millis(motion::SPLASH_SKIP_AFTER_MS);
        self.started.is_some_and(|t| now >= t + armed) && self.leaving.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::SplashPhase::*;
    use super::*;

    const OUT: u64 = 470;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn splash() -> (Splash, Instant) {
        motion::force_on();
        let t0 = Instant::now();
        let mut s = Splash::default();
        assert_eq!(s.phase(t0 - ms(300), true), Launch, "not on the screen yet");
        assert!(!s.skippable(t0));
        s.start(t0);
        s.start(t0 + ms(16));
        (s, t0)
    }

    fn lasts(loaded_at: u64) -> (u64, bool) {
        let (mut s, t0) = splash();
        let mut late = false;
        for at in (0..60_000).step_by(5) {
            let now = t0 + ms(at);
            match s.phase(now, at >= loaded_at) {
                Gone => return (at, late),
                _ => late |= s.until_late(now).is_none(),
            }
        }
        panic!("it never left");
    }

    #[test]
    fn a_splash_is_one_spin_and_ends_later_only_at_the_end_of_another() {
        for loaded_at in [0, 1000, 2700] {
            assert_eq!(lasts(loaded_at), (2700 + OUT, false), "{loaded_at}");
        }
        assert_eq!(lasts(2750), (2750 + OUT, false), "the mark still rests");
        for loaded_at in [2900, 3000, 5000] {
            assert_eq!(lasts(loaded_at), (5350 + OUT, true), "{loaded_at}");
        }
        assert_eq!(lasts(5500), (6650 + OUT, true));
    }

    #[test]
    fn a_splash_waits_for_as_long_as_the_start_takes() {
        let (mut s, t0) = splash();
        assert_eq!(s.phase(t0 + ms(500), true), Launch, "plays even if loaded");
        assert_eq!(
            s.phase(t0 + ms(2600), false),
            Launch,
            "not loaded after all"
        );
        assert_eq!(s.phase(t0 + ms(3000), false), Waiting);
        assert_eq!(s.phase(t0 + ms(60_000), false), Waiting);
    }

    #[test]
    fn a_leaving_splash_rests_and_a_drop_does_not_stop_it() {
        let (mut s, t0) = splash();
        assert_eq!(s.phase(t0 + ms(2000), true), Launch);
        assert_eq!(s.phase(t0 + ms(2700), true), Leaving);
        assert_eq!(s.phase(t0 + ms(3100), false), Leaving);
        assert_eq!(s.seconds(t0 + ms(3100)), mark::ONE_SPIN);
        assert_ne!(s.pose(t0 + ms(3000)), s.pose(t0 + ms(3100)), "it hovers");
        assert_eq!(s.phase(t0 + ms(2700 + OUT), false), Gone);
    }

    #[test]
    fn a_press_skips_the_splash_at_any_moment() {
        for at in [400, 2600, 4000] {
            let (mut s, t0) = splash();
            assert!(!s.skip(t0 + ms(30)), "too early: the launch's own press");
            s.phase(t0 + ms(40), false);
            assert!(s.skip(t0 + ms(at)));
            assert!(!s.skip(t0 + ms(at + 50)), "already leaving");
            let last = t0 + ms(at + OUT - 1);
            assert_eq!(s.phase(last, false), Leaving, "while offline");
            assert_eq!(s.until_late(last).is_none(), at > 2800);
            assert_eq!(s.phase(t0 + ms(at + OUT), false), Gone);
        }
    }
}
