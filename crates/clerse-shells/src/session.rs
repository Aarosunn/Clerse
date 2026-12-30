use crate::pty;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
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
    Ok(poll(&mut ended, Some(&Timespec::default()))? > 0)
}

struct Member {
    pid: Pid,
    is_stopped: bool,
}

fn members(leader: Pid) -> io::Result<Vec<Member>> {
    let mut found = vec![];
    for entry in std::fs::read_dir("/proc")? {
        let pid = entry?.file_name().to_str().and_then(|n| n.parse().ok());
        if let Some(pid) = pid.and_then(Pid::from_raw) {
            found.extend(member(pid, leader)?);
        }
    }
    Ok(found)
}

fn member(pid: Pid, leader: Pid) -> io::Result<Option<Member>> {
    let stat = match std::fs::read(format!("/proc/{pid}/stat")) {
        Err(e) if is_gone(&e) => return Ok(None),
        stat => stat?,
    };
    let (state, session) = state_and_session(&stat)
        .ok_or_else(|| io::Error::other(format!("/proc/{pid}/stat cannot be understood")))?;
    let is_stopped = state == "T";
    Ok((session == leader.as_raw_pid()).then_some(Member { pid, is_stopped }))
}

fn state_and_session(stat: &[u8]) -> Option<(&str, i32)> {
    let name_end = stat.iter().rposition(|&b| b == b')')?;
    let rest = std::str::from_utf8(&stat[name_end + 1..]).ok()?;
    let mut fields = rest.split_ascii_whitespace();
    Some((fields.next()?, fields.nth(2)?.parse().ok()?))
}

pub(crate) fn living(leader: Pid) -> io::Result<Vec<Process>> {
    let mut found = vec![];
    for Member { pid, .. } in members(leader)? {
        let process = match Process::find(pid) {
            Err(e) if is_gone(&e) => continue,
            process => process?,
        };
        let is_still_the_same = member(pid, leader)?.is_some();
        if is_still_the_same && !process.has_ended()? {
            found.push(process);
        }
    }
    Ok(found)
}

pub(crate) fn has_stopped_job(leader: Pid) -> io::Result<bool> {
    Ok(members(leader)?.iter().any(|m| m.is_stopped))
}

fn is_gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || Errno::from_io_error(e) == Some(Errno::SRCH)
}
