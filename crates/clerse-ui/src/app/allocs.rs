pub fn count() -> Option<u64> {
    #[cfg(any(test, feature = "perf-counters"))]
    return Some(counting::COUNT.load(std::sync::atomic::Ordering::Relaxed));
    #[cfg(not(any(test, feature = "perf-counters")))]
    None
}

#[cfg(test)]
pub(crate) fn held<T>(f: impl FnOnce() -> T) -> (T, isize) {
    let before = counting::HELD.get();
    let out = f();
    (out, counting::HELD.get() - before)
}

#[cfg(test)]
pub(crate) fn made_here<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let before = counting::MADE_HERE.get();
    let out = f();
    (out, counting::MADE_HERE.get() - before)
}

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

    pub(super) static COUNT: AtomicU64 = AtomicU64::new(0);

    #[cfg(test)]
    thread_local! {
        pub static HELD: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
        pub static MADE_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    #[cfg(test)]
    fn hold(bytes: isize) {
        let _ = HELD.try_with(|h| h.set(h.get() + bytes));
    }
    #[cfg(not(test))]
    fn hold(_: isize) {}

    fn count_one() {
        COUNT.fetch_add(1, Ordering::Relaxed);
        #[cfg(test)]
        let _ = MADE_HERE.try_with(|made| made.set(made.get() + 1));
    }

    struct Counting;

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    #[expect(
        clippy::undocumented_unsafe_blocks,
        reason = "every call goes to `System` unchanged, which upholds the contract of `GlobalAlloc`"
    )]
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            count_one();
            hold(layout.size() as isize);
            unsafe { System.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            count_one();
            hold(layout.size() as isize);
            unsafe { System.alloc_zeroed(layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            count_one();
            hold(size as isize - layout.size() as isize);
            unsafe { System.realloc(ptr, layout, size) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            hold(-(layout.size() as isize));
            unsafe { System.dealloc(ptr, layout) }
        }
    }
}
