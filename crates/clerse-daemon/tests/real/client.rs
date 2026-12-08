//! The real tier's daemon and socket client. `call` is for setup and fails the test on an error;
//! `ended` returns instead of panicking, so a test can stop the daemon and record its run before
//! any assert.

use crate::run::RealRun;
use clerse_daemon::{Config, Handle, start};
use clerse_protocol::{Event, Node, NodeStatus, Outcome, Request, ServerMsg, encode};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

/// Starts the run's daemon (socket and DB in the run's dir, `claude` = the run's capped wrapper),
/// connects, checks that no `global/claude_bin` setting would run `claude` without that wrapper,
/// and sets the run's model as `global/model`.
pub async fn run_daemon(run: &RealRun) -> (Handle, Client) {
    let socket = run.dir().join("run/clerse.sock");
    let daemon = start(Config {
        socket: socket.clone(),
        db_path: run.dir().join("data/clerse.db"),
        claude_bin: run.claude_bin().to_owned(),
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
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "model", "value": run.model()}),
    )
    .await;
    (daemon, c)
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
        assert!(
            !(method == "settings.set" && params["key"] == "claude_bin"),
            "real tier: setting claude_bin would run claude without the run's cap"
        );
        let id = self.next_id;
        self.next_id += 1;
        let req: Request =
            serde_json::from_value(json!({"id": id, "method": method, "params": params})).unwrap();
        self.wr.write_all(encode(&req).as_bytes()).await.unwrap();
        loop {
            match self.next().await.expect("the daemon answers") {
                ServerMsg::Response(r) if r.id == id => {
                    return match r.outcome {
                        Outcome::Result(v) => v,
                        Outcome::Error(e) => panic!("{method} failed: {}: {}", e.code, e.message),
                    };
                }
                ServerMsg::Response(r) => {
                    panic!("answer to request {} while waiting for {id}", r.id)
                }
                ServerMsg::Event(e) => self.events.push_back(*e),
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
        let started = self
            .call("turn.send", json!({"node_id": node_id, "prompt": prompt}))
            .await;
        started["assistant_node"]["id"].as_i64().unwrap()
    }

    /// Node `id` once it leaves `streaming` (done or error); `None` if that does not happen within
    /// `wait` or the connection closes first.
    pub async fn ended(&mut self, id: i64, wait: Duration) -> Option<Node> {
        let end = |e: Event| match e {
            Event::NodeUpdated { node }
                if node.id == id && node.status != NodeStatus::Streaming =>
            {
                Some(node)
            }
            _ => None,
        };
        if let Some(node) = std::mem::take(&mut self.events).into_iter().find_map(&end) {
            return Some(node);
        }
        tokio::time::timeout(wait, async {
            while let Some(msg) = self.next().await {
                if let ServerMsg::Event(e) = msg
                    && let Some(node) = end(*e)
                {
                    return Some(node);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }
}
