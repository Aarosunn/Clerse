#![cfg(target_os = "linux")]

mod before;
mod pty;
mod session;
mod shown;

use pty::Pty;
use rustix::io::{Errno, retry_on_intr};
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, WaitIdStatus, waitid};
use rustix::termios::tcgetpgrp;
use session::Process;
pub use shown::*;
use std::ffi::OsString;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::Arc;
use std::{fmt, io};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::sync::Mutex;
use tokio::time::{Duration, Instant, timeout_at};

const CLOSE_LIMIT: Duration = Duration::from_secs(3);
const READ_BYTES: usize = 4096;
const NO_FOREGROUND: Errno = Errno::OPNOTSUPP;
const LINUX_HOLDS_UNREAD_AT_MOST: usize = 64 * 1024;

pub struct Start {
    pub program: PathBuf,
    pub folder: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    pub size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

#[derive(PartialEq, Eq)]
pub enum Shown {
    Bytes(Vec<u8>),
    End(Exit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
}

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(f, "Bytes({} bytes)", bytes.len()),
            Self::End(exit) => write!(f, "End({exit:?})"),
        }
    }
}

pub struct Shell(Arc<Terminal>);

pub struct Output {
    terminal: Arc<Terminal>,
    stage: Stage,
}

#[derive(Clone, Copy)]
enum Stage {
    Runs,
    Ended { unread: usize },
    Told,
}

struct Terminal {
    main: AsyncFd<OwnedFd>,
    _shell_side_held_open: OwnedFd,
    typing: Mutex<()>,
    process: Process,
    leader: Unreaped,
}

struct Unreaped(Child);

impl Unreaped {
    fn pid(&self) -> Pid {
        Pid::from_child(&self.0)
    }

    fn exit(&self) -> io::Result<Exit> {
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        let status = retry_on_intr(|| waitid(WaitId::Pid(self.pid()), look))?;
        let code = status.as_ref().and_then(WaitIdStatus::exit_status);
        let signal = status.as_ref().and_then(WaitIdStatus::terminating_signal);
        (code.map(Exit::Code))
            .or(signal.map(Exit::Signal))
            .ok_or_else(|| io::Error::other("the shell ended without a code or a signal"))
    }
}

impl Drop for Unreaped {
    fn drop(&mut self) {
        if let Err(e) = self.0.kill().and_then(|()| self.0.wait()) {
            eprintln!("clerse-shells: a shell could not be ended: {e}");
        }
    }
}

pub fn open(start: &Start) -> io::Result<(Shell, Output)> {
    open_with_args(start, &[])
}

pub fn open_with_args(start: &Start, args: &[String]) -> io::Result<(Shell, Output)> {
    let pty = Pty::open(start.size)?;
    let leader = Unreaped(pty.spawn(start, args)?);
    let terminal = Arc::new(Terminal {
        main: pty::watch(pty.main)?,
        _shell_side_held_open: pty.shell_side,
        typing: Mutex::new(()),
        process: Process::find(leader.pid())?,
        leader,
    });
    let output = Output {
        terminal: terminal.clone(),
        stage: Stage::Runs,
    };
    Ok((Shell(terminal), output))
}

pub fn watch(handle: OwnedFd) -> io::Result<AsyncFd<OwnedFd>> {
    pty::watch(handle)
}

pub fn clean_in_its_own_session(command: &mut Command) {
    pty::clean_in_its_own_session(command, pty::Terminal::None);
}

impl Shell {
    pub async fn write(&self, bytes: &[u8]) -> io::Result<()> {
        tokio::select! {
            biased;
            ended = self.0.process.ended() => ended.and(Err(io::ErrorKind::BrokenPipe.into())),
            written = self.write_all(bytes) => written,
        }
    }

    async fn write_all(&self, mut bytes: &[u8]) -> io::Result<()> {
        let _typing = self.0.typing.lock().await;
        while !bytes.is_empty() {
            let write = |main: &OwnedFd| Ok(retry_on_intr(|| rustix::io::write(main, bytes))?);
            let taken = self.0.main.async_io(Interest::WRITABLE, write).await?;
            bytes = &bytes[taken..];
        }
        Ok(())
    }

