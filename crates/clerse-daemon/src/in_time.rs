//! Work that keeps its thread waiting. On files it may never end: a call to a drive that does not answer
//! cannot be taken back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use tokio::runtime::{Handle, RuntimeFlavor};

pub(crate) fn in_place<T>(work: impl FnOnce() -> T) -> T {
    let is_of_many = |h: Handle| h.runtime_flavor() == RuntimeFlavor::MultiThread;
    match Handle::try_current().is_ok_and(is_of_many) {
        true => tokio::task::block_in_place(work),
        false => work(),
    }
}

pub(crate) fn lock<T>(on: &Mutex<T>) -> MutexGuard<'_, T> {
    match on.try_lock() {
        Ok(locked) => locked,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => {
            in_place(|| on.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum LockOrder {
    Accounts,
    Commands,
    Modes,
    Rules,
    Deadlines,
    Canvases,
    Clear,
    Workspaces,
    Views,
    Turns,
    Asides,
    Links,
    Quiet,
    Remotes,
    Numbers,
    Store,
}

#[cfg(debug_assertions)]
thread_local! {
    static HELD: std::cell::RefCell<Vec<LockOrder>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) struct InOrder<G> {
    guard: G,
    #[cfg(debug_assertions)]
    order: LockOrder,
}

pub(crate) fn in_order<G>(order: LockOrder, take: impl FnOnce() -> G) -> InOrder<G> {
    #[cfg(debug_assertions)]
    HELD.with_borrow_mut(|held| {
        if let Some(later) = held.iter().find(|h| **h >= order) {
            panic!("the lock of {order:?} was taken while {later:?} was held: a lock is never taken while one later in in_time::LockOrder is");
        }
        held.push(order);
    });
    #[cfg(not(debug_assertions))]
    let _ = order;
    InOrder {
        guard: take(),
        #[cfg(debug_assertions)]
        order,
    }
}

#[cfg(debug_assertions)]
impl<G> Drop for InOrder<G> {
    fn drop(&mut self) {
        HELD.with_borrow_mut(|held| {
            if let Some(at) = held.iter().rposition(|h| *h == self.order) {
                held.remove(at);
            }
        });
    }
}

impl<G: std::ops::Deref> std::ops::Deref for InOrder<G> {
    type Target = G::Target;
    fn deref(&self) -> &G::Target {
        &self.guard
    }
}

impl<G: std::ops::DerefMut> std::ops::DerefMut for InOrder<G> {
    fn deref_mut(&mut self) -> &mut G::Target {
        &mut self.guard
    }
}

#[derive(Default, Clone)]
pub(crate) struct Late(Arc<AtWork>);

#[derive(Default)]
struct AtWork {
    folders: Mutex<HashMap<PathBuf, bool>>,
    news: Condvar,
}

impl Late {
    pub(crate) fn run<T: Send + 'static>(
        &self,
        folder: &Path,
        limit: Duration,
        work: impl FnOnce(Arc<AtomicBool>) -> T + Send + 'static,
    ) -> Option<T> {
        in_place(|| self.run_here(folder, limit, work))
    }

    fn run_here<T: Send + 'static>(
        &self,
        folder: &Path,
        limit: Duration,
        work: impl FnOnce(Arc<AtomicBool>) -> T + Send + 'static,
    ) -> Option<T> {
        let end = Instant::now() + limit;
        let mut folders = self.folders();
        while let Some(is_late) = folders.get(folder) {
            let left = end.saturating_duration_since(Instant::now());
            if *is_late || left.is_zero() {
                return None;
            }
            let news = self.0.news.wait_timeout(folders, left);
            (folders, _) = news.unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        folders.insert(folder.to_owned(), false);
        drop(folders);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel(1);
        let one = One(self.clone(), folder.to_owned());
        let its = stop.clone();
        let thread = std::thread::Builder::new().name("folder".into());
        thread
            .spawn(move || {
                let _one = one;
                let tx = tx;
                let _ = tx.send(work(its));
            })
            .ok()?;
        match rx.recv_timeout(limit) {
            Ok(done) => Some(done),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => {
                let mut folders = self.folders();
                let done = rx.try_recv();
                if matches!(done, Err(TryRecvError::Empty)) {
                    stop.store(true, Ordering::Relaxed);
                    folders.insert(folder.to_owned(), true);
                    self.0.news.notify_all();
                }
                done.ok()
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn is_at_work(&self, folder: &Path) -> bool {
        self.folders().contains_key(folder)
    }

    fn folders(&self) -> MutexGuard<'_, HashMap<PathBuf, bool>> {
        self.0
            .folders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

struct One(Late, PathBuf);

impl Drop for One {
    fn drop(&mut self) {
        self.0.folders().remove(&self.1);
        self.0.0.news.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn work_that_takes_too_long_is_left_alone_and_not_begun_again() {
        let (late, folder) = (Late::default(), Path::new("/a"));
        assert_eq!(late.run(folder, LONG, |_| 1), Some(1));
        let (go_on, wait) = channel::<()>();
        let (tell, told) = channel();
        let work = move |stop: Arc<AtomicBool>| {
            let _ = wait.recv();
            tell.send(stop.load(Ordering::Relaxed)).unwrap();
        };
        assert_eq!(late.run(folder, Duration::from_millis(1), work), None);
        let second = late.run(folder, LONG, |_| panic!("one at a time"));
        assert_eq!(second, None::<()>);
        assert_eq!(late.run(Path::new("/b"), LONG, |_| 2), Some(2));
        drop(go_on);
        assert!(told.recv().unwrap(), "it is told to stop");
        while late.is_at_work(folder) {
            std::thread::yield_now();
        }
        assert_eq!(late.run(folder, LONG, |_| 3), Some(3));
    }

    #[test]
    fn many_who_come_at_once_leave_one_thread_that_hangs() {
        let (late, folder) = (Late::default(), Path::new("/a"));
        let (go_on, wait) = channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let (tell, begun) = channel();
        std::thread::scope(|all| {
            for _ in 0..8 {
                let (late, wait, tell) = (&late, wait.clone(), tell.clone());
                let work = move |_| {
                    tell.send(()).unwrap();
                    let _ = wait.lock().unwrap().recv();
                };
                all.spawn(move || {
                    assert_eq!(late.run(folder, Duration::from_millis(200), work), None);
                });
            }
        });
        assert_eq!(begun.try_iter().count(), 1);
        drop(go_on);
    }

    #[test]
    fn who_comes_meanwhile_gets_a_turn_of_his_own() {
        let (late, folder) = (Late::default(), Path::new("/a"));
        let done = std::thread::scope(|all| {
            let run = || {
                late.run(folder, LONG, |_| {
                    std::thread::sleep(Duration::from_millis(5));
                })
            };
            let all: Vec<_> = (0..8).map(|_| all.spawn(run)).collect();
            all.into_iter().filter_map(|t| t.join().unwrap()).count()
        });
        assert_eq!(done, 8);
    }

    #[test]
    fn work_that_fails_leaves_nothing_behind() {
        let (late, folder) = (Late::default(), Path::new("/a"));
        assert_eq!(late.run(folder, LONG, |_| panic!("on purpose")), None::<()>);
        assert_eq!(late.run(folder, LONG, |_| 1), Some(1));
    }

    #[test]
    fn the_other_tasks_go_on_meanwhile() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let (tx, rx) = channel();
        let work = move |_| rx.recv().is_ok();
        let waits = async move { Late::default().run(Path::new("/a"), LONG, work) };
        let done = runtime.block_on(async {
            let waits = tokio::spawn(waits);
            tokio::spawn(async move { tx.send(()) });
            waits.await.unwrap()
        });
        assert_eq!(done, Some(true));
    }

    #[test]
    fn locks_taken_in_their_order_and_again_after_they_are_let_go_are_fine() {
        let mut held = vec![in_order(LockOrder::Workspaces, || ())];
        held.push(in_order(LockOrder::Turns, || ()));
        held.push(in_order(LockOrder::Store, || ()));
        drop(held);
        let _again = in_order(LockOrder::Workspaces, || ());
    }

    #[test]
    #[should_panic(expected = "the lock of Workspaces was taken while Store was held")]
    fn a_lock_taken_after_a_later_one_is_a_panic_in_a_debug_build() {
        let _store = in_order(LockOrder::Store, || ());
        let _workspaces = in_order(LockOrder::Workspaces, || ());
    }

    #[test]
    #[should_panic(expected = "the lock of Turns was taken while Turns was held")]
    fn the_same_lock_twice_is_a_panic_in_a_debug_build() {
        let _turns = in_order(LockOrder::Turns, || ());
        let _again = in_order(LockOrder::Turns, || ());
    }
}
