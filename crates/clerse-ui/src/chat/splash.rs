//! The launch splash's clock: which phase it is in. The workbench draws it.

use std::time::{Duration, Instant};

use clerse_theme::motion;

/// The launch splash: the mark plays once per app launch over the whole window, holds a moment,
/// waits for the first project list, then fades out (artifact `wsplash`). A press or a key skips
/// it. A reconnect never brings it back (it is dropped once `Gone`). The view only draws the
/// phase. Time comes from the caller (gpui's executor clock, which tests drive).
pub struct Splash {
    started: Instant,
    launch: Duration,
    out: Duration,
    leaving: Option<Instant>,
    /// Held at this many seconds into the launch (the `splash` fixture's
    /// `CLERSE_SPLASH_AT`, for shots of one moment): it never leaves.
    frozen: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashPhase {
    /// The launch animation is playing (or the settled mark holds after it).
    Launch,
    /// Played, but the daemon has not sent the project list yet: the mark hovers, its eye turning.
    Waiting,
    /// Played and loaded, or skipped: fading out.
    Leaving,
    /// Faded out: drop it.
    Gone,
}

impl Splash {
    /// Starts at `now`, with the motion tokens' durations (zero with motion off).
    pub fn new(now: Instant) -> Self {
        let launch = (clerse_theme::mark::LAUNCH_SECS * 1000.) as u64 + motion::SPLASH_HOLD_MS;
        Self::with_durations(now, motion::dur(launch), motion::SPLASH_OUT.dur())
    }

    fn with_durations(started: Instant, launch: Duration, out: Duration) -> Self {
        Splash {
            started,
            launch,
            out,
            leaving: None,
            frozen: None,
        }
    }

    /// Hold the splash at `seconds` into the launch, whatever the clock or motion setting says.
    pub fn freeze(&mut self, seconds: f32) {
        self.frozen = Some(seconds);
    }

    /// Motion went off, maybe halfway: the launch and the fade take no time from here on, since no
    /// frame is asked for that would see them end.
    pub fn still(&mut self) {
        (self.launch, self.out) = (Duration::ZERO, Duration::ZERO);
    }

    /// The moment it is held at ([`Splash::freeze`]).
    pub fn frozen(&self) -> Option<f32> {
        self.frozen
    }

    /// Seconds since the splash started (the launch animation's clock).
    pub fn seconds(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.started).as_secs_f32()
    }

    /// The phase at `now`. Leaving starts the first time it is asked after the launch has played
    /// with the project list in (or at a skip), and then runs to `Gone` whatever the connection
    /// does.
    pub fn phase(&mut self, now: Instant, loaded: bool) -> SplashPhase {
        let leaving = match self.leaving {
            _ if self.frozen.is_some() => return SplashPhase::Launch,
            Some(t) => t,
            None if now < self.started + self.launch => return SplashPhase::Launch,
            None if !loaded => return SplashPhase::Waiting,
            None => *self.leaving.insert(now),
        };
        if now < leaving + self.out {
            SplashPhase::Leaving
        } else {
            SplashPhase::Gone
        }
    }

    /// A press or a key at `now`: the splash leaves from here, connected or not (the user
    /// chose to go on). Returns whether it took the input: not in its first moment (a press
    /// that launched the app must not skip it), nor once it is leaving.
    pub fn skip(&mut self, now: Instant) -> bool {
        if !self.skippable(now) {
            return false;
        }
        self.leaving = Some(now);
        true
    }

    /// A press or a key at `now` would skip it.
    pub fn skippable(&self, now: Instant) -> bool {
        let armed = self.started + Duration::from_millis(motion::SPLASH_SKIP_AFTER_MS);
        now >= armed && self.leaving.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_plays_waits_for_the_project_list_then_leaves_for_good() {
        use SplashPhase::*;
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut s = Splash::with_durations(t0, ms(1000), ms(200));
        assert_eq!(s.phase(t0 + ms(500), true), Launch, "plays even if loaded");
        assert_eq!(s.phase(t0 + ms(1500), false), Waiting);
        assert_eq!(
            s.phase(t0 + ms(3000), true),
            Leaving,
            "fade starts when the project list is in"
        );
        assert_eq!(
            s.phase(t0 + ms(3100), false),
            Leaving,
            "a drop does not stop the fade"
        );
        assert_eq!(s.phase(t0 + ms(3200), false), Gone);
    }

    /// C28 (artifact `wsplash`): the launch holds its settled mark 0.5 s before leaving, and a
    /// press or key skips the splash, loaded or not, once it has been up 50 ms.
    #[test]
    fn splash_holds_after_the_launch_and_a_press_skips_it() {
        use SplashPhase::*;
        if !motion::disabled() {
            let launch = Splash::new(Instant::now()).launch;
            assert_eq!(
                launch.as_millis() as u64,
                (clerse_theme::mark::LAUNCH_SECS * 1000.) as u64 + 500
            );
        }
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut s = Splash::with_durations(t0, ms(1000), ms(200));
        assert!(!s.skip(t0 + ms(30)), "too early: the launch's own press");
        assert_eq!(s.phase(t0 + ms(40), false), Launch);
        assert!(s.skip(t0 + ms(400)));
        assert!(!s.skip(t0 + ms(450)), "already leaving");
        assert_eq!(
            s.phase(t0 + ms(500), false),
            Leaving,
            "skipped while offline"
        );
        assert_eq!(s.phase(t0 + ms(600), false), Gone);
    }
}
