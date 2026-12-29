use crate::run::RealRun;
use clerse_daemon::{Config, Handle, start};
use clerse_protocol::{
    Aside, Event, Node, NodeId, NodeStatus, Outcome, PermissionRequest, Request, ServerMsg, encode,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

pub(crate) async fn run_daemon(run: &RealRun) -> (Handle, Client) {
    start_daemon(run, None).await
}

pub(crate) async fn run_daemon_with_agent_tools(run: &RealRun) -> (Handle, Client) {
    start_daemon(run, Some(env!("CARGO_BIN_EXE_clerse-daemon").into())).await
}

async fn start_daemon(run: &RealRun, agent_tools: Option<PathBuf>) -> (Handle, Client) {
    let socket = run.dir().join("run/clerse.sock");
    clerse_daemon::guard_with(env!("CARGO_BIN_EXE_clerse-daemon").into());
    let daemon = start(Config {
        socket: socket.clone(),
        db_path: run.dir().join("data/clerse.db"),
        clerse_home: run.dir().join("clerse-home"),
        claude_bin: run.claude_bin().to_owned(),
        codex_bin: None,
        find_agy: std::sync::Arc::new(|| None),
        transcripts_dir: run.dir().join("transcripts"),
        trash: None,
        agent_tools,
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

/// The daemon ignores an inherited `CLAUDE_CONFIG_DIR` (ADR 0025): without this the run would spend on the
/// CLI's default login. Only the path is handed on; nothing in the folder is read.
fn own_login(config_dir: Option<OsString>) -> Option<Value> {
    let dir = config_dir.filter(|d| !d.is_empty())?;
    let dir = (dir.into_string()).expect("CLAUDE_CONFIG_DIR is UTF-8: refusing another login");
    Some(json!({"account_id": 1, "config_dir": dir}))
}

pub(crate) struct AllowedCall {
    pub reply: NodeId,
    pub tool: String,
    pub input: Value,
}

impl AllowedCall {
    fn is(&self, asked: &PermissionRequest) -> bool {
        asked.agent_id.is_none()
            && asked.node_id == self.reply
            && asked.tool_name == self.tool
            && asked.input == self.input
    }
}

pub(crate) struct Client {
    lines: Lines<BufReader<OwnedReadHalf>>,
    wr: OwnedWriteHalf,
    next_id: u64,
    events: VecDeque<Event>,
    pub allowed: Option<AllowedCall>,
}

impl Client {
    async fn connect(socket: &Path) -> Client {
        let stream = UnixStream::connect(socket).await;
        let mut c = Client::over(stream.expect("connect to the daemon"));
        let key = clerse_protocol::read_key(&clerse_protocol::key_path(socket));
        let key = key.expect("the key of the daemon");
        c.call("daemon.version", json!({"key": key})).await;
        c
    }

    fn over(stream: UnixStream) -> Client {
        let (rd, wr) = stream.into_split();
        Client {
            lines: BufReader::new(rd).lines(),
            wr,
            next_id: 1,
            events: VecDeque::new(),
            allowed: None,
        }
    }

    async fn next(&mut self) -> Option<ServerMsg> {
        let line = self.lines.next_line().await.ok()??;
        Some(serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad server line {line}: {e}")))
    }

    pub(crate) async fn call(&mut self, method: &str, params: Value) -> Value {
        self.try_call(method, params)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }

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
                Some(ServerMsg::Event(e)) => self.events.push_back(e.event),
                None => return Err(format!("{method}: the daemon closed the connection")),
            }
        }
    }

    pub(crate) async fn new_chat(&mut self, proj: &Path) -> (i64, i64) {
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

    pub(crate) async fn send(&mut self, node_id: i64, prompt: &str) -> i64 {
        self.send_with(node_id, prompt, json!({})).await
    }

    pub(crate) async fn send_with(&mut self, node_id: i64, prompt: &str, options: Value) -> i64 {
        let mut params = json!({"node_id": node_id, "prompt": prompt});
        params
            .as_object_mut()
            .unwrap()
            .extend(options.as_object().expect("options is an object").clone());
        let started = self.call("turn.send", params).await;
        started["assistant_node"]["id"].as_i64().unwrap()
    }

    pub(crate) async fn aside(&mut self, node_id: i64, prompt: &str) -> i64 {
        let aside = self
            .call("aside.ask", json!({"node_id": node_id, "prompt": prompt}))
            .await;
        aside["id"].as_i64().unwrap()
    }

    pub(crate) async fn ended(&mut self, id: i64, wait: Duration) -> Option<Node> {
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

    pub(crate) async fn wrote(&mut self, id: i64, bytes: usize, wait: Duration) -> bool {
        let mut seen = 0;
        self.wait_for(wait, |e| match e {
            Event::AssistantDelta { node_id, text, .. } if node_id == id => {
                seen += text.len();
                (seen >= bytes).then_some(())
            }
            _ => None,
        })
        .await
        .is_some()
    }

    pub(crate) async fn aside_ended(&mut self, id: i64, wait: Duration) -> Option<Aside> {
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

    pub(crate) async fn wait_for<T>(
        &mut self,
        wait: Duration,
        mut done: impl FnMut(Event) -> Option<T>,
    ) -> Option<T> {
        tokio::time::timeout(wait, async {
            loop {
                let event = match self.events.pop_front() {
                    Some(e) => e,
                    None => match self.next().await? {
                        ServerMsg::Event(e) => e.event,
                        ServerMsg::Response(_) => continue,
                    },
                };
                if let Event::ControlRequest(req) = &event {
                    let id = &req.request_id;
                    let decision = match self.allowed.take_if(|call| call.is(req)) {
                        Some(_) => json!({"request_id": id, "decision": "allow"}),
                        None => json!({"request_id": id, "decision": "deny",
                            "message": "real-tier recording: not approved"}),
                    };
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

#[tokio::test]
async fn a_yes_is_for_one_call_and_only_once() {
    let (ours, theirs) = UnixStream::pair().expect("a pair of sockets");
    let mut c = Client::over(ours);
    let named = json!({"to": 3, "text": "Is it done?"});
    c.allowed = Some(AllowedCall {
        reply: 7,
        tool: "mcp__clerse__send_message".into(),
        input: named.clone(),
    });
    let send = "mcp__clerse__send_message";
    let cases = [
        ("another chat asks", 8, None, send, named.clone(), "deny"),
        ("an agent asks", 7, Some(1), send, named.clone(), "deny"),
        (
            "another tool",
            7,
            None,
            "mcp__clerse__open_chat",
            named.clone(),
            "deny",
        ),
        (
            "to another chat",
            7,
            None,
            send,
            json!({"to": 4, "text": "Is it done?"}),
            "deny",
        ),
        (
            "another text",
            7,
            None,
            send,
            json!({"to": 3, "text": "Is it done"}),
            "deny",
        ),
        (
            "more in it",
            7,
            None,
            send,
            json!({"to": 3, "text": "Is it done?", "now": true}),
            "deny",
        ),
        ("the call", 7, None, send, named.clone(), "allow"),
        ("the call again", 7, None, send, named, "deny"),
    ];
    let expected = cases
        .clone()
        .map(|(what, .., answer)| (what, json!(answer)));
    let daemon = tokio::spawn(async move {
        let (rd, mut wr) = theirs.into_split();
        let mut lines = BufReader::new(rd).lines();
        let mut answers = Vec::new();
        for (what, node, agent, tool, input, _) in cases {
            let mut asks = json!({"event": "control_request", "request_id": what, "project_id": 1,
                "node_id": node, "tool_name": tool, "input": input});
            if let Some(agent) = agent {
                asks["agent_id"] = json!(agent);
            }
            wr.write_all(format!("{asks}\n").as_bytes()).await.unwrap();
            let said = lines.next_line().await.unwrap().expect("an answer");
            let said: Value = serde_json::from_str(&said).unwrap();
            assert_eq!(said["method"], "permission.respond");
            assert_eq!(said["params"]["request_id"], what);
            answers.push((what, said["params"]["decision"].clone()));
            let done = json!({"id": said["id"], "result": null});
            wr.write_all(format!("{done}\n").as_bytes()).await.unwrap();
        }
        answers
    });
    let ended = c.wait_for(Duration::from_secs(10), |_| None::<()>).await;
    assert_eq!(ended, None, "the daemon hangs up after the last answer");
    assert_eq!(daemon.await.expect("the daemon's part"), expected);
}
