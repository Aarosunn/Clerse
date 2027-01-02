use super::{No, Old, RELEASE, failed};
use crate::bridge;
use clerse_protocol::{
    Call, DaemonVersion, ErrorCode, Held, NoBridge, Outcome, PROTOCOL, Request, RpcError,
    ServerMsg, encode, holder, release,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, retry_on_intr};
use rustix::process::{Pid, PidfdFlags, pidfd_open};
use serde_json::Value;
use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

const ANSWER_WAIT: Duration = Duration::from_secs(20);
const STOP_WAIT: Duration = Duration::from_secs(30);
const ID: u64 = 1;

pub(super) struct Running {
    daemon: BufReader<UnixStream>,
    key: String,
    socket: PathBuf,
    process: OwnedFd,
    pub(super) version: DaemonVersion,
}

impl Running {
    pub(super) fn find(db: &Path) -> Result<Option<Running>, String> {
        let (mut daemon, key) = match bridge::way_in(db) {
            Ok(found) => found,
            Err((NoBridge::NoDaemon, _)) => return Ok(None),
            Err((_, why)) => return Err(why),
        };
        let no = failed("ask the daemon that runs there");
        let limit = daemon.get_ref().set_read_timeout(Some(ANSWER_WAIT));
        limit.map_err(&no)?;
        let version = version(&mut daemon, &key).map_err(&no)?;
        let Ok(Held::By(by)) = holder(db) else {
            return Err("Clerse there is just ending or starting. Try again.".into());
        };
        let process = process(version.pid).map_err(|e| no(e.into()))?;
        Ok(Some(Running {
            daemon,
            key,
            socket: by.socket,
            process,
            version,
        }))
    }

    pub(super) fn against_ours(&self) -> Ordering {
        let theirs = (self.version.protocol, release(&self.version.version));
        theirs.cmp(&(PROTOCOL, release(RELEASE)))
    }

    pub(super) fn old(&self) -> Option<Old> {
        let program = first_word_of_the_command_line(self.version.pid)?;
        (program.is_absolute() && program.is_file()).then(|| Old {
            program,
            socket: self.socket.clone(),
        })
    }

    pub(super) fn stop(mut self, force: bool) -> Result<(), No> {
        let no = failed("end the old version there");
        match ask(&mut self.daemon, Call::DaemonStop { force }).map_err(&no)? {
            Ok(_) => {}
            Err(e) if e.code == ErrorCode::Busy => {
                let now = version(&mut self.daemon, &self.key).map_err(&no)?;
                return Err(No::Busy(now.work));
            }
            Err(e) => return Err(no(io::Error::other(e.message)).into()),
        }
        drop(self.daemon);
        match has_ended(&self.process, STOP_WAIT) {
            true => Ok(()),
            false => Err(no(io::Error::other("it was told to stop and still runs")).into()),
        }
    }
}

fn first_word_of_the_command_line(pid: u32) -> Option<PathBuf> {
    let words = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let first = words.split(|b| *b == 0).next()?;
    Some(OsStr::from_bytes(first).into())
}

pub(super) fn process(pid: u32) -> Result<OwnedFd, Errno> {
    let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
    pidfd_open(pid.ok_or(Errno::SRCH)?, PidfdFlags::empty())
}

pub(super) fn has_ended(process: &OwnedFd, limit: Duration) -> bool {
    let limit = Timespec::try_from(limit).ok();
    let mut end = [PollFd::new(process, PollFlags::IN)];
    retry_on_intr(|| poll(&mut end, limit.as_ref())) == Ok(1)
}

pub(super) fn version(daemon: &mut BufReader<UnixStream>, key: &str) -> io::Result<DaemonVersion> {
    let asks = Call::DaemonVersion {
        key: Some(key.to_owned()),
        tells_user: false,
        client: None,
        lean: false,
    };
    let answer = ask(daemon, asks)?.map_err(|e| io::Error::other(e.message))?;
    Ok(serde_json::from_value(answer)?)
}

fn ask(daemon: &mut BufReader<UnixStream>, call: Call) -> io::Result<Result<Value, RpcError>> {
    let asked = encode(&Request {
        id: ID,
        call,
        once: None,
    });
    daemon.get_mut().write_all(asked.as_bytes())?;
    let mut line = String::new();
    loop {
        line.clear();
        if daemon.read_line(&mut line)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        if let Ok(ServerMsg::Response(answer)) = serde_json::from_str(&line)
            && answer.id == ID
        {
            return Ok(match answer.outcome {
                Outcome::Result(answer) => Ok(answer),
                Outcome::Error(e) => Err(e),
            });
        }
    }
}
