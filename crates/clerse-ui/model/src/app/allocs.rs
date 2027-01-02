pub fn count() -> Option<u64> {
    #[cfg(any(test, feature = "test-support", feature = "perf-counters"))]
    return Some(counting::COUNT.load(std::sync::atomic::Ordering::Relaxed));
    #[cfg(not(any(test, feature = "test-support", feature = "perf-counters")))]
    None
}

#[cfg(any(test, feature = "test-support"))]
pub fn held<T>(f: impl FnOnce() -> T) -> (T, isize) {
    let before = counting::HERE.get().held;
    let out = f();
    (out, counting::HERE.get().held - before)
}

#[cfg(test)]
pub(crate) fn made_here<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let before = counting::HERE.get().made;
    let out = f();
    (out, counting::HERE.get().made - before)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn uncounted(check: impl FnOnce()) {
    use std::sync::atomic::Ordering::Relaxed;
    let before = counting::COUNT.load(Relaxed);
    check();
    counting::COUNT.fetch_sub(counting::COUNT.load(Relaxed) - before, Relaxed);
}

#[cfg(any(test, feature = "test-support", feature = "perf-counters"))]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(super) static COUNT: AtomicU64 = AtomicU64::new(0);

    #[cfg(any(test, feature = "test-support"))]
    #[derive(Clone, Copy)]
    pub(super) struct Here {
        pub(super) made: u64,
        pub(super) held: isize,
    }

    #[cfg(any(test, feature = "test-support"))]
    thread_local! {
        pub(super) static HERE: std::cell::Cell<Here> =
            const { std::cell::Cell::new(Here { made: 0, held: 0 }) };
    }

    #[cfg(any(test, feature = "test-support"))]
    fn here(made: u64, bytes: isize) {
        let before = HERE.get();
        HERE.set(Here {
            made: before.made + made,
            held: before.held + bytes,
        });
    }
    #[cfg(not(any(test, feature = "test-support")))]
    fn here(_: u64, _: isize) {}

    fn made(bytes: isize) {
        COUNT.fetch_add(1, Ordering::Relaxed);
        here(1, bytes);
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
            made(layout.size() as isize);
            unsafe { System.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            made(layout.size() as isize);
            unsafe { System.alloc_zeroed(layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            made(size as isize - layout.size() as isize);
            unsafe { System.realloc(ptr, layout, size) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            here(0, -(layout.size() as isize));
            unsafe { System.dealloc(ptr, layout) }
        }
    }
}
