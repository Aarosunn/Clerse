use crate::harness::WAIT;
use clerse_protocol::keeper::{Call, Env, Event, HeldShell, Hello, Open, PROTOCOL, Request, Said};
use clerse_protocol::{
    ErrorCode, Outcome, Response, RpcError, ShellEnded, ShellName, TerminalBytes, TerminalPiece,
    TerminalShown, encode,
};
use serde_json::{Value, json};
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedWriteHalf, pipe};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Barrier, Mutex as AsyncMutex, broadcast, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;

pub(super) const EXIT: &[u8] = b"exit\n";
pub(super) const MOST: usize = 32;

struct Held {
    shell: HeldShell,
    shown: Vec<u8>,
    typed: bool,
}

struct State {
    shells: Vec<Held>,
    opened: Vec<Open>,
    asked: Vec<&'static str>,
    reads_answered: usize,
    protocol: u32,
    refuses_to_open: bool,
    refuses_to_close: bool,
    holds: Vec<(&'static str, Hold)>,
    connections: usize,
}

#[derive(Clone)]
pub(super) struct Hold(Arc<Barrier>);

impl Hold {
    pub(super) async fn has_the_call(&self) {
        self.both_are_here().await;
    }

    pub(super) async fn lets_it_go_on(self) {
        self.both_are_here().await;
    }

