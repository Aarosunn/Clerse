use rustix::io::retry_on_intr;
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, getpid, getppid, kill_process_group, setsid, waitid,
};
use std::io::{self, ErrorKind, Read};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

const THE_BRIDGE: &str = r#"exec "$HOME/.local/lib/clerse/current/clerse-daemon" connect"#;
const OPTIONS: [&str; 12] = [
    "BatchMode=yes",
    "StrictHostKeyChecking=yes",
    "ConnectTimeout=10",
    "ServerAliveInterval=5",
    "ServerAliveCountMax=2",
    "ClearAllForwardings=yes",
    "PermitLocalCommand=no",
    "ControlMaster=no",
    "ControlPath=none",
    "RemoteCommand=none",
    "GSSAPIDelegateCredentials=no",
    "Compression=yes",
];
const OPTIONS_SINCE_8_7: [&str; 3] = [
    "StdinNull=no",
    "SessionType=default",
    "ForkAfterAuthentication=no",
];
const MOST_SAID: usize = 16 * 1024;
const PATIENCE: Duration = Duration::from_secs(1);

pub(super) type Version = (u32, u32);

pub(super) fn version(mut ssh: Command) -> Option<Version> {
    let said = ssh.arg("-V").stdin(Stdio::null()).output().ok()?;
    version_in(&String::from_utf8_lossy(&said.stderr))
}

pub(super) fn version_in(said: &str) -> Option<Version> {
    let number = said.split_once("OpenSSH_")?.1;
    let end = number.find(|c: char| !c.is_ascii_digit() && c != '.');
    let number = &number[..end.unwrap_or(number.len())];
    let (major, minor) = number.split_once('.')?;
    let minor = minor.split('.').next()?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Our options reach no second `ssh` that this one starts for a jump host; its environment and its
/// session do.
pub(super) fn to_the_bridge(mut ssh: Command, name: &str, version: Option<Version>) -> Command {
    ssh.args(["-T", "-a", "-x", "-e", "none"]);
    let newer: &[&str] = match version >= Some((8, 7)) {
        true => &OPTIONS_SINCE_8_7,
        false => &[],
    };
    for option in OPTIONS.iter().chain(newer) {
        ssh.args(["-o", option]);
    }
    ssh.args(["--", name, THE_BRIDGE]);
    ssh.env("SSH_ASKPASS_REQUIRE", "never");
    if version < Some((8, 4)) {
        ssh.env_remove("SSH_ASKPASS").env_remove("DISPLAY");
    }
    ssh
}

pub(super) struct Running {
    ours: UnixStream,
    session: Pid,
    now: Mutex<Now>,
    changed: Condvar,
}

#[derive(Default)]
struct Now {
    ended: Option<Option<i32>>,
    said: Vec<u8>,
    has_said_all: bool,
}

/// Dropped, it ends its `ssh` without holding up the one who drops it.
pub(in crate::app::client) struct Line(Arc<Running>);

impl Line {
    pub(super) fn start(mut ssh: Command) -> io::Result<(Line, UnixStream)> {
        let (ours, theirs) = UnixStream::pair()?;
        let kept = ours.try_clone()?;
        ssh.stdin(OwnedFd::from(theirs.try_clone()?));
        ssh.stdout(OwnedFd::from(theirs));
        ssh.stderr(Stdio::piped());
        end_with_us(&mut ssh);
        let mut child = on_a_thread_that_stays(ssh)?;
        let said = child.stderr.take();
        let running = Arc::new(Running {
            ours: kept,
            session: Pid::from_child(&child),
            now: Mutex::default(),
            changed: Condvar::new(),
        });
        let (listens, waits) = (running.clone(), running.clone());
        std::thread::spawn(move || listens.listen(said));
        std::thread::spawn(move || waits.reap(child));
        Ok((Line(running), ours))
    }

    pub(super) fn running(&self) -> Arc<Running> {
        self.0.clone()
    }

    pub(in crate::app::client) fn end(&self) {
        self.0.end();
    }

    pub(super) fn end_and_why(&self) -> (Option<i32>, String) {
        if !self.0.within(|now| now.ended.is_some()) {
            self.0.end();
        }
        self.0.within(|now| now.has_said_all);
        let now = self.0.now();
        let said = String::from_utf8_lossy(&now.said).into_owned();
        (now.ended.flatten(), said)
    }

    #[cfg(test)]
    pub(in crate::app::client) fn process(&self) -> Pid {
        self.0.session
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        if self.0.now().ended.is_none() {
            let running = self.0.clone();
            std::thread::spawn(move || running.end());
        }
    }
}

impl Running {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn within(&self, is: impl Fn(&Now) -> bool) -> bool {
        let waited = (self.changed).wait_timeout_while(self.now(), PATIENCE, |now| !is(now));
        is(&waited.unwrap_or_else(PoisonError::into_inner).0)
    }

    pub(super) fn end(&self) {
        let _ = self.ours.shutdown(Shutdown::Write);
        for signal in [Signal::TERM, Signal::KILL] {
            if self.within(|now| now.ended.is_some()) {
                return;
            }
            let now = self.now();
            if now.ended.is_none() {
                let _ = kill_process_group(self.session, signal);
            }
        }
        self.within(|now| now.ended.is_some());
    }

    fn listen(&self, said: Option<impl Read>) {
        let mut chunk = [0; 4096];
        let mut said = said;
        while let Some(from) = &mut said {
            match from.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let mut now = self.now();
                    now.said.extend_from_slice(&chunk[..n]);
                    let too_much = now.said.len().saturating_sub(MOST_SAID);
                    now.said.drain(..too_much);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        self.now().has_said_all = true;
        self.changed.notify_all();
    }

    /// The process is reaped under the lock that [`Running::end`] signals under: until then no other
    /// process can have its number.
    fn reap(&self, mut ssh: Child) {
        let ended = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        let _ = retry_on_intr(|| waitid(WaitId::Pid(self.session), ended));
        let mut now = self.now();
        let _ = kill_process_group(self.session, Signal::TERM);
        now.ended = Some(ssh.wait().ok().and_then(|status| status.code()));
        drop(now);
        self.changed.notify_all();
    }
}

fn end_with_us(ssh: &mut Command) {
    let us = getpid();
    let in_its_own_session = move || {
        setsid()?;
        #[cfg(target_os = "linux")]
        rustix::process::set_parent_process_death_signal(Some(Signal::TERM))?;
        let is_orphan = getppid() != Some(us);
        match is_orphan {
            true => Err(ErrorKind::BrokenPipe.into()),
            false => Ok(()),
        }
    };
    // SAFETY: after the fork only system calls, and nothing is allocated (signal-safety(7)).
    unsafe { ssh.pre_exec(in_its_own_session) };
}

/// Linux sends the signal of [`end_with_us`] when the thread ends that started the process, not when
/// the program does.
fn on_a_thread_that_stays(ssh: Command) -> io::Result<Child> {
    type Job = (Command, Sender<io::Result<Child>>);
    static STARTER: OnceLock<Sender<Job>> = OnceLock::new();
    let starter = STARTER.get_or_init(|| {
        let (starter, jobs) = channel::<Job>();
        std::thread::spawn(move || {
            for (mut ssh, started) in jobs {
                let child = ssh.spawn();
                drop(ssh);
                let _ = started.send(child);
            }
        });
        starter
    });
    let gone = || io::Error::other("the thread that starts ssh is gone");
    let (started, child) = channel();
    starter.send((ssh, started)).map_err(|_| gone())?;
    child.recv().map_err(|_| gone())?
}