    pub fn printed_and_unread(&self) -> Vec<u8> {
        let mut printed = vec![];
        while printed.len() < LINUX_HOLDS_UNREAD_AT_MOST {
            match read(self.0.main.get_ref(), READ_BYTES) {
                Ok(bytes) if !bytes.is_empty() => printed.extend(bytes),
                _ => break,
            }
        }
        printed
    }

    pub fn resize(&self, size: Size) -> io::Result<()> {
        pty::resize(self.0.main.get_ref(), size)
    }

    pub fn is_busy(&self) -> io::Result<bool> {
        let shell = self.0.leader.pid();
        match tcgetpgrp(self.0.main.get_ref()) {
            Ok(foreground) if foreground == shell => session::has_stopped_job(shell),
            Ok(_) => Ok(true),
            Err(NO_FOREGROUND) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn close(&self) -> io::Result<()> {
        let shell = self.0.leader.pid();
        let limit = Instant::now() + CLOSE_LIMIT;
        while Instant::now() < limit {
            let living = session::living(shell)?;
            if living.is_empty() {
                return Ok(());
            }
            hang_up(&living)?;
            if let Ok(ended) = timeout_at(limit, all_ended(&living)).await {
                ended?;
            }
        }
        loop {
            let living = session::living(shell)?;
            if living.is_empty() {
                return Ok(());
            }
            all_ended(&kill(living)?).await?;
        }
    }
}

fn hang_up(living: &[Process]) -> io::Result<()> {
    for process in living {
        match process.signal(Signal::HUP) {
            Err(e) if is_of_another_user(e) => {}
            sent => sent?,
        }
    }
    Ok(())
}

fn is_of_another_user(refusal: Errno) -> bool {
    refusal == Errno::PERM
}

fn kill(living: Vec<Process>) -> io::Result<Vec<Process>> {
    let mut killed = vec![];
    let mut refused = None;
    for process in living {
        match process.signal(Signal::KILL) {
            Ok(()) => killed.push(process),
            Err(e) => refused = Some(e),
        }
    }
    match refused {
        Some(e) if killed.is_empty() => Err(e.into()),
        _ => Ok(killed),
    }
}

async fn all_ended(processes: &[Process]) -> io::Result<()> {
    for process in processes {
        process.ended().await?;
    }
    Ok(())
}

impl Output {
    pub async fn next(&mut self) -> io::Result<Option<Shown>> {
        let terminal = &*self.terminal;
        loop {
            match self.stage {
                Stage::Runs => {
                    let read = |main: &OwnedFd| read(main, READ_BYTES);
                    tokio::select! {
                        ended = terminal.process.ended() => ended?,
                        bytes = terminal.main.async_io(Interest::READABLE, read) => match bytes {
                            Err(e) if is_hung_up(&e) => terminal.process.ended().await?,
                            bytes => return bytes.map(|b| Some(Shown::Bytes(b))),
                        },
                    }
                    let unread = LINUX_HOLDS_UNREAD_AT_MOST;
                    self.stage = Stage::Ended { unread };
                }
                Stage::Ended { unread } => {
                    match read(terminal.main.get_ref(), unread.min(READ_BYTES)) {
                        Ok(bytes) if !bytes.is_empty() => {
                            let unread = unread - bytes.len();
                            self.stage = Stage::Ended { unread };
                            return Ok(Some(Shown::Bytes(bytes)));
                        }
                        Err(e) if e.kind() != io::ErrorKind::WouldBlock && !is_hung_up(&e) => {
                            return Err(e);
                        }
                        _ => {}
                    }
                    let exit = terminal.leader.exit()?;
                    self.stage = Stage::Told;
                    return Ok(Some(Shown::End(exit)));
                }
                Stage::Told => return Ok(None),
            }
        }
    }
}

fn read(main: &OwnedFd, most: usize) -> io::Result<Vec<u8>> {
    let mut bytes = [0; READ_BYTES];
    let count = retry_on_intr(|| rustix::io::read(main, &mut bytes[..most]))?;
    Ok(bytes[..count].to_vec())
}

fn is_hung_up(e: &io::Error) -> bool {
    Errno::from_io_error(e) == Some(Errno::IO)
}
