//! When a hover radial's arc fan is shown (artifact `mkRing`, index.html 3199-3240): the pure
//! state machine behind `radial.rs`, with no clock of its own. The pointer's position and the
//! timers it asks for come in as calls; the caller sleeps each [`Sched`] and hands it back to
//! [`Fan::fire`]. A timer whose cause has gone (the pointer left, another opened) is stale and
//! does nothing, which is how a stay, a leave and a re-enter cancel each other.
//!
//! One fan is open at a time. Opening takes `FAN_OPEN_DELAY_MS` of hover on the zone; leaving the
//! zone and the fan closes it `FAN_LINGER_MS` later; a closing fan stays drawn `FAN_REMOVE_MS`
//! for its close animation. A fan that opens while another is still open closes that one, which
//! plays its own close (artifact: each ring hides on its own), so several may be closing.

use clerse_theme::motion::{FAN_LINGER_MS, FAN_OPEN_DELAY_MS, FAN_REMOVE_MS};

use crate::canvas::scene::WinId;

/// A fan's place: the window it hangs from.
pub(crate) type Target = WinId;

/// Which timer fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Timer {
    /// The pointer rested long enough on a zone.
    Open,
    /// The pointer has been off the zone and the fan long enough.
    Linger,
    /// The close animation is over.
    Removed,
}

/// A timer to run: sleep `ms`, then [`Fan::fire`] it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sched {
    pub timer: Timer,
    pub ms: u64,
    token: u64,
}

/// A fan in its close animation.
struct Closing {
    target: Target,
    /// Its animation key.
    key: u64,
    /// Its `Timer::Removed`'s token.
    token: u64,
}

#[derive(Default)]
pub(crate) struct Fan {
    /// The zone the pointer rests in; it opens `FAN_OPEN_DELAY_MS` later if still there.
    pending: Option<Target>,
    /// The open fan.
    shown: Option<Target>,
    /// Fans in their close animation, oldest first.
    closing: Vec<Closing>,
    /// The pointer is off `shown`'s zone and fan; it closes when the linger runs out.
    leaving: bool,
    /// One counter per timer kind: a timer is current while its counter is unchanged (a removal
    /// is current while its closing fan is still there).
    open_gen: u64,
    linger_gen: u64,
    removed_gen: u64,
    /// Changes whenever a fan opens or starts closing, to key the drawn animation.
    serial: u64,
}

impl Fan {
    pub(crate) fn shown(&self) -> Option<Target> {
        self.shown
    }

    /// The pointer rests on a zone whose fan has not opened yet.
    pub(crate) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The fans in their close animation, oldest first.
    #[cfg(test)]
    pub(crate) fn closing(&self) -> Vec<Target> {
        self.closing.iter().map(|c| c.target).collect()
    }

    /// Every fan to draw, with whether it is closing and its animation key: the closing ones
    /// first, then the open one.
    pub(crate) fn drawn(&self) -> Vec<(Target, bool, u64)> {
        let closing = self.closing.iter().map(|c| (c.target, true, c.key));
        closing
            .chain(self.shown.map(|t| (t, false, self.serial)))
            .collect()
    }

    #[cfg(test)]
    fn serial(&self) -> u64 {
        self.serial
    }

    /// The pointer moved. `zone` is the allowed zone it is in, `over_shown` whether it is on the
    /// open fan's zone or fan. Returns the timers to start.
    pub(crate) fn pointer(&mut self, zone: Option<Target>, over_shown: bool) -> Vec<Sched> {
        let mut out = vec![];
        if self.shown.is_some() {
            if over_shown {
                if self.leaving {
                    self.leaving = false;
                    self.linger_gen += 1;
                }
            } else if !self.leaving {
                self.leaving = true;
                self.linger_gen += 1;
                out.push(self.sched(Timer::Linger, FAN_LINGER_MS));
            }
        }
        let want = if over_shown { None } else { zone };
        if want != self.pending {
            self.pending = want;
            self.open_gen += 1;
            if want.is_some() {
                out.push(self.sched(Timer::Open, FAN_OPEN_DELAY_MS));
            }
        }
        out
    }

