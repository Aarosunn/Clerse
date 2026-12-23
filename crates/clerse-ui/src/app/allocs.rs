//! Counts heap allocations, for the performance gate and for `perf.sh` runs built with
//! `--features perf-counters`. Not in a normal build: there [`count`] is `None`.

/// Allocations and reallocations made by the process so far.
pub fn count() -> Option<u64> {
    #[cfg(any(test, feature = "perf-counters"))]
    return Some(counting::COUNT.load(std::sync::atomic::Ordering::Relaxed));
    #[cfg(not(any(test, feature = "perf-counters")))]
    None
}

/// What `f` gives, and how many bytes more this thread holds after it than before.
#[cfg(test)]
pub(crate) fn held<T>(f: impl FnOnce() -> T) -> (T, isize) {
    let before = counting::HELD.get();
    let out = f();
    (out, counting::HELD.get() - before)
}

/// Runs `check`, a test's own look at the app's work, without counting what it allocates.
#[cfg(test)]
pub(crate) fn uncounted(check: impl FnOnce()) {
    use std::sync::atomic::Ordering::Relaxed;
    let before = counting::COUNT.load(Relaxed);
    check();
    counting::COUNT.fetch_sub(counting::COUNT.load(Relaxed) - before, Relaxed);
}

#[cfg(any(test, feature = "perf-counters"))]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering};

    pub static COUNT: AtomicU64 = AtomicU64::new(0);

    #[cfg(test)]
    thread_local! {
        /// Bytes this thread allocated and did not free. Of the thread, so that a test does not see
        /// what the others do.
        pub static HELD: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }

    #[cfg(test)]
    fn hold(bytes: isize) {
        // A thread that ends frees after its counter is gone.
        let _ = HELD.try_with(|h| h.set(h.get() + bytes));
    }
    #[cfg(not(test))]
    fn hold(_: isize) {}

    struct Counting;

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    // SAFETY: every call goes to `System` unchanged, which upholds the contract; the only thing
    // added are counters. `unsafe` because `GlobalAlloc` can be implemented no other way.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            COUNT.fetch_add(1, Ordering::Relaxed);
            hold(layout.size() as isize);
            unsafe { System.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            COUNT.fetch_add(1, Ordering::Relaxed);
            hold(layout.size() as isize);
            unsafe { System.alloc_zeroed(layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            COUNT.fetch_add(1, Ordering::Relaxed);
            hold(size as isize - layout.size() as isize);
            unsafe { System.realloc(ptr, layout, size) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            hold(-(layout.size() as isize));
            unsafe { System.dealloc(ptr, layout) }
        }
    }
}
