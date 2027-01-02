use super::running::{has_ended, process, version};
use super::teller::Teller;
use super::{failed, remove_if_there};
use crate::bridge::Changes;
use clerse_protocol::{DaemonVersion, clerse_home, key_path, read_key};
use rustix::process::{Signal, pidfd_send_signal, setsid};
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const ANSWER_WAIT: Duration = Duration::from_secs(60);
const LONGEST_UPGRADE: Duration = Duration::from_secs(25 * 60);
const END_WAIT: Duration = Duration::from_secs(20);

pub(super) struct Start<'a> {
    pub(super) program: &'a Path,
    pub(super) data: &'a Path,
    pub(super) socket: &'a Path,
}

struct Started<'a> {
    child: Child,
    process: OwnedFd,
    changes: Changes,
    socket: &'a Path,
    note: &'a Path,
}

impl Start<'_> {
    pub(super) fn run(&self, tell: &Teller) -> Result<DaemonVersion, String> {
        tell.doing("Starting Clerse");
        let note = self.data.join("clerse.sock.start.install");
        let no = failed("start there");
        let changes = Changes::new();
        for file in [self.socket, &note] {
            changes.watch(file.parent().unwrap_or(file));
        }
        let mut child = self.spawn(&note).map_err(&no)?;
        let process = match process(child.id()) {
            Ok(process) => process,
            Err(e) => {
                let _ = child.kill().and_then(|()| child.wait());
                return Err(no(e.into()));
            }
        };
        let mut started = Started {
            child,
            process,
            changes,
            socket: self.socket,
            note: &note,
        };
        let answer = started.answer(tell);
        if answer.is_err() {
            started.end();
        }
        let _ = remove_if_there(&note);
        answer
    }

    fn spawn(&self, note: &Path) -> io::Result<Child> {
        let private = |mut open: OpenOptions, path: PathBuf| -> io::Result<File> {
            open.create(true).mode(0o600).open(path)
        };
        let mut anew = OpenOptions::new();
        anew.write(true).truncate(true);
        private(anew, note.to_owned())?;
        let mut adds = OpenOptions::new();
        adds.read(true).append(true);
        let log = private(adds, self.data.join("daemon.log"))?;
        let mut daemon = Command::new(self.program);
        let of_ssh = std::env::vars_os().map(|(name, _)| name);
        for name in of_ssh.filter(|name| name.as_encoded_bytes().starts_with(b"SSH_")) {
            daemon.env_remove(name);
        }
        daemon
            .env("CLERSE_HOME", clerse_home())
            .env("CLERSE_DATA_DIR", self.data)
            .env("CLERSE_SOCKET", self.socket)
            .env("CLERSE_START_NOTE", note)
            .current_dir(self.data)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        // SAFETY: after the fork only setsid(2), which signal-safety(7) allows.
        unsafe { daemon.pre_exec(|| Ok(setsid().map(drop)?)) }.spawn()
    }
}

impl Started<'_> {
    fn answer(&mut self, tell: &Teller) -> Result<DaemonVersion, String> {
        let begun = Instant::now();
        let mut until = begun + ANSWER_WAIT;
        loop {
            if let Some(version) = self.version(until) {
                return Ok(version);
            }
            let says = self.says();
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(says.unwrap_or_else(|| format!("it ended at once ({status})")));
            }
            if let Some(says) = &says {
                tell.doing(says);
            }
            if self.changes.wait_or(Some(&self.process), until) {
                continue;
            }
            if says.is_none() || begun.elapsed() > LONGEST_UPGRADE {
                return Err("it does not answer".into());
            }
            until = Instant::now() + ANSWER_WAIT;
        }
    }

    fn version(&self, until: Instant) -> Option<DaemonVersion> {
        let daemon = UnixStream::connect(self.socket).ok()?;
        let left = until.saturating_duration_since(Instant::now());
        daemon.set_read_timeout(Some(left)).ok()?;
        let key = read_key(&key_path(self.socket)).ok()?;
        let version = version(&mut BufReader::new(daemon), &key).ok()?;
        (version.pid == self.child.id()).then_some(version)
    }

    fn says(&self) -> Option<String> {
        let text = std::fs::read(self.note).ok()?;
        let text = String::from_utf8_lossy(&text).trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

    fn end(mut self) {
        for signal in [Signal::TERM, Signal::KILL] {
            let _ = pidfd_send_signal(&self.process, signal);
            if has_ended(&self.process, END_WAIT) {
                break;
            }
        }
        let _ = self.child.wait();
    }
}
