//! The socket of the agent tools (ADR 0031), beside the clients' one. The CLI of a chat starts
//! `clerse-daemon agent-tools` ([`relay`]), which only passes lines between that CLI and this socket.
//! Its first line is a key, made for that one CLI session: it says whose tools these are.

use super::socket::{Line, listen, read_line};
use crate::App;
use crate::features::agent_tools::{Caller, Offer, answer};
use std::collections::HashMap;
use std::io::{self, Write};
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::JoinSet;

pub const RELAY_ARG: &str = "agent-tools";
pub(crate) const SOCKET_ENV: &str = "CLERSE_AGENT_SOCKET";
pub(crate) const KEY_ENV: &str = "CLERSE_AGENT_KEY";

const KEY_WAIT: Duration = Duration::from_secs(2);
const MAX_KEY: usize = 256;
const MAX_LINE: usize = 1024 * 1024;
const MAX_CALLS: usize = 16;

#[derive(Debug, Clone)]
pub(crate) struct Server {
    pub program: String,
    pub socket: String,
}

pub(crate) fn open(program: &Path, main: &Path) -> io::Result<(Server, UnixListener)> {
    let text = |p: &Path| {
        let text = p.to_str().map(str::to_owned);
        text.ok_or_else(|| io::Error::other(format!("{} is not valid UTF-8", p.display())))
    };
    if !program.is_file() {
        return Err(io::Error::other(format!("no file {}", program.display())));
    }
    let socket = beside(main);
    let server = Server {
        program: text(program)?,
        socket: text(&socket)?,
    };
    match std::fs::symlink_metadata(&socket) {
        Ok(meta) if meta.file_type().is_socket() => std::fs::remove_file(&socket)?,
        Ok(_) => {
            let why = format!("{} is in the way (it is not a socket)", socket.display());
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, why));
        }
        Err(_) => {}
    }
    Ok((server, listen(&socket)?))
}

fn beside(main: &Path) -> PathBuf {
    let mut name = main.file_stem().unwrap_or_default().to_owned();
    name.push("-agents.sock");
    main.with_file_name(name)
}

#[derive(Default)]
pub(crate) struct Keys(Mutex<HashMap<String, Entry>>);

struct Entry {
    caller: Arc<Caller>,
    in_use: bool,
    alive: watch::Receiver<()>,
}

pub(crate) struct Key {
    secret: String,
    keys: Arc<Keys>,
    _alive: watch::Sender<()>,
}

impl Keys {
    pub(crate) fn make(self: &Arc<Self>, caller: Caller) -> io::Result<Key> {
        let secret = clerse_protocol::new_key()?;
        let (_alive, alive) = watch::channel(());
        let entry = Entry {
            caller: Arc::new(caller),
            in_use: false,
            alive,
        };
        self.map().insert(secret.clone(), entry);
        Ok(Key {
            secret,
            keys: self.clone(),
            _alive,
        })
    }

    pub(crate) fn hidden_in(&self, mut said: String) -> String {
        for secret in self.map().keys() {
            said = said.replace(secret, "\u{2026}");
        }
        said
    }

