//! The real tier's daemon and socket client. `call` is for setup and fails the test on an error;
//! `ended` and `aside_ended` return instead of panicking, so a test can stop the daemon and
//! record its run before any assert. While they wait they deny every permission request: a real
//! run approves nothing (an approval by tool name alone would also cover a path outside the
//! scratch project).

use crate::run::RealRun;
use clerse_daemon::{Config, Handle, start};
use clerse_protocol::{Aside, Event, Node, NodeStatus, Outcome, Request, ServerMsg, encode};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

/// Starts the run's daemon (socket and DB in the run's dir, `claude` = the run's capped wrapper),
/// connects, checks that no `global/claude_bin` setting would run `claude` without that wrapper,
/// gives account 1 the login this process has (see [`own_login`]), and sets the run's model as
/// `global/model`.
pub async fn run_daemon(run: &RealRun) -> (Handle, Client) {
    let socket = run.dir().join("run/clerse.sock");
    clerse_daemon::guard_with(env!("CARGO_BIN_EXE_clerse-daemon").into());
    let daemon = start(Config {
        socket: socket.clone(),
        db_path: run.dir().join("data/clerse.db"),
        claude_bin: run.claude_bin().to_owned(),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: run.dir().join("transcripts"),
        agent_tools: None, // a chat that starts others spends more than its test counts on
    })
    .await
    .expect("the daemon starts");
    let mut c = Client::connect(&socket).await;
    let bin = c
        .call(
            "settings.get",
            json!({"scope": "global", "key": "claude_bin"}),
        )
        .await;
    assert!(
        bin.is_null(),
        "global/claude_bin is {bin}: it would run claude without the run's cap"
    );
    if let Some(login) = own_login(std::env::var_os("CLAUDE_CONFIG_DIR")) {
        c.call("account.update", login).await;
    }
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "model", "value": run.model()}),
    )
    .await;
    (daemon, c)
}

/// The `account.update` that keeps a real run on the login of the shell that started it. The daemon
/// itself ignores an inherited `CLAUDE_CONFIG_DIR` (ADR 0025), so without this the run would spend
/// on the CLI's default login. Only the path is handed on; nothing in the folder is read.
fn own_login(config_dir: Option<OsString>) -> Option<Value> {
    let dir = config_dir.filter(|d| !d.is_empty())?;
    let dir = (dir.into_string()).expect("CLAUDE_CONFIG_DIR is UTF-8: refusing another login");
    Some(json!({"account_id": 1, "config_dir": dir}))
}

pub struct Client {
    lines: Lines<BufReader<OwnedReadHalf>>,
    wr: OwnedWriteHalf,
    next_id: u64,
    /// Events read while waiting for a response, kept for `ended`.
    events: VecDeque<Event>,
}

impl Client {
    async fn connect(socket: &Path) -> Client {
        let (rd, wr) = UnixStream::connect(socket)
            .await
            .expect("connect to the daemon")
            .into_split();
        Client {
            lines: BufReader::new(rd).lines(),
            wr,
            next_id: 1,
            events: VecDeque::new(),
        }
    }

