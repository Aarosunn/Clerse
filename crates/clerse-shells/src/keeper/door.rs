use serde_json::Value;
use std::fs::{File, TryLockError};
use std::io::Read;
use std::path::{Path, PathBuf};

const LONGEST_NOTE: u64 = 64 * 1024;

pub(super) struct Door {
    database: PathBuf,
}

impl Door {
    pub(super) fn of(folder: &Path) -> Self {
        Self {
            database: folder.join("canvas.db"),
        }
    }

    pub(super) fn is_holder(&self, pid: Option<i32>) -> bool {
        pid.is_some_and(|pid| pid > 0 && self.holder() == Some(pid))
    }

    fn holder(&self) -> Option<i32> {
        let database = self.database.canonicalize();
        let mut lock = database
            .unwrap_or_else(|_| self.database.clone())
            .into_os_string();
        lock.push(".lock");
        let lock = File::open(lock).ok()?;
        match lock.try_lock_shared() {
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(_)) => return None,
            Ok(()) => {
                let _closing_gives_it_back_too = lock.unlock();
                return None;
            }
        }
        let mut note = vec![];
        lock.take(LONGEST_NOTE).read_to_end(&mut note).ok()?;
        let note: Value = serde_json::from_slice(&note).ok()?;
        note["pid"].as_i64()?.try_into().ok()
    }
}