    fn connect(self: &Arc<Self>, secret: &str) -> Option<Peer> {
        let mut map = self.map();
        let entry = map.get_mut(secret).filter(|e| !e.in_use)?;
        entry.in_use = true;
        Some(Peer {
            caller: entry.caller.clone(),
            alive: entry.alive.clone(),
            secret: secret.to_owned(),
            keys: self.clone(),
        })
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Key {
    pub(crate) fn secret(&self) -> &str {
        &self.secret
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        self.keys.map().remove(&self.secret);
    }
}

struct Peer {
    caller: Arc<Caller>,
    alive: watch::Receiver<()>,
    secret: String,
    keys: Arc<Keys>,
}

impl Peer {
    async fn over(&mut self) {
        while self.alive.changed().await.is_ok() {}
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(entry) = self.keys.map().get_mut(&self.secret) {
            entry.in_use = false;
        }
    }
}

pub(crate) async fn serve(app: Arc<App>, stream: UnixStream) {
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd);
    let mut buf = Vec::new();
    let first = tokio::time::timeout(KEY_WAIT, read_line(&mut rd, &mut buf, MAX_KEY)).await;
    let Ok(Line::Got(secret, _)) = first else {
        return;
    };
    let Some(mut peer) = app.agent_keys.connect(&secret) else {
        eprintln!(
            "clerse-daemon: warn: agents' socket: refused a client: its key is unknown, in use, or of a \
             session that is over"
        );
        return;
    };
    let tools = Arc::new(Offer {
        app,
        caller: peer.caller.clone(),
    });
    let mut calls = JoinSet::new();
    loop {
        let said = tokio::select! {
            biased;
            _ = peer.over() => return,
            Some(said) = calls.join_next() => said.ok().flatten(),
            line = read_line(&mut rd, &mut buf, MAX_LINE), if calls.len() < MAX_CALLS => match line {
                Line::Got(line, _) => {
                    let tools = tools.clone();
                    calls.spawn(async move { answer(&line, &*tools).await });
                    None
                }
                Line::TooLong | Line::Eof => return,
            },
        };
        if let Some(said) = said {
            let written = tokio::select! {
                biased;
                _ = peer.over() => return,
                written = wr.write_all(said.as_bytes()) => written,
            };
            if written.is_err() {
                return;
            }
        }
    }
}

pub fn relay() -> ExitCode {
    match pass() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clerse-daemon agent-tools: {e}");
            ExitCode::FAILURE
        }
    }
}

