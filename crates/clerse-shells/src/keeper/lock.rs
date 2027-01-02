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
use std::sync::mpsc::{Sender, channel};
use std::thread::Builder;
use std::time::{Duration, Instant};

pub(super) const SOCKET: &str = "shells.sock";
const LOCK: &str = "shells.lock";
const START_LOCK: &str = "shells.start.lock";
pub(super) const FIRST_ONE_WAIT: Duration = Duration::from_secs(10);
const LONGEST_SOCKET_PATH: usize = 107;
const ONLY_THE_USER: Mode = Mode::from_raw_mode(0o177);

enum Heard {
    Locked(io::Result<File>),
    Answer,
}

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

pub(super) fn one_start_at_a_time(folder: &Path, until: Instant) -> io::Result<File> {
    let path = folder.join(START_LOCK);
    let lock = open(&path)?;
    if is_free(&lock, &path)? {
        return Ok(lock);
    }
    let (tells, heard) = channel();
    once_locked(lock, tells)?;
    match heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(Heard::Locked(lock)) => lock.map_err(|e| cannot_use(&path, &e)),
        Ok(Heard::Answer) | Err(_) => Err(gives_up("Another start holds", &path, "does not end")),
    }
}

pub(super) fn take(folder: &Path, socket: &Path, until: Instant) -> io::Result<Option<File>> {
    let path = folder.join(LOCK);
    let lock = open(&path)?;
    if is_free(&lock, &path)? {
        return Ok(Some(lock));
    }
    let (tells, heard) = channel();
    once_locked(lock, tells.clone())?;
    once_answered(socket.to_owned(), tells)?;
    match heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(Heard::Locked(lock)) => lock.map(Some).map_err(|e| cannot_use(&path, &e)),
        Ok(Heard::Answer) => Ok(None),
        Err(_) => Err(gives_up("Another process holds", &path, "does not answer")),
    }
}

fn open(path: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| cannot_use(path, &e))
}

fn is_free(lock: &File, path: &Path) -> io::Result<bool> {
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(cannot_use(path, &e)),
    }
}

fn once_locked(lock: File, tells: Sender<Heard>) -> io::Result<()> {
    Builder::new().spawn(move || {
        let lock = lock.lock().map(|()| lock);
        let _nobody_waits_any_more = tells.send(Heard::Locked(lock));
    })?;
    Ok(())
}

fn once_answered(socket: PathBuf, tells: Sender<Heard>) -> io::Result<()> {
    Builder::new().spawn(move || {
        if answers(&socket) {
            let _nobody_waits_any_more = tells.send(Heard::Answer);
        }
    })?;
    Ok(())
}

fn gives_up(who: &str, path: &Path, what: &str) -> io::Error {
    io::Error::other(format!("{who} {} and {what}.", path.display()))
}

pub(super) fn is_taken_with(lock: &File, folder: &Path) -> io::Result<bool> {
    let (given, there) = (lock.metadata()?, std::fs::metadata(folder.join(LOCK))?);
    let is_the_same = (given.dev(), given.ino()) == (there.dev(), there.ino());
    Ok(is_the_same && lock.try_lock().is_ok())
}

fn answers(socket: &Path) -> bool {
    let hello = Request {
        id: 1,
        call: Call::Hello {},
    };
    let asks = || {
        let mut other = UnixStream::connect(socket)?;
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
