//! What the daemon holds of memory it no longer uses. The allocator and SQLite keep what a turn or
//! a long answer needed, for the next one; the daemon runs all day and mostly waits, so it gives
//! that back once it has nothing to do. The pages of its own program stay loaded after they ran
//! (start-up, the first calls) and are given back once it has been quiet for longer: the kernel
//! loads again what runs next.

use crate::App;
use std::sync::Arc;
use std::time::Duration;

const AFTER: Duration = Duration::from_secs(1);
/// The next call after it loads its code again, a few milliseconds once.
const QUIET: Duration = Duration::from_secs(30);

pub fn keep_little() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `mallopt` only sets two numbers of glibc's allocator, and no other thread allocates yet.
    unsafe {
        // One heap for all threads: each of its own keeps what its busiest moment needed.
        libc::mallopt(libc::M_ARENA_MAX, 1);
        // glibc raises this limit to the largest piece it has seen freed, up to 32 MB, and keeps
        // what is smaller: mallopt(3), M_MMAP_THRESHOLD. 128 KB is its own start value.
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
    }
}

pub(crate) async fn give_back(app: Arc<App>) {
    rest(&app, || {
        if let Err(e) = code::page_out() {
            eprintln!("clerse-daemon: could not give back the pages of the program: {e}");
        }
    })
    .await
}

async fn rest(app: &App, page_out: impl Fn()) {
    loop {
        app.worked.notified().await;
        loop {
            tokio::time::sleep(AFTER).await;
            app.store.free_cache();
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            // SAFETY: takes no pointer of ours; it returns free pages of the heap to the system, under
            // the allocator's own locks.
            unsafe {
                libc::malloc_trim(0);
            }
            tokio::select! {
                () = app.worked.notified() => {}
                () = tokio::time::sleep(QUIET) => {
                    page_out();
                    break;
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod code {
    use std::io;

    /// Unloads what is loaded of this program's file and only this process uses; nothing changes
    /// for the program but the time its next page takes to load.
    pub(super) fn page_out() -> io::Result<()> {
        let maps = std::fs::read_to_string("/proc/self/maps")?;
        for (start, end) in own(&maps, page_out as *const () as usize) {
            // SAFETY: the range is a whole mapping of this process, and MADV_PAGEOUT keeps what it
            // holds: a page that is read again comes back from the file or from swap unchanged.
            let done = unsafe {
                libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_PAGEOUT)
            };
            if done != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// The read-only mappings of the file whose mapping holds `at`.
    pub(super) fn own(maps: &str, at: usize) -> Vec<(usize, usize)> {
        let all: Vec<Mapping> = maps.lines().filter_map(Mapping::parse).collect();
        let Some(file) = all.iter().find(|m| (m.start..m.end).contains(&at)) else {
            return vec![];
        };
        let ours = all.iter().filter(|m| m.path == file.path && !m.writable);
        ours.map(|m| (m.start, m.end)).collect()
    }

    struct Mapping<'a> {
        start: usize,
        end: usize,
        writable: bool,
        path: &'a str,
    }

    impl<'a> Mapping<'a> {
        /// A line of proc(5)'s `maps`: range, rights, offset, device, inode, then the file after padding.
        fn parse(line: &'a str) -> Option<Self> {
            let mut fields = line.splitn(6, ' ');
            let (range, rights) = (fields.next()?, fields.next()?);
            let path = fields.nth(3)?.trim_start();
            let (start, end) = range.split_once('-')?;
            Some(Mapping {
                start: usize::from_str_radix(start, 16).ok()?,
                end: usize::from_str_radix(end, 16).ok()?,
                writable: rights.as_bytes().get(1) == Some(&b'w'),
                path: Some(path).filter(|p| p.starts_with('/'))?,
            })
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod code {
    pub(super) fn page_out() -> std::io::Result<()> {
        Ok(())
    }
}

/// What a test's own thread allocates, without SQLite's memory (that comes from C).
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

    pub(crate) fn now() -> isize {
        NOW.get()
    }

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
    async fn the_program_is_given_back_once_after_a_quiet_time_and_work_puts_it_off() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("m.db")).unwrap());
        let given = Arc::new(AtomicUsize::new(0));
        let count = given.clone();
        let resting = app.clone();
        app.spawn(async move {
            rest(&resting, || {
                count.fetch_add(1, Ordering::SeqCst);
            })
            .await
        });
        let given = || given.load(Ordering::SeqCst);
        app.worked.notify_one();
        tokio::time::sleep(AFTER + QUIET / 2).await;
        app.worked.notify_one();
        tokio::time::sleep(AFTER + QUIET / 2 + AFTER).await;
        assert_eq!(given(), 0, "work came within the quiet time");
        tokio::time::sleep(QUIET).await;
        assert_eq!(given(), 1);
        tokio::time::sleep(10 * QUIET).await;
        assert_eq!(given(), 1, "nothing happened since");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_program_is_its_read_only_mappings_of_its_own_file() {
        let maps = "\
55d0a0000000-55d0a0100000 r--p 00000000 00:2a 77     /usr/bin/clerse-daemon
55d0a0100000-55d0a0900000 r-xp 00100000 00:2a 77     /usr/bin/clerse-daemon
55d0a0900000-55d0a0a00000 rw-p 00900000 00:2a 77     /usr/bin/clerse-daemon
55d0a0a00000-55d0a0b00000 rw-p 00000000 00:00 0      [heap]
7f0000000000-7f0000200000 r-xp 00000000 00:2a 99     /usr/lib/libc.so.6
7f0000300000-7f0000301000 r--p 00000000 00:00 0
";
        let ranges = code::own(maps, 0x55d0a0200000);
        assert_eq!(
            ranges,
            [
                (0x55d0a0000000, 0x55d0a0100000),
                (0x55d0a0100000, 0x55d0a0900000)
            ]
        );
        assert_eq!(code::own(maps, 0x55d0a0a00010), [], "not a file");
        assert_eq!(code::own(maps, 0x10), [], "not mapped");
    }

    #[test]
    fn giving_back_the_program_works_on_this_system() {
        code::page_out().unwrap();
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
