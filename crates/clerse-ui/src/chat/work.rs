//! The mark at the end of a thread (ux.html `dBox`): still between turns, the working
//! animation for as long as a turn runs, and the way back once it ends. Pure: the window steps
//! it when it is rendered, with whether its chat is busy and its own clock.

use clerse_theme::mark::{self, MarkPose, WorkEnd};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Work {
    /// At rest: the plain mark.
    Still,
    /// A turn runs; it started at this time (seconds on the window's clock).
    Working(f64),
    /// The turn ended at this time with the eye where `WorkEnd` says; the mark comes back.
    Back(f64, WorkEnd),
}

impl Work {
    /// The state at `now`, given whether a turn runs. A turn that starts while the mark is
    /// coming back starts the working animation over (the page's demo does the same).
    pub fn step(self, busy: bool, now: f64) -> Work {
        match (self, busy) {
            (Work::Working(since), true) => Work::Working(since),
            (_, true) => Work::Working(now),
            (Work::Working(since), false) => Work::Back(now, mark::work_end((now - since) as f32)),
            (Work::Back(since, end), false) if self.moves_at(now) => Work::Back(since, end),
            _ => Work::Still,
        }
    }

    /// The mark's pose at `now`; `None` at rest.
    pub fn pose(&self, now: f64) -> Option<MarkPose> {
        match *self {
            Work::Still => None,
            Work::Working(since) => Some(mark::work_pose((now - since) as f32)),
            Work::Back(since, end) => Some(mark::back_pose((now - since) as f32, &end)),
        }
    }

    pub fn moving(&self) -> bool {
        *self != Work::Still
    }

    /// The mark still moves at `now` if no turn starts or ends before.
    pub fn moves_at(&self, now: f64) -> bool {
        match *self {
            Work::Still => false,
            Work::Working(_) => true,
            Work::Back(since, _) => now - since < f64::from(mark::BACK_SECS),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_works_for_the_whole_turn_then_comes_back_and_rests() {
        let mut w = Work::Still;
        w = w.step(false, 0.);
        assert_eq!(w, Work::Still);
        assert!(!w.moving());
        // A turn of a minute: working, from the turn's start, the whole time.
        for i in 0..600 {
            w = w.step(true, 1. + f64::from(i) * 0.1);
            assert_eq!(w, Work::Working(1.));
            assert!(w.pose(1. + f64::from(i) * 0.1).is_some());
        }
        // It ends: the way back, then rest.
        w = w.step(false, 61.);
        assert!(matches!(w, Work::Back(t, _) if t == 61.));
        w = w.step(false, 61. + f64::from(mark::BACK_SECS) / 2.);
        assert!(w.moving());
        w = w.step(false, 61. + f64::from(mark::BACK_SECS) + 0.01);
        assert_eq!(w, Work::Still);
        assert_eq!(w.pose(70.), None);
    }

    #[test]
    fn a_turn_that_starts_on_the_way_back_works_again_from_its_start() {
        let w = Work::Still.step(true, 0.).step(false, 5.).step(true, 5.5);
        assert_eq!(w, Work::Working(5.5));
    }
}
