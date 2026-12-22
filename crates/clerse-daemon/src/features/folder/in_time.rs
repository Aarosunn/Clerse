//! Work on files that may never end: a call to a drive that does not answer cannot be taken back.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::runtime::{Handle, RuntimeFlavor};

/// The folders with work that is still at it although nobody waits for it any more.
#[derive(Default, Clone)]
pub(super) struct Late(Arc<Mutex<HashSet<PathBuf>>>);

impl Late {
    /// Does `work` for `folder` on a thread of its own and waits for `limit` at most. `None`: that was not
    /// enough, or is known not to be since the last time. `work` gets a flag that says when to stop.
    /// Not a blocking thread of tokio's: those are waited for when the daemon ends.
    pub fn run<T: Send + 'static>(
        &self,
        folder: &Path,
        limit: Duration,
        work: impl FnOnce(Arc<AtomicBool>) -> T + Send + 'static,
    ) -> Option<T> {
        if self.folders().contains(folder) {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel(1);
        let at_work = AtWork(self.clone(), folder.to_owned());
        let its = stop.clone();
        let thread = std::thread::Builder::new().name("folder".into());
        thread
            .spawn(move || {
                // Goes after `tx`, also when the work panics: while that is there, this is too.
                let _at_work = at_work;
                let tx = tx;
                let _ = tx.send(work(its));
            })
            .ok()?;
        match wait(&rx, limit) {
            Ok(done) => Some(done),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => {
                // It takes the folder out when it is done, so it must not be done before this.
                let mut folders = self.folders();
                let done = rx.try_recv();
                if matches!(done, Err(TryRecvError::Empty)) {
                    stop.store(true, Ordering::Relaxed);
                    folders.insert(folder.to_owned());
                }
                done.ok()
            }
        }
    }

    fn folders(&self) -> MutexGuard<'_, HashSet<PathBuf>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct AtWork(Late, PathBuf);

impl Drop for AtWork {
    fn drop(&mut self) {
        self.0.folders().remove(&self.1);
    }
}

/// The daemon has two threads for all its clients, so another one takes over the tasks of this one.
fn wait<T>(rx: &Receiver<T>, limit: Duration) -> Result<T, RecvTimeoutError> {
    let has_others =
        Handle::try_current().is_ok_and(|h| h.runtime_flavor() == RuntimeFlavor::MultiThread);
    match has_others {
        true => tokio::task::block_in_place(|| rx.recv_timeout(limit)),
        false => rx.recv_timeout(limit),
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
        while late.folders().contains(folder) {
            std::thread::yield_now();
        }
        assert_eq!(late.run(folder, LONG, |_| 3), Some(3));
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
