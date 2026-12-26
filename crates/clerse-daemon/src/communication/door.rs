use super::socket::{Line, no_request, read_line};
use crate::App;
use crate::drivers::process::descends_from;
use crate::errors::bad_request;
use clerse_protocol::{
    Call, DaemonVersion, ErrorCode, Outcome, PROTOCOL, Request, Response, RpcError, Work, encode,
    key_path,
};
use serde_json::json;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

const MAX_FIRST_LINES: usize = 64 * 1024;
const LOOKS: usize = 3;

const NO_KEY: &str = "Clerse's window opens this socket with a key (daemon.version). An agent works \
                      with Clerse through its tools.";
const WRONG_KEY: &str = "That is not the key of this clerse-daemon. If it stays so, run \
                         `pkill -x clerse-daemon` (it saves and exits): a window starts it again.";
const AGENTS_SHELL: &str = "This program was started by an agent of Clerse, and the socket is for the \
                            window only. An agent works with Clerse through its tools.";

pub(crate) fn secret() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn make_key(socket: &Path) -> io::Result<(PathBuf, String)> {
    let (path, key) = (key_path(socket), secret()?);
    let write = || {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut new = std::fs::OpenOptions::new();
        let mut file = new.write(true).create_new(true).mode(0o600).open(&path)?;
        file.write_all(key.as_bytes())
    };
    write().map_err(|e| crate::lock::named(&path, e))?;
    Ok((path, key))
}

pub(super) fn is_below_us(stream: &UnixStream) -> bool {
    let pid = stream.peer_cred().ok().and_then(|peer| peer.pid());
    let us = std::process::id() as i32;
    let below = |pid| (0..LOOKS).find_map(|_| descends_from(pid, us));
    match pid {
        Some(pid) if pid > 0 && pid != us => below(pid).unwrap_or(true),
        _ => false,
    }
}

pub(super) async fn enter(
    app: &App,
    below: bool,
    rd: &mut BufReader<OwnedReadHalf>,
    wr: &mut OwnedWriteHalf,
) -> Option<String> {
    let mut buf = Vec::new();
    let mut read = 0;
    loop {
        let line = match read_line(rd, &mut buf, MAX_FIRST_LINES - read).await {
            Line::Got(line) => line,
            Line::Eof => return None,
            Line::TooLong => {
                let no = refused(0, bad_request("too much before the key"));
                let _ = wr.write_all(no.as_bytes()).await;
                return None;
            }
        };
        read += line.len();
        if line.trim().is_empty() {
            continue;
        }
        let no = match serde_json::from_str::<Request>(&line) {
            Ok(Request { id, call }) => match judge(app.window_key.as_deref(), below, &call) {
                Ok(true) => return Some(line),
                Ok(false) => locked(id),
                Err(why) => refused(id, RpcError::new(ErrorCode::NotAllowed, why)),
            },
            Err(e) => encode(&no_request(&line, &e)),
        };
        if wr.write_all(no.as_bytes()).await.is_err() {
            return None;
        }
    }
}

fn judge(key: Option<&str>, below: bool, call: &Call) -> Result<bool, &'static str> {
    match call {
        Call::DaemonVersion { key: None } => Ok(false),
        Call::DaemonVersion { .. } if below => Err(AGENTS_SHELL),
        Call::DaemonVersion { key: given } if key.is_some() && given.as_deref() == key => Ok(true),
        Call::DaemonVersion { .. } => Err(WRONG_KEY),
        _ => Err(if below { AGENTS_SHELL } else { NO_KEY }),
    }
}

fn locked(id: u64) -> String {
    let version = DaemonVersion {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: PROTOCOL,
        started_at: 0,
        work: Work::default(),
        put_aside: None,
        replaced: false,
        locked: true,
    };
    let outcome = Outcome::Result(json!(version));
    encode(&Response { id, outcome })
}

fn refused(id: u64, why: RpcError) -> String {
    let outcome = Outcome::Error(why);
    encode(&Response { id, outcome })
}

#[cfg(test)]
mod tests;
