use crate::pty;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, retry_on_intr};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::io;
use std::os::fd::OwnedFd;
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

pub(crate) struct Process(AsyncFd<OwnedFd>);

impl Process {
    pub(crate) fn find(pid: Pid) -> io::Result<Self> {
        let handle = pidfd_open(pid, PidfdFlags::empty())?;
        Ok(Self(pty::watch(handle)?))
    }

    fn has_ended(&self) -> io::Result<bool> {
        has_ended(self.0.get_ref())
    }

    pub(crate) async fn ended(&self) -> io::Result<()> {
        let look = |handle: &OwnedFd| match has_ended(handle)? {
            true => Ok(()),
            false => Err(io::ErrorKind::WouldBlock.into()),
        };
        self.0.async_io(Interest::READABLE, look).await
    }

    pub(crate) fn signal(&self, signal: Signal) -> Result<(), Errno> {
        match pidfd_send_signal(self.0.get_ref(), signal) {
            Err(Errno::SRCH) => Ok(()),
            sent => sent,
        }
    }
}

fn has_ended(handle: &OwnedFd) -> io::Result<bool> {
    let mut ended = [PollFd::new(handle, PollFlags::IN)];
    Ok(retry_on_intr(|| poll(&mut ended, Some(&Timespec::default())))? > 0)
}

fn others_in_session(leader: Pid) -> io::Result<Vec<Pid>> {
    let mut found = vec![];
    for entry in std::fs::read_dir("/proc")? {
        let pid = entry?.file_name().to_str().and_then(|n| n.parse().ok());
        let others = pid.and_then(Pid::from_raw).filter(|&pid| pid != leader);
        found.extend(others.filter(|&pid| pty::is_in_session(pid, leader)));
    }
    Ok(found)
}

pub(crate) fn living(leader: Pid) -> io::Result<Vec<Process>> {
    let mut found = vec![];
    for pid in std::iter::once(leader).chain(others_in_session(leader)?) {
        let process = match Process::find(pid) {
            Err(e) if is_gone(&e) => continue,
            process => process?,
        };
        let is_still_the_same = pty::is_in_session(pid, leader);
        if is_still_the_same && !process.has_ended()? {
            found.push(process);
        }
    }
    Ok(found)
}

pub(crate) fn has_stopped_job(leader: Pid) -> io::Result<bool> {
    for pid in others_in_session(leader)? {
        if may_be_stopped(pid)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn may_be_stopped(pid: Pid) -> io::Result<bool> {
    match std::fs::read(format!("/proc/{pid}/stat")) {
        Ok(stat) => Ok(state(&stat) == Some(b'T')),
        Err(e) if is_gone(&e) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(true),
        Err(e) => Err(e),
    }
}

fn state(stat: &[u8]) -> Option<u8> {
    let name_end = stat.iter().rposition(|&b| b == b')')?;
    stat[name_end + 1..].trim_ascii_start().first().copied()
}

fn is_gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
        || matches!(Errno::from_io_error(e), Some(Errno::SRCH | Errno::INVAL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_was_just_reaped_counts_as_gone() {
        assert!(is_gone(&Errno::INVAL.into()));
        assert!(is_gone(&Errno::SRCH.into()));
        assert!(is_gone(&Errno::NOENT.into()));
        assert!(!is_gone(&Errno::PERM.into()));
    }
}
