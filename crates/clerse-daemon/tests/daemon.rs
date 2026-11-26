//! End-to-end: real socket, real SQLite, `clerse-fake-claude` replaying recorded fixtures.

use clerse_daemon::{Config, Handle, start};
use clerse_protocol::{
    Event, Node, NodeStatus, Outcome, Request, Response, Role, ServerMsg, encode,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

const WAIT: Duration = Duration::from_secs(10);

// ---------- harness ----------

struct Env {
    dir: tempfile::TempDir,
    daemon: Option<Handle>,
}

impl Env {
    /// Daemon whose `claude` is a wrapper script running fake-claude on `fixture`.
    /// Env for the fake goes in the script, not our process env, so parallel tests don't race.
    async fn new(fixture: &str) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let fixture = format!(
            "{}/../../fixtures/claude/{fixture}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        let script = dir.path().join("claude.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nFAKE_CLAUDE_LOG='{}' FAKE_CLAUDE_FIXTURE='{fixture}' exec '{}' \"$@\"\n",
                dir.path().join("fake.log").display(),
                env!("CARGO_BIN_EXE_clerse-fake-claude"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir(dir.path().join("proj")).unwrap();
        let mut env = Env { dir, daemon: None };
        env.start().await;
        env
    }

    async fn start(&mut self) {
        let d = self.dir.path();
        let config = Config {
            socket: d.join("run/clerse.sock"),
            db_path: d.join("data/clerse.db"),
            claude_bin: d.join("claude.sh"),
        };
        self.daemon = Some(start(config).await.expect("daemon starts"));
    }

    async fn restart(&mut self) {
        self.daemon.take().unwrap().shutdown().await;
        self.start().await;
    }

    async fn client(&self) -> Client {
        let s = UnixStream::connect(self.dir.path().join("run/clerse.sock"))
            .await
            .unwrap();
        let (rd, wr) = s.into_split();
        Client {
            lines: BufReader::new(rd).lines(),
            wr,
            next_id: 1,
            events: VecDeque::new(),
        }
    }

    fn proj(&self) -> PathBuf {
        self.dir.path().join("proj")
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("fake.log")).unwrap_or_default()
    }
}

struct Client {
    lines: Lines<BufReader<OwnedReadHalf>>,
    wr: OwnedWriteHalf,
    next_id: u64,
    /// Events read while waiting for a response, kept for `wait_event`.
    events: VecDeque<Event>,
}

impl Client {
    async fn read(&mut self) -> ServerMsg {
        let line = tokio::time::timeout(WAIT, self.lines.next_line())
            .await
            .expect("daemon answered in time")
            .unwrap()
            .expect("connection open");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad server line {line}: {e}"))
    }

    async fn raw(&mut self, line: &str) -> Response {
        self.wr.write_all(line.as_bytes()).await.unwrap();
        loop {
            match self.read().await {
                ServerMsg::Response(r) => return r,
                ServerMsg::Event(e) => self.events.push_back(e),
            }
        }
    }

    async fn try_call(&mut self, method: &str, params: Value) -> Result<Value, (String, String)> {
        let id = self.next_id;
        self.next_id += 1;
        let req: Request =
            serde_json::from_value(json!({"id": id, "method": method, "params": params})).unwrap();
        let r = self.raw(&encode(&req)).await;
        assert_eq!(r.id, id);
        match r.outcome {
            Outcome::Result(v) => Ok(v),
            Outcome::Error(e) => Err((e.code, e.message)),
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.try_call(method, params)
            .await
            .unwrap_or_else(|e| panic!("{method} failed: {e:?}"))
    }

    /// Returns the first event matching `pred`, discarding earlier ones.
    async fn wait_event(&mut self, pred: impl Fn(&Event) -> bool) -> Event {
        while let Some(e) = self.events.pop_front() {
            if pred(&e) {
                return e;
            }
        }
        loop {
            if let ServerMsg::Event(e) = self.read().await
                && pred(&e)
            {
                return e;
            }
        }
    }

    /// Add the project, subscribe, and return (project_id, root draft node id).
    async fn setup(&mut self, proj: &Path) -> (i64, i64) {
        let p = self.call("project.add", json!({"path": proj})).await;
        let pid = p["id"].as_i64().unwrap();
        self.call("events.subscribe", json!({"project_id": pid}))
            .await;
        let root = self.call("branch.create", json!({"project_id": pid})).await;
        (pid, root["id"].as_i64().unwrap())
    }

    /// turn.send, then wait for its Result. Returns the assistant node id.
    async fn turn(&mut self, node_id: i64, prompt: &str) -> i64 {
        let started = self
            .call("turn.send", json!({"node_id": node_id, "prompt": prompt}))
            .await;
        let aid = started["assistant_node"]["id"].as_i64().unwrap();
        self.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
            .await;
        aid
    }

    async fn nodes(&mut self, pid: i64) -> Vec<Node> {
        serde_json::from_value(self.call("node.list", json!({"project_id": pid})).await).unwrap()
    }

    async fn control_request(&mut self) -> clerse_protocol::PermissionRequest {
        match self
            .wait_event(|e| matches!(e, Event::ControlRequest(_)))
            .await
        {
            Event::ControlRequest(r) => r,
            _ => unreachable!(),
        }
    }

    async fn resolved(&mut self) -> (bool, String) {
        match self
            .wait_event(|e| matches!(e, Event::PermissionResolved { .. }))
            .await
        {
            Event::PermissionResolved {
                allowed, reason, ..
            } => (allowed, reason),
            _ => unreachable!(),
        }
    }
}

fn sid_of(nodes: &[Node], id: i64) -> String {
    nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .claude_session_id
        .clone()
        .unwrap()
}

// ---------- SPEC §6.1 ----------

#[tokio::test]
async fn projects_start_empty_and_add_is_idempotent() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    assert_eq!(c.call("project.list", json!({})).await, json!([]));
    let p = c.call("project.add", json!({"path": env.proj()})).await;
    assert_eq!(p["name"], "proj");
    // Same dir through a different spelling → same project.
    let again = c
        .call("project.add", json!({"path": env.proj().join("../proj")}))
        .await;
    assert_eq!(again, p);
    assert_eq!(c.call("project.list", json!({})).await, json!([p]));
    let missing = c
        .try_call("project.add", json!({"path": env.proj().join("nope")}))
        .await;
    assert_eq!(missing.unwrap_err().0, "bad_request");
}

#[tokio::test]
async fn turn_streams_deltas_and_persists_done_node() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call(
            "turn.send",
            json!({"node_id": root, "prompt": "say clerse-ok"}),
        )
        .await;
    assert_eq!(
        started["user_node"]["id"], root,
        "draft is filled, not duplicated"
    );
    let aid = started["assistant_node"]["id"].as_i64().unwrap();

    let mut text = String::new();
    loop {
        match c.wait_event(|_| true).await {
            Event::AssistantDelta { node_id, text: t } if node_id == aid => text.push_str(&t),
            Event::ToolUse { name, .. } => assert_eq!(name, "Bash"),
            Event::Result { node_id, .. } if node_id == aid => break,
            _ => {}
        }
    }
    assert_eq!(text, "clerse-ok");

    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.len(), 2);
    let (u, a) = (&nodes[0], &nodes[1]);
    assert_eq!(
        (u.role, u.status, u.content.text.as_str()),
        (Role::User, NodeStatus::Done, "say clerse-ok")
    );
    assert_eq!(
        (a.role, a.status, a.parent_id),
        (Role::Assistant, NodeStatus::Done, Some(root))
    );
    assert_eq!(a.content.text, "clerse-ok");
    assert!(a.claude_session_id.as_deref().unwrap().starts_with("fake-"));
    assert_eq!(a.content.model.as_deref(), Some("claude-haiku-5-5"));
    assert!(a.content.cost_usd.unwrap() > 0.0);
    assert_eq!(a.content.tools[0].result.as_deref(), Some("clerse-ok"));
    let first_stdin = env
        .log()
        .lines()
        .find(|l| l.starts_with("stdin "))
        .unwrap()
        .to_owned();
    let msg: Value = serde_json::from_str(&first_stdin["stdin ".len()..]).unwrap();
    assert_eq!(
        msg,
        json!({"type": "user", "message": {"role": "user", "content": "say clerse-ok"}})
    );
}

