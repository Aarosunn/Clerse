use crate::DB_FILE;
use clerse_protocol::{BRIDGE, BridgeLine, BridgeSays, Held, NoBridge, holder, lock_path};
use serde_json::json;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const INSTALLED: &str = ".local/lib/clerse";
const ANSWER_WAIT: Duration = Duration::from_secs(5);
pub(crate) const BUILD_LEN: usize = 16;
const AT_ONCE: usize = 64 * 1024;

type Daemon = (BufReader<UnixStream>, String);
type No = (NoBridge, String);

pub fn connect() -> ExitCode {
    let done = match way_in(&data_folder().join(DB_FILE)) {
        Ok((daemon, key)) => say(BridgeSays::Key { key }).and_then(|()| pass_on(daemon)),
        Err((no, why)) => say(BridgeSays::No { no, why }),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn data_folder() -> PathBuf {
    let home = directories::BaseDirs::new();
    let link = home.map(|dirs| dirs.home_dir().join(INSTALLED).join("data"));
    (link.filter(|link| link.is_symlink())).unwrap_or_else(clerse_protocol::data_dir)
}

pub(crate) fn build() -> Option<String> {
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?.file_name()?.to_str()?;
    is_build(folder).then(|| folder.to_owned())
}

pub(crate) fn is_build(name: &str) -> bool {
    let is_digit = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    name.len() == BUILD_LEN && name.bytes().all(is_digit)
}

fn say(says: BridgeSays) -> io::Result<()> {
    let line = BridgeLine {
        clerse_bridge: BRIDGE,
        release: env!("CARGO_PKG_VERSION").to_owned(),
        build: build(),
        says,
    };
    let mut line = serde_json::to_string(&line)?;
    line.push('\n');
    let mut out = io::stdout().lock();
    out.write_all(line.as_bytes())?;
    out.flush()
}

pub(crate) fn way_in(db: &Path) -> Result<Daemon, No> {
    let until = Instant::now() + ANSWER_WAIT;
    let no_answer = |why| (NoBridge::NoAnswer, why);
    let changes = Changes::new();
    let real = db.canonicalize().unwrap_or_else(|_| db.to_owned());
    changes.watch(&lock_path(&real));
    loop {
        let held = holder(db).map_err(|e| no_answer(format!("Clerse can't be looked for: {e}")))?;
        let who = match held {
            Held::Free => {
                let why = format!(
                    "Clerse does not run there: nothing has {} open",
                    db.display()
                );
                return Err((NoBridge::NoDaemon, why));
            }
            Held::NotNamedYet => "it is just starting".to_owned(),
            Held::By(by) => {
                by.socket.parent().inspect(|folder| changes.watch(folder));
                if let Some(daemon) = answers(&by.socket, until) {
                    return Ok((daemon, key_of(&by.socket)?));
                }
                format!("process {}", by.pid)
            }
        };
        if !changes.wait(until) {
            let why = format!("Clerse runs there, but does not answer ({who}).");
            return Err(no_answer(why));
        }
    }
}

fn key_of(socket: &Path) -> Result<String, No> {
    let path = clerse_protocol::key_path(socket);
    clerse_protocol::read_key(&path).map_err(|e| {
        let why = format!(
            "The key of Clerse there can't be read: {}: {e}",
            path.display()
        );
        (NoBridge::NoKey, why)
    })
}

fn answers(socket: &Path, until: Instant) -> Option<BufReader<UnixStream>> {
    let (answered, answer) = channel();
    let socket = socket.to_owned();
    std::thread::spawn(move || answered.send(asked(&socket).ok()));
    answer.recv_timeout(left(until)).ok()?
}

fn asked(socket: &Path) -> io::Result<BufReader<UnixStream>> {
    let mut daemon = BufReader::with_capacity(AT_ONCE, UnixStream::connect(socket)?);
    let without_key = json!({"id": 0, "method": "daemon.version", "params": {}});
    (daemon.get_mut()).write_all(format!("{without_key}\n").as_bytes())?;
    match daemon.read_until(b'\n', &mut vec![])? {
        0 => Err(io::ErrorKind::UnexpectedEof.into()),
        _ => Ok(daemon),
    }
}

fn pass_on(daemon: BufReader<UnixStream>) -> io::Result<()> {
    let to = daemon.get_ref().try_clone()?;
    let from = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    std::thread::spawn(move || {
        let _ = copy_without_splice(BufReader::with_capacity(AT_ONCE, from), &to);
        to.shutdown(Shutdown::Write)
    });
    let out = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    copy_without_splice(daemon, out)
}

fn copy_without_splice(mut from: impl BufRead, mut to: impl Write) -> io::Result<()> {
    loop {
        let got = from.fill_buf()?;
        if got.is_empty() {
            return Ok(());
        }
        to.write_all(got)?;
        let n = got.len();
        from.consume(n);
    }
}

fn left(until: Instant) -> Duration {
    until.saturating_duration_since(Instant::now())
}

#[cfg(target_os = "linux")]
pub(crate) use changes::Changes;

#[cfg(target_os = "linux")]
mod changes {
    use super::{Instant, Path, left};
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
    use std::os::fd::OwnedFd;

    pub(crate) struct Changes(Option<OwnedFd>);

    impl Changes {
        pub(crate) fn new() -> Changes {
            Changes(inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok())
        }

        pub(crate) fn watch(&self, path: &Path) {
            let of =
                WatchFlags::MODIFY | WatchFlags::ATTRIB | WatchFlags::CREATE | WatchFlags::MOVED_TO;
            if let Some(events) = &self.0 {
                let _ = inotify::add_watch(events, path, of);
            }
        }

        pub(super) fn wait(&self, until: Instant) -> bool {
            self.wait_or(None, until)
        }

        pub(crate) fn wait_or(&self, other: Option<&OwnedFd>, until: Instant) -> bool {
            let Some(events) = &self.0 else { return false };
            let left = left(until);
            let Ok(limit) = Timespec::try_from(left) else {
                return false;
            };
            let all = [Some(events), other].into_iter().flatten();
            let mut all: Vec<_> = all.map(|fd| PollFd::new(fd, PollFlags::IN)).collect();
            let changed = !left.is_zero() && matches!(poll(&mut all, Some(&limit)), Ok(1..));
            let mut seen = [0; 4096];
            while changed && rustix::io::read(events, &mut seen).is_ok_and(|n| n > 0) {}
            changed
        }
    }
}

#[cfg(not(target_os = "linux"))]
struct Changes;

#[cfg(not(target_os = "linux"))]
impl Changes {
    fn new() -> Changes {
        Changes
    }

    fn watch(&self, _: &Path) {}

    fn wait(&self, _: Instant) -> bool {
        false
    }
}
