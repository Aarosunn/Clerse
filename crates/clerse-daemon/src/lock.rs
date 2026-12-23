//! The locks that keep two daemons apart: one beside the socket (`communication::socket::claim`),
//! one beside the database ([`claim_data`]).

use serde_json::{Value, json};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::net::UnixStream;

pub(crate) const HOLDER_WAIT: Duration = Duration::from_secs(10);

/// Take the exclusive lock on `<path>.lock`; whoever gets the file keeps it for as long as it uses
/// `path`. `None`: a daemon has it that answers on `socket()`, or that neither answers nor lets go
/// within [`HOLDER_WAIT`].
pub(crate) async fn take(
    path: &Path,
    socket: impl Fn() -> Option<PathBuf>,
) -> io::Result<Option<File>> {
    // Never removed: unlinking a lock file lets two daemons lock different inodes.
    let lock_path = lock_path(path);
    let lock = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| named(&lock_path, e))?;
    let until = tokio::time::Instant::now() + HOLDER_WAIT;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(named(&lock_path, e)),
        }
        let answers = match socket() {
            Some(socket) => UnixStream::connect(socket).await.is_ok(),
            None => false,
        };
        if answers || tokio::time::Instant::now() > until {
            return Ok(None);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The claim holds for as long as the caller keeps the file.
pub(crate) async fn claim_data(db: &Path, socket: &Path) -> io::Result<File> {
    let db = db.canonicalize().unwrap_or_else(|_| db.to_owned());
    let holder = || {
        let text = std::fs::read_to_string(lock_path(&db)).ok()?;
        serde_json::from_str::<Value>(&text).ok()
    };
    let its_socket = |h: &Value| h["socket"].as_str().map(PathBuf::from);
    let Some(mut lock) = take(&db, || its_socket(&holder()?)).await? else {
        let has_it = format!("already has {} open", db.display());
        let who = holder().and_then(|h| Some((h["pid"].as_u64()?, its_socket(&h)?)));
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            match who {
                Some((pid, socket)) => format!(
                    "another clerse-daemon (process {pid}, socket {socket}) {has_it}: use that one \
                     (start Clerse with CLERSE_SOCKET={socket}), or stop it first (`kill {pid}`)",
                    socket = socket.display()
                ),
                None => format!(
                    "another clerse-daemon {has_it}: stop it first (`pkill -x clerse-daemon`)"
                ),
            },
        ));
    };
    let socket = std::path::absolute(socket).unwrap_or_else(|_| socket.to_owned());
    let me = json!({"pid": std::process::id(), "socket": socket.to_string_lossy()});
    let _ = (lock.set_len(0)).and_then(|()| lock.write_all(me.to_string().as_bytes()));
    Ok(lock)
}

fn lock_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".lock");
    p.into()
}

pub(crate) fn named(path: &Path, e: io::Error) -> io::Error {
    let todo = match e.kind() {
        io::ErrorKind::PermissionDenied => {
            ". Give your account the right to read and write it, then try again."
        }
        io::ErrorKind::StorageFull => ". Make room on that disk, then try again.",
        _ => "",
    };
    io::Error::new(
        e.kind(),
        format!("Clerse can't use {}: {e}{todo}", path.display()),
    )
}