#[tokio::test]
async fn branches_resume_parent_session_with_fork() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;

    let b1 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await;
    let b2 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await;
    let a2 = c.turn(b1["id"].as_i64().unwrap(), "left").await;
    let a3 = c.turn(b2["id"].as_i64().unwrap(), "right").await;

    let nodes = c.nodes(pid).await;
    let parent_sid = sid_of(&nodes, a1);
    let resume = format!("--resume {parent_sid} --fork-session");
    assert_eq!(env.log().matches(&resume).count(), 2, "log:\n{}", env.log());
    // Each branch got its own session: they can't see each other's turns.
    assert_ne!(sid_of(&nodes, a2), sid_of(&nodes, a3));
    assert_ne!(sid_of(&nodes, a2), parent_sid);
    let order: Vec<i64> = nodes.iter().map(|n| n.id).collect();
    assert_eq!(
        order,
        vec![
            root,
            a1,
            b1["id"].as_i64().unwrap(),
            a2,
            b2["id"].as_i64().unwrap(),
            a3
        ]
    );

    let other = c.call("project.add", json!({"path": env.dir.path()})).await;
    let cross = c
        .try_call(
            "branch.create",
            json!({"project_id": other["id"], "parent_id": a1}),
        )
        .await;
    assert_eq!(cross.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn restart_keeps_tree_and_content() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hello").await;
    let before = c.nodes(pid).await;
    drop(c);

    env.restart().await;
    let mut c = env.client().await;
    assert_eq!(c.nodes(pid).await, before);
}