fn pass() -> io::Result<()> {
    let given = |name: &str| {
        std::env::var(name)
            .map_err(|_| io::Error::other(format!("{name} is not set: only Clerse starts this")))
    };
    let (socket, key) = (given(SOCKET_ENV)?, given(KEY_ENV)?);
    let mut daemon = std::os::unix::net::UnixStream::connect(socket)?;
    daemon.write_all(format!("{key}\n").as_bytes())?;
    let mut answers = daemon.try_clone()?;
    std::thread::spawn(move || {
        let done = io::copy(&mut answers, &mut io::stdout());
        std::process::exit(i32::from(done.is_err()));
    });
    io::copy(&mut io::stdin(), &mut daemon)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt};

    async fn connect(app: &Arc<App>, first: &str) -> BufReader<UnixStream> {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        app.spawn(serve(app.clone(), theirs));
        ours.write_all(first.as_bytes()).await.unwrap();
        BufReader::new(ours)
    }

    async fn rest(mut c: BufReader<UnixStream>) -> String {
        let mut said = String::new();
        let _ = tokio::time::timeout(Duration::from_secs(30), c.read_to_string(&mut said))
            .await
            .expect("it is closed");
        said
    }

    async fn ping(c: &mut BufReader<UnixStream>) -> String {
        let ping = b"{\"id\": 1, \"method\": \"ping\"}\n";
        c.get_mut().write_all(ping).await.unwrap();
        let mut line = String::new();
        c.read_line(&mut line).await.unwrap();
        line
    }

    fn app() -> (tempfile::TempDir, Arc<App>) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("a.db")).unwrap());
        (dir, app)
    }

    fn pong() -> String {
        format!(
            "{}\n",
            serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {}})
        )
    }
    const PING_AFTER: &str = "\n{\"id\": 1, \"method\": \"ping\"}\n";

    #[tokio::test]
    async fn a_key_works_once_at_a_time_and_dies_with_its_session() {
        let (_dir, app) = app();
        let key = app.agent_keys.make(Caller::Refused("no")).unwrap();
        let line = format!("{}\n", key.secret());
        assert_eq!(line.len(), 65);

        let mut first = connect(&app, &line).await;
        assert_eq!(ping(&mut first).await, pong());
        let second = connect(&app, &format!("{}{PING_AFTER}", key.secret())).await;
        assert_eq!(rest(second).await, "", "somebody is connected with it");
        assert_eq!(ping(&mut first).await, pong(), "and goes on");

        drop(first);
        let limit = Duration::from_secs(30);
        let again = tokio::time::timeout(limit, async {
            loop {
                let mut c = connect(&app, &format!("{}{PING_AFTER}", key.secret())).await;
                let mut said = String::new();
                if c.read_line(&mut said).await.is_ok_and(|n| n > 0) {
                    return c;
                }
            }
        });
        let again = again.await.expect("it is free again");

        let other = app.agent_keys.make(Caller::Refused("no")).unwrap();
        assert_ne!(other.secret(), key.secret());
        drop(key);
        assert_eq!(rest(again).await, "", "closed with its session");
        assert_eq!(rest(connect(&app, &line).await).await, "");
        assert_eq!(app.agent_keys.map().len(), 1);
    }

    #[test]
    fn the_keys_of_all_sessions_are_hidden_in_what_a_cli_said() {
        let keys = Arc::<Keys>::default();
        let [one, two] = [(); 2].map(|()| keys.make(Caller::Refused("no")).unwrap());
        let said = format!("bad {}, not {}", one.secret(), two.secret());
        assert_eq!(keys.hidden_in(said), "bad \u{2026}, not \u{2026}");
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_key_nothing_is_answered() {
        let (_dir, app) = app();
        let key = app.agent_keys.make(Caller::Refused("no")).unwrap();
        let almost = &key.secret()[..63];
        for first in [
            PING_AFTER.to_owned(),
            format!("{almost}{PING_AFTER}"),
            "x".repeat(10_000),
            String::new(),
            almost.to_owned(),
        ] {
            assert_eq!(rest(connect(&app, &first).await).await, "", "{first:.70}");
        }
    }

    #[tokio::test]
    async fn a_refused_caller_sees_the_tools_and_can_call_none() {
        let (_dir, app) = app();
        let key = (app.agent_keys)
            .make(Caller::Refused("a stranger"))
            .unwrap();
        let mut c = connect(&app, &format!("{}\n", key.secret())).await;
        let mut ask = async |line: &str| {
            c.get_mut().write_all(line.as_bytes()).await.unwrap();
            let mut said = String::new();
            c.read_line(&mut said).await.unwrap();
            serde_json::from_str::<serde_json::Value>(&said).unwrap()
        };
        let tools = ask("{\"id\": 1, \"method\": \"tools/list\"}\n").await;
        let tools = tools["result"]["tools"].as_array().unwrap().clone();
        let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "spawn_agent",
                "send_message",
                "open_chat",
                "branch_chat",
                "agent_result"
            ]
        );
        let starts = "a stranger cannot start agents";
        let says = [
            starts,
            "a stranger cannot write to other chats",
            "a stranger cannot open chats",
            "a stranger cannot branch a chat",
            starts,
        ];
        for (name, says) in names.into_iter().zip(says) {
            let call = serde_json::json!({"id": 2, "method": "tools/call", "params":
                {"name": name, "arguments": {"name": "n", "task": "t"}}});
            let said = ask(&format!("{call}\n")).await;
            assert_eq!(said["result"]["isError"], true);
            assert_eq!(said["result"]["content"][0]["text"], says);
        }
    }

    #[tokio::test]
    async fn a_stale_socket_is_replaced_and_a_file_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let (main, program) = (dir.path().join("my.sock"), dir.path().join("daemon"));
        let missing = open(&program, &main).unwrap_err().to_string();
        assert!(missing.contains("no file"), "{missing}");

        std::fs::write(&program, "").unwrap();
        let (server, first) = open(&program, &main).unwrap();
        let path = dir.path().join("my-agents.sock");
        assert_eq!(Path::new(&server.socket), path);
        drop(first);
        assert!(path.exists(), "a crash leaves it");
        open(&program, &main).unwrap();

        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "precious").unwrap();
        let why = open(&program, &main).unwrap_err().to_string();
        assert!(why.contains("in the way"), "{why}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious");
    }
}