    /// A timer ran out. Returns the timers to start next.
    pub(crate) fn fire(&mut self, s: Sched) -> Vec<Sched> {
        match s.timer {
            Timer::Open if s.token == self.open_gen => {
                let Some(t) = self.pending.take() else {
                    return vec![];
                };
                // The fan open elsewhere closes with its animation; this one, if it was
                // closing, comes straight back.
                let out = if self.shown.is_some_and(|old| old != t) {
                    self.close()
                } else {
                    vec![]
                };
                self.closing.retain(|c| c.target != t);
                self.shown = Some(t);
                self.leaving = false;
                self.linger_gen += 1;
                self.serial += 1;
                out
            }
            Timer::Linger if s.token == self.linger_gen && self.leaving => self.close(),
            Timer::Removed => {
                self.closing.retain(|c| c.token != s.token);
                vec![]
            }
            _ => vec![],
        }
    }

    /// Keep only what `allowed` still lets show: a pending open is dropped, an open fan starts
    /// closing (a Views list opened where the fan was, a window folded, full screen).
    pub(crate) fn retain(&mut self, allowed: impl Fn(Target) -> bool) -> Vec<Sched> {
        if self.pending.is_some_and(|t| !allowed(t)) {
            self.pending = None;
            self.open_gen += 1;
        }
        match self.shown {
            Some(t) if !allowed(t) => self.close(),
            _ => vec![],
        }
    }

    fn close(&mut self) -> Vec<Sched> {
        let Some(t) = self.shown.take() else {
            return vec![];
        };
        self.leaving = false;
        self.linger_gen += 1;
        self.removed_gen += 1;
        self.serial += 1;
        self.closing.retain(|c| c.target != t);
        self.closing.push(Closing {
            target: t,
            key: self.serial,
            token: self.removed_gen,
        });
        vec![self.sched(Timer::Removed, FAN_REMOVE_MS)]
    }