#[tokio::test]
async fn restart_mid_turn_marks_node_error() {
    let mut env = Env::new("deny").await; // blocks on its control_request
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    c.control_request().await;
    drop(c);

    env.restart().await;
    let mut c = env.client().await;
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Error);
    assert_eq!(
        a.content.error.as_deref(),
        Some("daemon restarted mid-turn")
    );
}

#[tokio::test]
async fn deny_ends_turn_gracefully() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    assert_eq!(
        (req.tool_name.as_str(), req.node_id),
        ("Write", started["assistant_node"]["id"].as_i64().unwrap())
    );
    // A second client sees it as pending on subscribe.
    let mut c2 = env.client().await;
    let pending = c2
        .call("events.subscribe", json!({"project_id": pid}))
        .await;
    assert_eq!(pending[0]["request_id"], json!(req.request_id));

    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    assert!(!c.resolved().await.0);
    c.wait_event(|e| {
        matches!(
            e,
            Event::Result {
                is_error: false,
                ..
            }
        )
    })
    .await;
    assert!(
        env.log().contains(r#""behavior":"deny""#),
        "log:\n{}",
        env.log()
    );
    assert_eq!(c.nodes(pid).await[1].status, NodeStatus::Done);
    let again = c
        .try_call(
            "permission.respond",
            json!({"request_id": req.request_id, "decision": "allow"}),
        )
        .await;
    assert_eq!(again.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn ask_user_question_answers_pass_through() {
    let env = Env::new("ask").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "ask me"}))
        .await;
    let req = c.control_request().await;
    assert_eq!(req.tool_name, "AskUserQuestion");
    let mut input = req.input.clone();
    input["answers"] = json!({"Do you prefer red or blue?": "Blue"});
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "allow", "updated_input": input}),
    )
    .await;
    assert!(c.resolved().await.0);
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let log = env.log();
    let resp = log
        .lines()
        .find(|l| l.contains("control_response"))
        .expect("response logged");
    assert!(
        resp.contains(r#""behavior":"allow""#)
            && resp.contains(r#""answers":{"Do you prefer red or blue?":"Blue"}"#),
        "{resp}"
    );
}

#[tokio::test]
async fn unanswered_request_is_denied_after_timeout() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "permission_timeout_secs", "value": 1}),
    )
    .await;
    assert_eq!(
        c.call(
            "settings.get",
            json!({"scope": "global", "key": "permission_timeout_secs"})
        )
        .await,
        json!(1)
    );
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    assert!(req.deadline_ms - clerse_now() <= 1100);
    let (allowed, reason) = c.resolved().await;
    assert!(!allowed && reason.contains("timed out"), "{reason}");
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert!(
        env.log().contains("Timed out waiting for approval"),
        "log:\n{}",
        env.log()
    );
}

