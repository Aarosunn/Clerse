//! What the daemon holds of memory it no longer uses. The allocator and SQLite keep what a turn or
//! a long answer needed, for the next one; the daemon runs all day and mostly waits, so it gives
//! that back once it has nothing to do.

use crate::App;
use std::sync::Arc;
use std::time::Duration;

/// From the first work after a pause to the giving back: a burst of requests is one piece of work.
const AFTER: Duration = Duration::from_secs(1);

/// Tells the allocator to keep little. Before any thread starts.
pub fn keep_little() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `mallopt` only sets two numbers of glibc's allocator, and no other thread allocates yet.
    unsafe {
        // One heap for all threads: each of its own keeps what its busiest moment needed, and two
        // workers with one store hardly allocate at the same time.
        libc::mallopt(libc::M_ARENA_MAX, 1);
        // What is larger than this (128 KB, glibc's own start value) goes back to the system when it
        // is freed. Left alone, glibc raises the limit to the largest such piece it has seen freed,
        // up to 32 MB, and from then on keeps the room of every long answer.
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
    }
}

/// Gives back what is free a moment after work was done ([`App::worked`]), for as long as the daemon
/// runs. It sleeps while nothing happens.
pub(crate) async fn give_back(app: Arc<App>) {
    loop {
        app.worked.notified().await;
        tokio::time::sleep(AFTER).await;
        app.store.free_cache();
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        // SAFETY: takes no pointer of ours; it returns free pages of the heap to the system, under the
        // allocator's own locks.
        unsafe {
            libc::malloc_trim(0);
        }
    }
}

/// Counts what a test's own thread allocates, so that a test can say what something may need.
/// SQLite's memory is not in it: that comes from C.
#[cfg(test)]
pub(crate) mod counted {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static NOW: Cell<isize> = const { Cell::new(0) };
        static PEAK: Cell<isize> = const { Cell::new(0) };
    }

    struct Counting;

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    fn add(bytes: isize) {
        // A thread that ends frees after its counters are gone.
        let _ = NOW.try_with(|now| {
            now.set(now.get() + bytes);
            let _ = PEAK.try_with(|p| p.set(p.get().max(now.get())));
        });
    }

    // SAFETY: every call goes to `System` unchanged, which upholds the contract; only counters are
    // added. `unsafe` because `GlobalAlloc` can be implemented no other way.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            add(layout.size() as isize);
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            add(-(layout.size() as isize));
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    /// What this thread allocated and has not freed.
    pub(crate) fn now() -> isize {
        NOW.get()
    }

    /// What `f` gives, and the most bytes it held at any one time.
    pub(crate) fn peak<T>(f: impl FnOnce() -> T) -> (T, usize) {
        let before = NOW.get();
        PEAK.set(before);
        let out = f();
        (out, (PEAK.get() - before) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use clerse_protocol::{NodeContent, NodeStatus, Role};

    /// What waits for the next piece of work is a few pages, however much the last one read.
    #[test]
    fn sqlite_keeps_no_pages_once_they_are_given_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("m.db")).unwrap();
        let project = store.add_project("/m", "m").unwrap().id;
        for _ in 0..200 {
            let content = NodeContent {
                text: "x".repeat(3000),
                ..Default::default()
            };
            store
                .insert_node(project, None, Role::User, NodeStatus::Done, content)
                .unwrap();
        }
        store.list_visible_nodes(project).unwrap();
        let full = store.cached_bytes();
        store.free_cache();
        let kept = store.cached_bytes();
        assert!(full > 500_000 && kept < 50_000, "{full} -> {kept}");
    }

    #[tokio::test(start_paused = true)]
    async fn work_is_followed_by_giving_back_and_nothing_by_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("m.db")).unwrap());
        app.spawn(give_back(app.clone()));
        let fill = || app.store.list_projects().unwrap();
        fill();
        let full = app.store.cached_bytes();
        tokio::time::sleep(10 * AFTER).await;
        assert_eq!(app.store.cached_bytes(), full, "nobody rang");
        app.worked.notify_one();
        tokio::time::sleep(2 * AFTER).await;
        assert!(app.store.cached_bytes() < full);
    }
}