    fn sched(&self, timer: Timer, ms: u64) -> Sched {
        let token = match timer {
            Timer::Open => self.open_gen,
            Timer::Linger => self.linger_gen,
            Timer::Removed => self.removed_gen,
        };
        Sched { timer, ms, token }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Target = 1;
    const L: Target = 2;

    /// Rest on `zone` and let the open delay run out.
    fn open(f: &mut Fan, zone: Target) {
        let s = f.pointer(Some(zone), false);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].timer, s[0].ms), (Timer::Open, 90));
        f.fire(s[0]);
    }

    #[test]
    fn a_zone_opens_its_fan_after_90_ms_of_rest() {
        let mut f = Fan::default();
        let s = f.pointer(Some(R), false);
        assert_eq!(f.shown(), None, "not at once");
        f.fire(s[0]);
        assert_eq!(f.shown(), Some(R));
    }

    #[test]
    fn leaving_the_zone_before_it_opens_cancels_the_open() {
        let mut f = Fan::default();
        let s = f.pointer(Some(R), false);
        assert!(f.pointer(None, false).is_empty());
        f.fire(s[0]);
        assert_eq!(f.shown(), None);
    }

    #[test]
    fn a_pointer_that_stays_in_the_zone_asks_for_no_second_timer() {
        let mut f = Fan::default();
        f.pointer(Some(R), false);
        assert!(f.pointer(Some(R), false).is_empty());
    }

    #[test]
    fn the_fan_closes_200_ms_after_the_pointer_left_both_zone_and_fan() {
        let mut f = Fan::default();
        open(&mut f, R);
        let s = f.pointer(None, false);
        assert_eq!((s[0].timer, s[0].ms), (Timer::Linger, 200));
        assert_eq!(f.shown(), Some(R), "still open during the linger");
        let next = f.fire(s[0]);
        assert_eq!((f.shown(), f.closing()), (None, vec![R]));
        assert_eq!((next[0].timer, next[0].ms), (Timer::Removed, 230));
        f.fire(next[0]);
        assert_eq!(
            f.closing(),
            Vec::<Target>::new(),
            "gone once the animation ran"
        );
    }

    #[test]
    fn coming_back_within_the_linger_keeps_the_fan() {
        let mut f = Fan::default();
        open(&mut f, R);
        let s = f.pointer(None, false);
        assert!(f.pointer(None, false).is_empty(), "one linger per leave");
        f.pointer(Some(R), true);
        f.fire(s[0]);
        assert_eq!(f.shown(), Some(R));
        // Leaving again starts a fresh linger.
        assert_eq!(f.pointer(None, false)[0].timer, Timer::Linger);
    }

    #[test]
    fn a_moving_pointer_over_the_fan_keeps_it_open() {
        let mut f = Fan::default();
        open(&mut f, L);
        for _ in 0..5 {
            assert!(f.pointer(None, true).is_empty());
        }
        assert_eq!(f.shown(), Some(L));
    }

    #[test]
    fn opening_another_zone_replaces_the_open_fan_which_plays_its_close() {
        let mut f = Fan::default();
        open(&mut f, R);
        let s = f.pointer(Some(L), false);
        assert_eq!(s.len(), 2, "the old one lingers, the new one opens");
        let removed = f.fire(s[1]);
        assert_eq!(f.shown(), Some(L));
        assert_eq!(f.closing(), [R], "the old one animates out (R-C4)");
        assert_eq!(removed.len(), 1);
        f.fire(s[0]);
        assert_eq!(f.shown(), Some(L), "the old linger is stale");
        let keys: Vec<_> = f.drawn().iter().map(|d| (d.0, d.1)).collect();
        assert_eq!(keys, [(R, true), (L, false)]);
        let (k0, k1) = (f.drawn()[0].2, f.drawn()[1].2);
        assert_ne!(k0, k1, "each has its own animation");
        f.fire(removed[0]);
        assert_eq!(f.closing(), Vec::<Target>::new());
    }

    #[test]
    fn two_fans_closing_at_once_each_go_after_their_own_animation() {
        let mut f = Fan::default();
        open(&mut f, R);
        let s = f.pointer(Some(L), false);
        let first = f.fire(s[1]);
        let leave = f.pointer(None, false);
        let second = f.fire(leave[0]);
        assert_eq!(f.closing(), [R, L]);
        f.fire(first[0]);
        assert_eq!(f.closing(), [L], "the first removal takes only its own fan");
        f.fire(second[0]);
        assert_eq!(f.closing(), Vec::<Target>::new());
    }

    #[test]
    fn reopening_a_closing_fan_brings_it_straight_back() {
        let mut f = Fan::default();
        open(&mut f, R);
        let s = f.pointer(None, false);
        let removed = f.fire(s[0]);
        open(&mut f, R);
        assert_eq!((f.shown(), f.closing()), (Some(R), vec![]));
        f.fire(removed[0]);
        assert_eq!(f.shown(), Some(R), "the old removal leaves the open fan");
    }

    #[test]
    fn a_fan_that_may_not_show_any_more_closes_and_a_pending_one_is_dropped() {
        let mut f = Fan::default();
        open(&mut f, L);
        let s = f.retain(|t| t != L);
        assert_eq!((f.shown(), f.closing()), (None, vec![L]));
        assert_eq!(s[0].timer, Timer::Removed);
        assert!(f.retain(|t| t != L).is_empty(), "nothing left to close");

        let mut f = Fan::default();
        let s = f.pointer(Some(L), false);
        f.retain(|t| t != L);
        f.fire(s[0]);
        assert_eq!(f.shown(), None, "the pending open went stale");
    }

    #[test]
    fn each_opening_and_closing_has_its_own_animation_key() {
        let mut f = Fan::default();
        open(&mut f, R);
        let opened = f.serial();
        let s = f.pointer(None, false);
        f.fire(s[0]);
        assert_ne!(f.serial(), opened);
        open(&mut f, R);
        assert_ne!(f.serial(), opened);
    }
}
