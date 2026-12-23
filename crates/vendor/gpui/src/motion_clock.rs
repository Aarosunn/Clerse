//! The time animations run on.

use std::{cell::Cell, time::Instant};

thread_local! {
    static HELD: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Runs `f` with [`motion_now`] standing still at `at`.
pub(crate) fn hold_motion<R>(at: Instant, f: impl FnOnce() -> R) -> R {
    let around = HELD.replace(Some(at));
    let result = f();
    HELD.set(around);
    result
}

/// The window is being drawn once more as it was last shown, before a press or a wheel is handled
/// in it: what goes a step on in each frame, and not by [`motion_now`], stays where it is.
pub fn motion_held() -> bool {
    HELD.get().is_some()
}

/// Now, for whatever moves by itself on the screen. In the app this is `Instant::now()`. In a test
/// it is the test dispatcher's time, the one its timers run on: it stands still until the test
/// calls `advance_clock`, so how fast the machine is decides nothing.
#[inline]
pub fn motion_now() -> Instant {
    if let Some(at) = HELD.get() {
        return at;
    }
    #[cfg(any(test, feature = "test-support"))]
    if let Some(now) = test_clock::now() {
        return now;
    }
    Instant::now()
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_clock {
    use crate::{PlatformDispatcher, TestDispatcher};
    use std::{cell::RefCell, time::Instant};

    thread_local! {
        static CLOCK: RefCell<Option<TestDispatcher>> = const { RefCell::new(None) };
    }

    /// From here on [`super::motion_now`] is `dispatcher`'s time on this thread, for as long as
    /// the guard lives.
    pub(crate) fn follow(dispatcher: TestDispatcher) -> Following {
        CLOCK.set(Some(dispatcher));
        Following
    }

    pub(crate) struct Following;

    impl Drop for Following {
        fn drop(&mut self) {
            CLOCK.set(None);
        }
    }

    pub(super) fn now() -> Option<Instant> {
        CLOCK.with_borrow(|d| d.as_ref().map(|d| d.now()))
    }
}
