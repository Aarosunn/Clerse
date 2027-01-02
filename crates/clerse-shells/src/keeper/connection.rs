use super::held::{Held, Wanted, bad_request, internal};
use super::shells::{Shells, not_held};
use clerse_protocol::keeper::{Call, Event, HeldShell, Hello, PROTOCOL, Request, Said};
use clerse_protocol::{ErrorCode, Outcome, Response, RpcError, ShellName, TerminalShown, encode};
use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Weak};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{Mutex, watch};
use tokio::task::JoinSet;
use tokio::time::{Duration, Instant, timeout, timeout_at};

const LONGEST_CALL: u64 = 16 * 1024 * 1024;
const LONGEST_OF_A_STRANGER: u64 = 64 * 1024;
const STRANGER_WAIT: Duration = Duration::from_secs(10);
const LONGEST_WAIT: Duration = Duration::from_secs(30);
const CALLS_AT_ONCE: usize = 256;
const NOT_YOU: &str = "Only the Clerse daemon that has this data folder open can come in here.";

const FAULT: &str = "The keeper of the shells made a mistake with this call.";

type Out = Arc<Mutex<OwnedWriteHalf>>;

pub(super) enum Done {
    Nothing,
    Hello,
    List,
    Opened(Weak<Held>),
    Shown(Weak<Held>, Wanted),
    NothingShownYet,
}

enum Line {
    Call(Vec<u8>),
    TooLong,
    End,
}

async fn read_line(rd: &mut BufReader<OwnedReadHalf>, longest: u64) -> io::Result<Line> {
    let mut line = vec![];
    rd.take(longest).read_until(b'\n', &mut line).await?;
    Ok(if line.ends_with(b"\n") {
        Line::Call(line)
    } else if line.len() as u64 == longest {
        Line::TooLong
    } else {
        Line::End
    })
}

fn id_of(line: &[u8]) -> u64 {
    let line = serde_json::from_slice::<Value>(line).unwrap_or_default();
    line["id"].as_u64().unwrap_or(0)
}

fn answer(id: u64, answer: Result<Value, RpcError>) -> String {
    let outcome = answer.map_or_else(Outcome::Error, Outcome::Result);
    encode(&Said::Response(Response {
        id,
        outcome,
        again: false,
    }))
}

pub(super) async fn refuse(stream: UnixStream) {
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd);
    let first = timeout(STRANGER_WAIT, read_line(&mut rd, LONGEST_OF_A_STRANGER));
    let id = match first.await {
        Ok(Ok(Line::Call(line))) => id_of(&line),
        Ok(Ok(Line::TooLong)) => 0,
        Ok(Ok(Line::End) | Err(_)) | Err(_) => return,
    };
    let no = answer(id, Err(RpcError::new(ErrorCode::NotAllowed, NOT_YOU)));
    let _it_is_gone = wr.write_all(no.as_bytes()).await;
}

pub(super) async fn serve(shells: Arc<Shells>, stream: UnixStream) {
    let _visit = shells.visit();
    let (rd, wr) = stream.into_split();
    let out = Arc::new(Mutex::new(wr));
    let mut calls = JoinSet::new();
    let told = by_name(shells.list());
    calls.spawn(tell_changes(
        shells.clone(),
        shells.changes(),
        told,
        out.clone(),
    ));
    answer_all(&shells, BufReader::new(rd), &out, &mut calls).await;
    calls.shutdown().await;
}

async fn answer_all(
    shells: &Arc<Shells>,
    mut rd: BufReader<OwnedReadHalf>,
    out: &Out,
    calls: &mut JoinSet<()>,
) {
    loop {
        while calls.try_join_next().is_some() {}
        if calls.len() > CALLS_AT_ONCE {
            calls.join_next().await;
            continue;
        }
        let Ok(line) = read_line(&mut rd, LONGEST_CALL).await else {
            return;
        };
        let line = match line {
            Line::Call(line) => line,
            Line::End => return,
            Line::TooLong => {
                let no = answer(0, Err(bad_request("This call is too long.")));
                let _it_is_gone = out.lock().await.write_all(no.as_bytes()).await;
                return;
            }
        };
        let (shells, out) = (shells.clone(), out.clone());
        let Ok(Request { id, call }) = serde_json::from_slice(&line) else {
            let unknown = "The keeper of the shells does not know this call.";
            let refusal = std::future::ready(Err(bad_request(unknown)));
            calls.spawn(reply(shells, out, id_of(&line), refusal));
            continue;
        };
        let ends_with_its_connection = matches!(call, Call::Read { .. });
        let done = carry_out(shells.clone(), call);
        if ends_with_its_connection {
            calls.spawn(reply(shells, out, id, done));
        } else {
            let done = tokio::spawn(done);
            let done = async { done.await.unwrap_or_else(|_| Err(internal(FAULT))) };
            calls.spawn(reply(shells, out, id, done));
        }
    }
}