#[tokio::test]
async fn allow_always_auto_allows_next_request() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "allow_always"}),
    )
    .await;
    let a1 = c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let Event::Result { node_id: a1, .. } = a1 else {
        unreachable!()
    };

    c.call("turn.send", json!({"node_id": a1, "prompt": "write again"}))
        .await;
    let ev = c
        .wait_event(|e| {
            matches!(
                e,
                Event::ControlRequest(_) | Event::PermissionResolved { allowed: true, .. }
            )
        })
        .await;
    assert!(
        matches!(ev, Event::PermissionResolved { .. }),
        "should not ask again: {ev:?}"
    );
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert_eq!(
        env.log().matches(r#""behavior":"allow""#).count(),
        2,
        "log:\n{}",
        env.log()
    );
}

#[tokio::test]
async fn second_turn_while_running_is_busy() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    let other = c.call("branch.create", json!({"project_id": pid})).await;
    let busy = c
        .try_call("turn.send", json!({"node_id": other["id"], "prompt": "hi"}))
        .await;
    assert_eq!(busy.unwrap_err().0, "busy");
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
}

#[tokio::test]
async fn bad_input_is_rejected() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let ws = c
        .try_call("turn.send", json!({"node_id": root, "prompt": "  \n\t"}))
        .await;
    assert_eq!(ws.unwrap_err().0, "bad_request");
    let missing = c
        .try_call("turn.send", json!({"node_id": 999, "prompt": "hi"}))
        .await;
    assert_eq!(missing.unwrap_err().0, "not_found");
    // Busy flag released after rejections: a real turn still works.
    c.turn(root, "ok").await;

    let junk = c.raw("this is not json\n").await;
    assert!(
        matches!(junk, Response { id: 0, outcome: Outcome::Error(e) } if e.code == "bad_request")
    );
    let unknown = c.raw("{\"id\":42,\"method\":\"nope\"}\n").await;
    assert!(matches!(
        unknown,
        Response {
            id: 42,
            outcome: Outcome::Error(_)
        }
    ));
}

#[tokio::test]
async fn second_daemon_on_live_socket_refuses_to_start() {
    let env = Env::new("allow").await;
    let d = env.dir.path();
    let config = Config {
        socket: d.join("run/clerse.sock"),
        db_path: d.join("other.db"),
        claude_bin: "x".into(),
    };
    let err = start(config).await.err().expect("must refuse");
    assert!(err.to_string().contains("already listening"), "{err}");
    // Socket dir is private to the user.
    let mode = std::fs::metadata(d.join("run"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

fn clerse_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[tokio::test]
async fn spawn_failure_errors_node_and_next_turn_replays_history() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let good = c.turn(root, "remember 42").await;

    let bogus = env.dir.path().join("no-such-claude");
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": bogus}),
    )
    .await;
    let started = c
        .call("turn.send", json!({"node_id": good, "prompt": "and then?"}))
        .await;
    let bad = started["assistant_node"]["id"].as_i64().unwrap();
    let ev = c.wait_event(|e| matches!(e, Event::Error { .. })).await;
    assert!(
        matches!(&ev, Event::Error { node_id: Some(n), message } if *n == bad && message.contains("failed to start")),
        "{ev:?}"
    );
    let n = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == bad)
        .unwrap();
    assert_eq!(n.status, NodeStatus::Error);

    // Continuing from the errored node: no session to resume, so the history is replayed as text.
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": ""}),
    )
    .await;
    c.turn(bad, "retry").await;
    let log = env.log();
    let argv = log.lines().rfind(|l| l.starts_with("argv ")).unwrap();
    assert!(!argv.contains("--resume"), "{argv}");
    let prompt = log.lines().rfind(|l| l.starts_with("stdin ")).unwrap();
    for part in [
        "Earlier conversation",
        "User: remember 42",
        "Assistant: clerse-ok",
        "User: and then?",
        "retry",
    ] {
        assert!(prompt.contains(part), "missing {part:?} in {prompt}");
    }
}
