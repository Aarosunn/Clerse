//! Work that keeps its thread waiting. On files it may never end: a call to a drive that does not answer
//! cannot be taken back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use tokio::runtime::{Handle, RuntimeFlavor};

/// Does `work`, which waits for files or for the store. The daemon has two threads for all its tasks:
/// another one takes over what this one would have done meanwhile. Not in a runtime of one thread (a
/// test's), where nobody could.
pub(crate) fn in_place<T>(work: impl FnOnce() -> T) -> T {
    let is_of_many = |h: Handle| h.runtime_flavor() == RuntimeFlavor::MultiThread;
    match Handle::try_current().is_ok_and(is_of_many) {
        true => tokio::task::block_in_place(work),
        false => work(),
    }
}

/// `on`, locked. Who has to wait for it does so [`in_place`].
pub(crate) fn lock<T>(on: &Mutex<T>) -> MutexGuard<'_, T> {
    match on.try_lock() {
        Ok(locked) => locked,
        // What a panic left behind is whole: each change under these locks is one step.
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => in_place(|| on.lock().unwrap_or_else(|e| e.into_inner())),
    }
}

/// One work at a time for each folder. So a drive that is gone for good keeps one thread for each, and
/// not one more with every message.
#[derive(Default, Clone)]
pub(crate) struct Late(Arc<AtWork>);

#[derive(Default)]
struct AtWork {
    /// The folders that somebody works for. True: it takes too long, and nobody waits for it any more.
    folders: Mutex<HashMap<PathBuf, bool>>,
    /// One of them is done, or late.
    news: Condvar,
}

impl Late {
    /// Does `work` for `folder` on a thread of its own and waits for `limit` at most, and before that as
    /// long for other work there. `None`: that was not enough, or is known not to be since the last time.
    /// `work` gets a flag that says when to stop. The thread is none of tokio's for blocking work: those
    /// are waited for when the daemon ends.
    pub fn run<T: Send + 'static>(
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
            (folders, _) = news.unwrap_or_else(|e| e.into_inner());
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
                // Goes after `tx`, also when the work panics: while that is there, this is too.
                let _one = one;
                let tx = tx;
                let _ = tx.send(work(its));
            })
            .ok()?;
        match rx.recv_timeout(limit) {
            Ok(done) => Some(done),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => {
                // It takes the folder out when it is done, so it must not be done before this.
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
    pub fn is_at_work(&self, folder: &Path) -> bool {
        self.folders().contains_key(folder)
    }

    fn folders(&self) -> MutexGuard<'_, HashMap<PathBuf, bool>> {
        self.0.folders.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// One work, until it is done.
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

    /// Each send, agent and card looks. On a drive that is gone for good each would leave a thread.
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
                    std::thread::sleep(Duration::from_millis(5))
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

    /// With one thread for all tasks: the other one goes on while this one waits.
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
}