    async fn both_are_here(&self) {
        let both = timeout(WAIT, self.0.wait());
        both.await.expect("the call comes and goes on");
    }
}

pub(super) struct Shared {
    data: PathBuf,
    state: Mutex<State>,
    news: watch::Sender<()>,
    told: broadcast::Sender<HeldShell>,
    is_silent: watch::Sender<bool>,
    running: Mutex<Option<(JoinHandle<()>, File)>>,
}

#[derive(Clone)]
pub(super) struct Keeper(pub(super) Arc<Shared>);

fn make_fifo(path: &Path) {
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

pub(super) fn bin(dir: &Path) -> PathBuf {
    dir.join("bin/clerse-daemon")
}

fn no_such_shell() -> RpcError {
    RpcError::new(ErrorCode::NotFound, "No such shell is held here.")
}

impl Keeper {
    pub(super) fn of(dir: &Path) -> Self {
        let program = dir.join("bin/clerse-shells");
        std::fs::create_dir(dir.join("bin")).unwrap();
        make_fifo(&dir.join("asks"));
        make_fifo(&dir.join("ready"));
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{0}/starts'\necho start > '{0}/asks'\nread answer < '{0}/ready'\n",
            dir.display()
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let keeper = Self(Arc::new(Shared {
            data: dir.join("data"),
            state: Mutex::new(State {
                shells: vec![],
                opened: vec![],
                asked: vec![],
                reads_answered: 0,
                protocol: PROTOCOL,
                refuses_to_open: false,
                refuses_to_close: false,
                holds: vec![],
                connections: 0,
            }),
            news: watch::Sender::new(()),
            told: broadcast::channel(64).0,
            is_silent: watch::Sender::new(false),
            running: Mutex::new(None),
        }));
        tokio::spawn(keeper.clone().runs(dir.to_owned()));
        keeper
    }

    async fn runs(self, dir: PathBuf) {
        let mut both = pipe::OpenOptions::new();
        both.read_write(true);
        let asks = BufReader::new(both.open_receiver(dir.join("asks")).unwrap());
        let mut ready = both.open_sender(dir.join("ready")).unwrap();
        let mut asks = asks.lines();
        while asks.next_line().await.unwrap().is_some() {
            self.begins();
            ready.write_all(b"ready\n").await.unwrap();
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap()
    }

    pub(super) fn holds_the_lock(&self) -> File {
        let lock = self.0.data.join("shells.lock");
        let lock = File::options().create(true).append(true).open(lock);
        let lock = lock.unwrap();
        lock.try_lock().unwrap();
        lock
    }

    pub(super) fn begins(&self) {
        let lock = self.holds_the_lock();
        let socket = self.0.data.join("shells.sock");
        match std::fs::remove_file(&socket) {
            Err(e) if e.kind() != ErrorKind::NotFound => panic!("{e}"),
            _ => {}
        }
        let listener = UnixListener::bind(&socket).unwrap();
        let task = tokio::spawn(self.clone().lets_in(listener));
        *self.0.running.lock().unwrap() = Some((task, lock));
    }

    pub(super) async fn ends(&self) {
        let (task, lock) = self.0.running.lock().unwrap().take().unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        self.state().shells.clear();
        drop(lock);
    }

    pub(super) fn is_silent(&self, is_so: bool) {
        self.0.is_silent.send_replace(is_so);
    }

    pub(super) fn speaks(&self, protocol: u32) {
        self.state().protocol = protocol;
    }

    pub(super) fn refuses_to_open(&self) {
        self.state().refuses_to_open = true;
    }

    pub(super) fn refuses_to_close(&self) {
        self.state().refuses_to_close = true;
    }

    pub(super) fn holds_the_next(&self, call: &'static str) -> Hold {
        let hold = Hold(Arc::new(Barrier::new(2)));
        self.state().holds.push((call, hold.clone()));
        hold
    }

    pub(super) fn opened(&self) -> Vec<Open> {
        self.state().opened.clone()
    }

    pub(super) fn names(&self) -> Vec<String> {
        let state = self.state();
        let names = state.shells.iter().map(|held| held.shell.shell.0.clone());
        names.collect()
    }

    pub(super) fn asked(&self) -> Vec<&'static str> {
        self.state().asked.clone()
    }

    pub(super) fn was_asked_to(&self, what: &str) -> usize {
        let asked = self.asked().into_iter();
        asked.filter(|call| *call == what).count()
    }

    pub(super) fn reads_answered(&self) -> usize {
        self.state().reads_answered
    }

    pub(super) fn connections(&self) -> usize {
        self.state().connections
    }

    pub(super) fn prints(&self, shell: &str, bytes: &[u8]) {
        let printed = |held: &mut Held| held.shown.extend(bytes);
        self.change(&ShellName(shell.into()), printed).unwrap();
    }

    pub(super) fn is_busy(&self, shell: &str) {
        self.change(&ShellName(shell.into()), |held| held.shell.busy = true)
            .unwrap();
    }

    pub(super) fn was_typed_in(&self, shell: &str) {
        self.change(&ShellName(shell.into()), |held| held.typed = true)
            .unwrap();
    }

    pub(super) fn shell_ends(&self, shell: &str, code: i32) {
        let ended = |held: &mut Held| {
            held.shell.ended = Some(ShellEnded {
                code: Some(code),
                signal: None,
                typed: held.typed,
            });
        };
        self.change(&ShellName(shell.into()), ended).unwrap();
    }

    fn change(&self, name: &ShellName, change: impl FnOnce(&mut Held)) -> Result<(), RpcError> {
        let mut state = self.state();
        let held = state.shells.iter_mut().find(|h| h.shell.shell == *name);
        let held = held.ok_or_else(no_such_shell)?;
        change(held);
        let now = held.shell.clone();
        drop(state);
        self.0.news.send_replace(());
        let _nobody_listens = self.0.told.send(now);
        Ok(())
    }

    async fn lets_in(self, listener: UnixListener) {
        let mut all = JoinSet::new();
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            self.state().connections += 1;
            let keeper = self.clone();
            all.spawn(async move {
                keeper.serves(stream).await;
                keeper.state().connections -= 1;
            });
        }
    }

    async fn serves(&self, stream: UnixStream) {
        let (rd, wr) = stream.into_split();
        let out = Arc::new(AsyncMutex::new(wr));
        let mut lines = BufReader::new(rd).lines();
        let mut told = self.0.told.subscribe();
        let mut calls = JoinSet::new();
        loop {
            tokio::select! {
                line = lines.next_line() => {
                    let Ok(Some(line)) = line else { return };
                    let request: Request = serde_json::from_str(&line).unwrap();
                    calls.spawn(self.clone().answers(request, out.clone()));
                }
                held = told.recv() => {
                    let event = encode(&Said::Event(Event::ShellChanged(held.unwrap())));
                    let _it_is_gone = out.lock().await.write_all(event.as_bytes()).await;
                }
            }
        }
    }

    async fn answers(self, request: Request, out: Arc<AsyncMutex<OwnedWriteHalf>>) {
        let mut is_silent = self.0.is_silent.subscribe();
        is_silent.wait_for(|is_silent| !is_silent).await.unwrap();
        let Request { id, call } = request;
        let is_read = matches!(call, Call::Read { .. });
        let outcome = self.carries_out(call).await;
        let outcome = outcome.map_or_else(Outcome::Error, Outcome::Result);
        let said = encode(&Said::Response(Response {
            id,
            again: false,
            outcome,
        }));
        let _it_is_gone = out.lock().await.write_all(said.as_bytes()).await;
        self.state().reads_answered += usize::from(is_read);
    }

    async fn carries_out(&self, call: Call) -> Result<Value, RpcError> {
        let asked = match &call {
            Call::Hello {} => "hello",
            Call::List {} => "list",
            Call::Open(_) => "open",
            Call::Read { .. } => "read",
            Call::Write { .. } => "write",
            Call::Resize { .. } => "resize",
            Call::Close { .. } => "close",
        };
        let held = {
            let mut state = self.state();
            state.asked.push(asked);
            let at = state.holds.iter().position(|(call, _)| *call == asked);
            at.map(|at| state.holds.remove(at))
        };
        let listed_before_the_hold = self.lists();
        if let Some((_, hold)) = held {
            hold.has_the_call().await;
            hold.lets_it_go_on().await;
        }
        match call {
            Call::Hello {} => Ok(json!(Hello {
                protocol: self.state().protocol,
                release: "0.0.0".into(),
            })),
            Call::List {} => Ok(listed_before_the_hold),
            Call::Open(open) => self.opens(open),
            Call::Read {
                shell, from, wait, ..
            } => self.shows(&shell, from, wait).await,
            Call::Write {
                shell,
                data,
                answer,
            } => {
                self.change(&shell, |held| {
                    held.shown.extend(&data.0);
                    held.typed |= !answer;
                })?;
                if data.0 == EXIT {
                    self.shell_ends(&shell.0, 0);
                }
                Ok(Value::Null)
            }
            Call::Resize { shell, cols, rows } => {
                self.change(&shell, |held| {
                    (held.shell.cols, held.shell.rows) = (cols, rows);
                })?;
                Ok(Value::Null)
            }
            Call::Close { shell, anyway } => {
                let mut state = self.state();
                if state.refuses_to_close {
                    return Err(RpcError::new(ErrorCode::Internal, "It cannot be closed."));
                }
                let at = state.shells.iter().position(|h| h.shell.shell == shell);
                let at = at.ok_or_else(no_such_shell)?;
                if state.shells[at].shell.busy && !anyway {
                    return Err(RpcError::new(ErrorCode::Busy, "Something still runs."));
                }
                state.shells.remove(at);
                Ok(Value::Null)
            }
        }
    }

    fn lists(&self) -> Value {
        let state = self.state();
        let all: Vec<_> = state.shells.iter().map(|held| &held.shell).collect();
        json!(all)
    }

    fn opens(&self, open: Open) -> Result<Value, RpcError> {
        let mut state = self.state();
        if state.refuses_to_open {
            return Err(RpcError::new(ErrorCode::BadRequest, "No such program."));
        }
        let known = |held: &&Held| held.shell.shell == open.shell;
        if let Some(held) = state.shells.iter().find(known) {
            return Ok(json!(held.shell));
        }
        if state.shells.len() == MOST {
            return Err(RpcError::new(ErrorCode::Busy, "32 terminals are open."));
        }
        let shell = HeldShell {
            shell: open.shell.clone(),
            cols: open.cols,
            rows: open.rows,
            busy: false,
            ended: None,
        };
        state.opened.push(open);
        state.shells.push(Held {
            shell: shell.clone(),
            shown: vec![],
            typed: false,
        });
        Ok(json!(shell))
    }

    async fn shows(&self, name: &ShellName, from: u64, wait: bool) -> Result<Value, RpcError> {
        let mut news = self.0.news.subscribe();
        loop {
            {
                let state = self.state();
                let held = state.shells.iter().find(|h| h.shell.shell == *name);
                let held = held.ok_or_else(no_such_shell)?;
                let end = held.shown.len() as u64;
                if !wait || end != from || held.shell.ended.is_some() {
                    let data = held.shown[from as usize..].to_vec();
                    let piece = TerminalPiece {
                        cols: held.shell.cols,
                        rows: held.shell.rows,
                        data: TerminalBytes(data),
                    };
                    return Ok(json!(TerminalShown {
                        from,
                        end,
                        start: None,
                        pieces: vec![piece],
                        skipped: None,
                        ended: held.shell.ended,
                    }));
                }
            }
            news.changed().await.unwrap();
        }
    }
}

pub(super) fn variables(env: &Env) -> Vec<(String, String)> {
    let text = |bytes: &TerminalBytes| String::from_utf8_lossy(&bytes.0).into_owned();
    let pairs = env.0.iter().map(|(name, value)| (text(name), text(value)));
    pairs.collect()
}
