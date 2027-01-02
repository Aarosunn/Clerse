use crate::{Size, Start};
use rustix::process::{Pid, ioctl_tiocsctty, setsid};
use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::termios::{InputModes, OptionalActions, Winsize, tcgetattr, tcsetattr, tcsetwinsize};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use tokio::io::unix::AsyncFd;

const LAST_SIGNAL: i32 = 64;

pub(crate) struct Pty {
    pub(crate) main: OwnedFd,
    pub(crate) shell_side: OwnedFd,
}

impl Pty {
    pub(crate) fn open(size: Size) -> io::Result<Self> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let main = openpt(flags)?;
        grantpt(&main)?;
        unlockpt(&main)?;
        rustix::io::ioctl_fionbio(&main, true)?;
        let shell_side = ioctl_tiocgptpeer(&main, flags)?;
        let mut modes = tcgetattr(&shell_side)?;
        modes.input_modes.insert(InputModes::IUTF8);
        tcsetattr(&shell_side, OptionalActions::Now, &modes)?;
        resize(&main, size)?;
        Ok(Self { main, shell_side })
    }

    pub(crate) fn spawn(&self, start: &Start, args: &[String]) -> io::Result<Child> {
        let mut command = Command::new(&start.program);
        command
            .args(args)
            .current_dir(&start.folder)
            .env_clear()
            .envs(start.env.iter().map(|(name, value)| (name, value)))
            .stdin(self.shell_side.try_clone()?)
            .stdout(self.shell_side.try_clone()?)
            .stderr(self.shell_side.try_clone()?);
        clean_in_its_own_session(&mut command, Terminal::IsStdin);
        command.spawn()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Terminal {
    IsStdin,
    None,
}

pub(crate) fn clean_in_its_own_session(command: &mut Command, terminal: Terminal) {
    // SAFETY: after the fork only system calls and what signal-safety(7) allows; `none` is plain memory.
    unsafe {
        command.pre_exec(move || {
            for signal in 1..=LAST_SIGNAL {
                libc::signal(signal, libc::SIG_DFL);
            }
            let mut none = std::mem::zeroed();
            libc::sigemptyset(&raw mut none);
            if libc::sigprocmask(libc::SIG_SETMASK, &raw const none, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let close_at_exec = libc::SYS_close_range;
            let (first, last) = (libc::STDERR_FILENO + 1, libc::c_uint::MAX);
            if libc::syscall(close_at_exec, first, last, libc::CLOSE_RANGE_CLOEXEC) != 0 {
                return Err(io::Error::last_os_error());
            }
            setsid()?;
            match terminal {
                Terminal::IsStdin => Ok(ioctl_tiocsctty(rustix::stdio::stdin())?),
                Terminal::None => Ok(()),
            }
        });
    }
}

pub(crate) fn resize(main: &OwnedFd, size: Size) -> io::Result<()> {
    let size = Winsize {
        ws_col: size.cols,
        ws_row: size.rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    Ok(tcsetwinsize(main, size)?)
}

pub(crate) fn watch(handle: OwnedFd) -> io::Result<AsyncFd<OwnedFd>> {
    // SAFETY: an owned handle stays open, and the same one, until the `AsyncFd` is dropped.
    Ok(unsafe { AsyncFd::register(handle) }?)
}

pub(crate) fn is_in_session(pid: Pid, leader: Pid) -> bool {
    // SAFETY: a plain system call; it gives -1 for a process that is gone.
    unsafe { libc::getsid(pid.as_raw_pid()) == leader.as_raw_pid() }
}