pub(super) async fn carry_out(shells: Arc<Shells>, call: Call) -> Result<Done, RpcError> {
    match call {
        Call::Hello {} => return Ok(Done::Hello),
        Call::List {} => return Ok(Done::List),
        Call::Open(open) => {
            let held = shells.open(open).await?;
            return Ok(Done::Opened(Arc::downgrade(&held)));
        }
        Call::Read {
            shell,
            from,
            wait,
            most,
            skip,
        } => {
            let until = Instant::now() + LONGEST_WAIT;
            let held = shells.find(&shell);
            let held = if wait {
                let Ok(held) = timeout_at(until, held).await else {
                    return Ok(Done::NothingShownYet);
                };
                let held = held?;
                held.until_there_is_more(from, until).await;
                held
            } else {
                held.await?
            };
            return Ok(Done::Shown(
                Arc::downgrade(&held),
                Wanted { from, most, skip },
            ));
        }
        Call::Write {
            shell,
            data,
            answer,
        } => shells.find(&shell).await?.write(&data.0, answer).await?,
        Call::Resize { shell, cols, rows } => shells.resize(&shell, cols, rows).await?,
        Call::Close { shell, anyway } => shells.close(&shell, anyway).await?,
    }
    Ok(Done::Nothing)
}

impl Done {
    fn answered_now(self, shells: &Shells) -> Result<Value, RpcError> {
        let value = match self {
            Self::Nothing => Ok(Value::Null),
            Self::Hello => serde_json::to_value(Hello {
                protocol: PROTOCOL,
                release: env!("CARGO_PKG_VERSION").into(),
            }),
            Self::List => serde_json::to_value(shells.list()),
            Self::Opened(held) => serde_json::to_value(still_held(&held)?.as_it_is()),
            Self::Shown(held, wanted) => serde_json::to_value(still_held(&held)?.shown(&wanted)),
            Self::NothingShownYet => serde_json::to_value(TerminalShown {
                from: 0,
                end: 0,
                start: None,
                pieces: vec![],
                skipped: None,
                ended: None,
            }),
        };
        value.map_err(|_| internal(FAULT))
    }
}

fn still_held(held: &Weak<Held>) -> Result<Arc<Held>, RpcError> {
    held.upgrade().ok_or_else(not_held)
}

async fn reply(
    shells: Arc<Shells>,
    out: Out,
    id: u64,
    done: impl Future<Output = Result<Done, RpcError>>,
) {
    let done = done.await;
    let mut out = out.lock().await;
    let said = answer(id, done.and_then(|done| done.answered_now(&shells)));
    let _it_is_gone = out.write_all(said.as_bytes()).await;
}

fn by_name(list: Vec<HeldShell>) -> HashMap<ShellName, HeldShell> {
    let named = list.into_iter().map(|held| (held.shell.clone(), held));
    named.collect()
}

async fn tell_changes(
    shells: Arc<Shells>,
    mut changes: watch::Receiver<()>,
    mut told: HashMap<ShellName, HeldShell>,
    out: Out,
) {
    while changes.changed().await.is_ok() {
        let mut out = out.lock().await;
        let (mut now, mut news) = (vec![], vec![]);
        for held in shells.held() {
            let shell = held.as_it_is();
            if *told.get(held.name()).unwrap_or(held.as_opened()) != shell {
                news.push(shell.clone());
            }
            now.push(shell);
        }
        told = by_name(now);
        for shell in news {
            let event = encode(&Said::Event(Event::ShellChanged(shell)));
            if out.write_all(event.as_bytes()).await.is_err() {
                return;
            }
        }
    }
}