    /// The next line from the daemon; `None` once the connection is closed.
    async fn next(&mut self) -> Option<ServerMsg> {
        let line = self.lines.next_line().await.ok()??;
        Some(serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad server line {line}: {e}")))
    }

    /// One request that must succeed. Refuses to set `global/claude_bin` (see `run_daemon`).
    pub async fn call(&mut self, method: &str, params: Value) -> Value {
        self.try_call(method, params)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// One request; an error answer, a closed connection or a stray answer is an `Err`.
    async fn try_call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        assert!(
            !(method == "settings.set" && params["key"] == "claude_bin"),
            "real tier: setting claude_bin would run claude without the run's cap"
        );
        let id = self.next_id;
        self.next_id += 1;
        let req: Request =
            serde_json::from_value(json!({"id": id, "method": method, "params": params})).unwrap();
        self.wr
            .write_all(encode(&req).as_bytes())
            .await
            .map_err(|e| format!("{method}: cannot write to the daemon: {e}"))?;
        loop {
            match self.next().await {
                Some(ServerMsg::Response(r)) if r.id == id => {
                    return match r.outcome {
                        Outcome::Result(v) => Ok(v),
                        Outcome::Error(e) => {
                            Err(format!("{method} failed: {:?}: {}", e.code, e.message))
                        }
                    };
                }
                Some(ServerMsg::Response(r)) => {
                    return Err(format!("answer to request {} while waiting for {id}", r.id));
                }
                Some(ServerMsg::Event(e)) => self.events.push_back(*e),
                None => return Err(format!("{method}: the daemon closed the connection")),
            }
        }
    }

    /// Adds `proj` as a project, subscribes to it, and returns (project id, root draft node id).
    pub async fn new_chat(&mut self, proj: &Path) -> (i64, i64) {
        let pid = self.call("project.add", json!({"path": proj})).await["id"]
            .as_i64()
            .unwrap();
        self.call("events.subscribe", json!({"project_id": pid}))
            .await;
        let root = self.call("branch.create", json!({"project_id": pid})).await["id"]
            .as_i64()
            .unwrap();
        (pid, root)
    }

    /// `turn.send` from `node_id`; returns the reply's (assistant node's) id.
    pub async fn send(&mut self, node_id: i64, prompt: &str) -> i64 {
        self.send_with(node_id, prompt, json!({})).await
    }

    /// `turn.send` with turn options (`model`, `effort`) beside the prompt.
    pub async fn send_with(&mut self, node_id: i64, prompt: &str, options: Value) -> i64 {
        let mut params = json!({"node_id": node_id, "prompt": prompt});
        params
            .as_object_mut()
            .unwrap()
            .extend(options.as_object().expect("options is an object").clone());
        let started = self.call("turn.send", params).await;
        started["assistant_node"]["id"].as_i64().unwrap()
    }

    /// `aside.ask` (a btw) from `node_id`; returns the aside's id.
    pub async fn aside(&mut self, node_id: i64, prompt: &str) -> i64 {
        let aside = self
            .call("aside.ask", json!({"node_id": node_id, "prompt": prompt}))
            .await;
        aside["id"].as_i64().unwrap()
    }

    /// Node `id` once it leaves `streaming` (done or error); `None` if that does not happen within
    /// `wait` or the connection closes first. Permission requests meanwhile are denied.
    pub async fn ended(&mut self, id: i64, wait: Duration) -> Option<Node> {
        self.wait_for(wait, |e| match e {
            Event::NodeUpdated { node }
                if node.id == id && node.status != NodeStatus::Streaming =>
            {
                Some(node)
            }
            _ => None,
        })
        .await
    }

    /// Aside `id` once it leaves `streaming`; like [`ended`](Self::ended) (a btw has no
    /// permission bridge; the deny is only a backstop).
    pub async fn aside_ended(&mut self, id: i64, wait: Duration) -> Option<Aside> {
        self.wait_for(wait, |e| match e {
            Event::AsideUpdated { aside }
                if aside.id == id && aside.status != NodeStatus::Streaming =>
            {
                Some(aside)
            }
            _ => None,
        })
        .await
    }

    /// The first event `done` maps to `Some`, events already queued first; denies permission
    /// requests on the way. `None` on timeout, a closed connection, or a failed answer.
    async fn wait_for<T>(
        &mut self,
        wait: Duration,
        mut done: impl FnMut(Event) -> Option<T>,
    ) -> Option<T> {
        tokio::time::timeout(wait, async {
            loop {
                let event = match self.events.pop_front() {
                    Some(e) => e,
                    None => match self.next().await? {
                        ServerMsg::Event(e) => *e,
                        // Every request of ours is answered inside `try_call`.
                        ServerMsg::Response(_) => continue,
                    },
                };
                if let Event::ControlRequest(req) = &event {
                    let decision = json!({"request_id": req.request_id, "decision": "deny",
                        "message": "real-tier recording: not approved"});
                    if let Err(e) = self.try_call("permission.respond", decision).await {
                        eprintln!("real tier: could not answer {}: {e}", req.tool_name);
                        return None;
                    }
                    continue;
                }
                if let Some(found) = done(event) {
                    return Some(found);
                }
            }
        })
        .await
        .ok()
        .flatten()
    }
}

#[test]
fn a_real_run_keeps_the_login_it_was_started_with() {
    assert_eq!(
        own_login(Some("/x/.claude-2".into())),
        Some(json!({"account_id": 1, "config_dir": "/x/.claude-2"}))
    );
    assert_eq!(own_login(Some("".into())), None);
    assert_eq!(own_login(None), None, "the CLI's default folder");
}
