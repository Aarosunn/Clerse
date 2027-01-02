use clerse_protocol::encode;
use clerse_protocol::keeper::{Call, Request};
use rustix::fs::Mode;
use rustix::process::umask;
use std::fs::{File, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

pub(super) const SOCKET: &str = "shells.sock";
const LOCK: &str = "shells.lock";
const FIRST_ONE_WAIT: Duration = Duration::from_secs(10);
const AGAIN: Duration = Duration::from_millis(20);
const LONGEST_SOCKET_PATH: usize = 107;
const ONLY_THE_USER: Mode = Mode::from_raw_mode(0o177);

pub(super) fn socket(folder: &Path) -> io::Result<PathBuf> {
    let socket = folder.join(SOCKET);
    if socket.as_os_str().as_bytes().len() > LONGEST_SOCKET_PATH {
        return Err(io::Error::other(format!(
            "The path {} is too long: a socket's path has {LONGEST_SOCKET_PATH} bytes at most.",
            socket.display()
        )));
    }
    Ok(socket)
}

pub(super) fn take(folder: &Path, socket: &Path) -> io::Result<Option<File>> {
    let path = folder.join(LOCK);
    let lock = File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| cannot_use(&path, &e))?;
    let until = Instant::now() + FIRST_ONE_WAIT;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(cannot_use(&path, &e)),
        }
        if answers(socket, until) {
            return Ok(None);
        }
        if Instant::now() >= until {
            return Err(io::Error::other(format!(
                "Another process holds {} and does not answer.",
                path.display()
            )));
        }
        sleep(AGAIN);
    }
}

pub(super) fn is_taken_with(lock: &File, folder: &Path) -> io::Result<bool> {
    let (given, there) = (lock.metadata()?, std::fs::metadata(folder.join(LOCK))?);
    let is_the_same = (given.dev(), given.ino()) == (there.dev(), there.ino());
    Ok(is_the_same && lock.try_lock().is_ok())
}

fn answers(socket: &Path, until: Instant) -> bool {
    let hello = Request {
        id: 1,
        call: Call::Hello {},
    };
    let asks = || {
        let mut other = UnixStream::connect(socket)?;
        let left = until.saturating_duration_since(Instant::now());
        other.set_read_timeout(Some(left.max(AGAIN)))?;
        other.write_all(encode(&hello).as_bytes())?;
        other.read(&mut [0])
    };
    asks().is_ok_and(|count| count > 0)
}

pub(super) fn listen(socket: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(socket) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(cannot_use(socket, &e)),
        _ => {}
    }
    let before = umask(ONLY_THE_USER);
    let listener = UnixListener::bind(socket);
    umask(before);
    listener.map_err(|e| cannot_use(socket, &e))
}

fn cannot_use(path: &Path, e: &io::Error) -> io::Error {
    io::Error::other(format!("Clerse can't use {}: {e}", path.display()))
}
