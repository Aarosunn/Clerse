use super::socket::{Line, no_request, read_line};
use crate::drivers::process::peer::{NotSure, descends_from_us};
use crate::errors::bad_request;
use crate::{App, in_time};
use clerse_protocol::{
    Call, DaemonVersion, ErrorCode, Outcome, PROTOCOL, Request, Response, RpcError, Work, encode,
};
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

const MAX_FIRST_LINES: usize = 64 * 1024;
const KEY_WAIT: Duration = Duration::from_secs(10);
const PLACES: usize = 32;

const NO_KEY: &str = "Clerse's window opens this socket with a key (daemon.version). An agent works \
                      with Clerse through its tools.";
const AGENTS_SHELL: &str = "This program was started by an agent of Clerse, and the socket is for the \
                            window only. An agent works with Clerse through its tools.";
const UNSEEN: &str = "clerse-daemon could not see for sure which program this is, so it did not let it \
                      in. A window tries again by itself. If it stays so, /proc is hidden from \
                      clerse-daemon (hidepid).";
const ELSEWHERE: &str = "clerse-daemon cannot see which program this is, because one of the two runs in \
                         a container of its own (a PID namespace). Run both in the same one.";

fn why_not(stream: &UnixStream) -> Option<&'static str> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let us = std::process::id();
    let Ok(peer) = stream.peer_cred() else {
        return Some(UNSEEN);
    };
    let proc_is_ours = || {
        let own = std::fs::read_link("/proc/self");
        own.is_ok_and(|own| own.as_os_str() == us.to_string().as_str())
    };
    match peer.pid().filter(|pid| *pid > 0) {
        Some(pid) if pid == us as i32 => None,
        Some(pid) if proc_is_ours() => match descends_from_us(stream, pid) {
            Ok(true) => Some(AGENTS_SHELL),
            Ok(false) => None,
            Err(NotSure) => Some(UNSEEN),
        },
        _ => Some(ELSEWHERE),
    }
}

type Entered = (BufReader<OwnedReadHalf>, OwnedWriteHalf, String);

pub(super) async fn enter(app: &App, stream: UnixStream) -> Option<Entered> {
    let sent_away = place_at_the_door(app);
    let why_not = why_not(&stream);
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd);
    let key = app.window_key.as_deref();
    let first = unless(sent_away, opened(key, why_not, &mut rd, &mut wr)).await?;
    Some((rd, wr, first))
}

async fn unless<T>(
    sent_away: oneshot::Receiver<()>,
    opened: impl Future<Output = Option<T>>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = sent_away => None,
        first = opened => first,
    }
}

fn place_at_the_door(app: &App) -> oneshot::Receiver<()> {
    let (place, sent_away) = oneshot::channel();
    let mut waiting = in_time::lock(&app.at_the_door);
    waiting.retain(|other| !other.is_closed());
    if waiting.len() >= PLACES {
        waiting.pop_front();
    }
    waiting.push_back(place);
    sent_away
}

async fn opened(
    key: Option<&str>,
    why_not: Option<&'static str>,
    rd: &mut BufReader<OwnedReadHalf>,
    wr: &mut OwnedWriteHalf,
) -> Option<String> {
    let mut buf = Vec::new();
    let mut read = 0;
    let mut until = Instant::now() + KEY_WAIT;
    loop {
        let line = read_line(rd, &mut buf, MAX_FIRST_LINES - read);
        let line = match timeout_at(until, line).await.ok()? {
            Line::Got(line, size) => {
                read += size;
                line
            }
            Line::Eof => return None,
            Line::TooLong => {
                let no = refused(0, bad_request("too much before the key"));
                let _ = timeout_at(until, wr.write_all(no.as_bytes())).await;
                return None;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let no = match serde_json::from_str::<Request>(&line) {
            Ok(Request { id, call, .. }) => match judge(key, why_not, &call) {
                Ok(true) => return Some(line),
                Ok(false) => {
                    until = Instant::now() + KEY_WAIT;
                    locked(id)
                }
                Err(why) => refused(id, RpcError::new(ErrorCode::NotAllowed, why)),
            },
            Err(e) => encode(&no_request(&line, &e)),
        };
        let written = timeout_at(until, wr.write_all(no.as_bytes()));
        written.await.ok()?.ok()?;
    }
}

fn judge(key: Option<&str>, why_not: Option<&'static str>, call: &Call) -> Result<bool, String> {
    let Call::DaemonVersion { key: given, .. } = call else {
        return Err(why_not.unwrap_or(NO_KEY).into());
    };
    match (given, why_not) {
        (None, _) => Ok(false),
        (Some(_), Some(why)) => Err(why.into()),
        (Some(given), None) if Some(given.as_str()) == key => Ok(true),
        (Some(_), None) => Err(format!(
            "That is not the key of this clerse-daemon. If it stays so, run `kill {}` (it saves and \
             exits): a window starts it again.",
            std::process::id()
        )),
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
        pid: std::process::id(),
        can: vec![],
        machine: None,
        at: None,
        now: None,
        lean: false,
    };
    let outcome = Outcome::Result(json!(version));
    encode(&Response {
        id,
        again: false,
        outcome,
    })
}

fn refused(id: u64, why: RpcError) -> String {
    let outcome = Outcome::Error(why);
    encode(&Response {
        id,
        again: false,
        outcome,
    })
}

#[cfg(test)]
mod tests;
