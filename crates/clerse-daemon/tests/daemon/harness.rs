//! Shared by the test files: `Env` (a daemon on a temp dir with a fake `claude`), `Client` (a
//! socket connection), fixture line builders, and helpers more than one file uses.

use clerse_daemon::{Config, Handle, guard_with, start};
use clerse_protocol::{
    ErrorCode, Event, Node, NodeStatus, Outcome, Request, Response, ServerMsg, ToolPermission,
    encode,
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

pub struct Env {
    pub dir: tempfile::TempDir,
    pub daemon: Option<Handle>,
    /// The Codex the daemon finds at its start; `None`: none.
    pub codex_bin: Option<PathBuf>,
    /// The same for Antigravity.
    pub agy_bin: Option<PathBuf>,
}

impl Env {
    /// Daemon whose `claude` is a wrapper script running fake-claude on `fixture`.
    /// Env for the fake goes in the script, not our process env, so parallel tests don't race.
    pub async fn new(fixture: &str) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = format!(
            "{}/../../dev/fixtures/claude/{fixture}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        Env::build(dir, &path, "").await
    }

    /// Same, with `FAKE_CLAUDE_CONTEXT` set: the answer to `get_context_usage` (a path, or `silent`).
    pub async fn with_context(fixture: &str, context: &str) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = format!(
            "{}/../../dev/fixtures/claude/{fixture}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        Env::build(dir, &path, &format!("FAKE_CLAUDE_CONTEXT='{context}'")).await
    }

    /// Fresh processes replay `fixture`; one started with `--resume` replays `resumed`.
    pub async fn with_resumed(fixture: &str, resumed: &str) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = |f: &str| {
            format!(
                "{}/../../dev/fixtures/claude/{f}.ndjson",
                env!("CARGO_MANIFEST_DIR")
            )
        };
        let extra = format!("FAKE_CLAUDE_RESUMED_FIXTURE='{}'", path(resumed));
        Env::build(dir, &path(fixture), &extra).await
    }

    /// `fixture` for turns, `aside` for side questions (spawns with `--permission-prompts`);
    /// `extra` is more env for the fake (for example `FAKE_CLAUDE_DELAY_MS='400'`).
    pub async fn with_aside(fixture: &str, aside: &str, extra: &str) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = |f: &str| {
            format!(
                "{}/../../dev/fixtures/claude/{f}.ndjson",
                env!("CARGO_MANIFEST_DIR")
            )
        };
        let extra = format!("FAKE_CLAUDE_ASIDE_FIXTURE='{}' {extra}", path(aside));
        Env::build(dir, &path(fixture), &extra).await
    }

    /// Same, replaying NDJSON lines written for this test (see `text_line` & co).
    pub async fn synthetic(lines: &[String]) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.ndjson");
        std::fs::write(&path, lines.join("\n")).unwrap();
        Env::build(dir, path.to_str().unwrap(), "").await
    }

    pub async fn build(dir: tempfile::TempDir, fixture: &str, extra_env: &str) -> Env {
        let script = dir.path().join("claude.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nFAKE_CLAUDE_LOG='{}' FAKE_CLAUDE_FIXTURE='{fixture}' {} exec '{}' \"$@\"\n",
                dir.path().join("fake.log").display(),
                extra_env,
                env!("CARGO_BIN_EXE_clerse-fake-claude"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir(dir.path().join("proj")).unwrap();
        let mut env = Env {
            dir,
            daemon: None,
            codex_bin: None,
            agy_bin: None,
        };
        env.start().await;
        env
    }

    pub async fn start(&mut self) {
        guard_with(env!("CARGO_BIN_EXE_clerse-daemon").into());
        let d = self.dir.path();
        // After a restart the lock can look held for a few ms: another test's fork() briefly
        // duplicates the lock fd into its child until exec. Real daemons don't restart in-process.
        for _ in 0..200 {
            let config = Config {
                socket: d.join("run/clerse.sock"),
                db_path: d.join("data/clerse.db"),
                claude_bin: d.join("claude.sh"),
                codex_bin: self.codex_bin.clone(),
                agy_bin: self.agy_bin.clone(),
                transcripts_dir: d.join("transcripts"),
                agent_tools: Some(env!("CARGO_BIN_EXE_clerse-daemon").into()),
            };
            match start(config).await {
                Ok(h) => return self.daemon = Some(h),
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                    tokio::time::sleep(Duration::from_millis(10)).await
                }
                Err(e) => panic!("daemon starts: {e}"),
            }
        }
        panic!("daemon never got the socket lock");
    }

    pub async fn restart(&mut self) {
        self.daemon.take().unwrap().shutdown().await;
        self.start().await;
    }

    pub async fn client(&self) -> Client {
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

    /// The CLI's next processes use more than 4 MB, held by something they start; alone they use
    /// little. The file returned is there once one holds it.
    pub fn cli_holds_memory(&self) -> PathBuf {
        let cli = self.dir.path().join("claude.sh");
        let ready = self.dir.path().join("ready");
        let holds = format!(
            "#!/bin/sh\nsh -c 'x=$(head -c 4000000 /dev/zero | tr \"\\0\" a); touch \"{}\"; sleep 600; echo $x' \
             >/dev/null 2>&1 </dev/null &\n",
            ready.display()
        );
        let script = std::fs::read_to_string(&cli).unwrap();
        std::fs::write(&cli, script.replacen("#!/bin/sh\n", &holds, 1)).unwrap();
        ready
    }

    pub fn proj(&self) -> PathBuf {
        self.dir.path().join("proj")
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("fake.log")).unwrap_or_default()
    }
}

/// An error code as it is spelled on the wire (`bad_request`, `not_found`, ...): these tests pin
/// the protocol text a client sees, not only the Rust type.
pub fn wire_code(code: ErrorCode) -> String {
    match serde_json::to_value(code) {
        Ok(Value::String(s)) => s,
        other => panic!("an error code serializes to a string: {other:?}"),
    }
}

pub struct Client {
    pub lines: Lines<BufReader<OwnedReadHalf>>,
    pub wr: OwnedWriteHalf,
    pub next_id: u64,
    /// Events read while waiting for a response, kept for `wait_event`.
    pub events: VecDeque<Event>,
}

impl Client {
    pub async fn read(&mut self) -> ServerMsg {
        let line = tokio::time::timeout(WAIT, self.lines.next_line())
            .await
            .expect("daemon answered in time")
            .unwrap()
            .expect("connection open");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad server line {line}: {e}"))
    }

    pub async fn raw(&mut self, line: &str) -> Response {
        self.wr.write_all(line.as_bytes()).await.unwrap();
        loop {
            match self.read().await {
                ServerMsg::Response(r) => return r,
                ServerMsg::Event(e) => self.events.push_back(*e),
            }
        }
    }

    pub async fn try_call(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, (String, String)> {
        let id = self.next_id;
        self.next_id += 1;
        let req: Request =
            serde_json::from_value(json!({"id": id, "method": method, "params": params})).unwrap();
        let r = self.raw(&encode(&req)).await;
        assert_eq!(r.id, id);
        match r.outcome {
            Outcome::Result(v) => Ok(v),
            Outcome::Error(e) => Err((wire_code(e.code), e.message)),
        }
    }

    /// Sends all `calls` at once: what they gave, in this order.
    pub async fn burst(&mut self, calls: &[(&str, Value)]) -> Vec<Value> {
        let first = self.next_id;
        self.next_id += calls.len() as u64;
        let line = |(id, (method, params)): (u64, &(&str, Value))| {
            format!(
                "{}\n",
                json!({"id": id, "method": method, "params": params})
            )
        };
        let lines: String = (first..).zip(calls).map(line).collect();
        let mut answers = vec![self.raw(&lines).await];
        while answers.len() < calls.len() {
            answers.push(self.raw("").await);
        }
        answers.sort_by_key(|r| r.id);
        let given = |r: Response| match r.outcome {
            Outcome::Result(v) => v,
            Outcome::Error(e) => panic!("call {} failed: {e:?}", r.id),
        };
        answers.into_iter().map(given).collect()
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Value {
        self.try_call(method, params)
            .await
            .unwrap_or_else(|e| panic!("{method} failed: {e:?}"))
    }

    /// Returns the first event matching `pred`, discarding earlier ones.
    pub async fn wait_event(&mut self, pred: impl Fn(&Event) -> bool) -> Event {
        while let Some(e) = self.events.pop_front() {
            if pred(&e) {
                return e;
            }
        }
        loop {
            if let ServerMsg::Event(e) = self.read().await
                && pred(&e)
            {
                return *e;
            }
        }
    }

    /// Add the project, subscribe, and return (project_id, root draft node id).
    pub async fn setup(&mut self, proj: &Path) -> (i64, i64) {
        let p = self.call("project.add", json!({"path": proj})).await;
        let pid = p["id"].as_i64().unwrap();
        self.call("events.subscribe", json!({"project_id": pid}))
            .await;
        let root = self.call("branch.create", json!({"project_id": pid})).await;
        (pid, root["id"].as_i64().unwrap())
    }

    /// turn.send, then wait for its Result. Returns the assistant node id.
    pub async fn turn(&mut self, node_id: i64, prompt: &str) -> i64 {
        let started = self
            .call("turn.send", json!({"node_id": node_id, "prompt": prompt}))
            .await;
        let aid = started["assistant_node"]["id"].as_i64().unwrap();
        self.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
            .await;
        aid
    }

    /// `turn.send` with extra params (`model`, `effort`), then wait for its Result.
    pub async fn turn_with(&mut self, node_id: i64, prompt: &str, extra: Value) -> (i64, i64) {
        let mut params = json!({"node_id": node_id, "prompt": prompt});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let started = self.call("turn.send", params).await;
        let aid = started["assistant_node"]["id"].as_i64().unwrap();
        self.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
            .await;
        (started["user_node"]["id"].as_i64().unwrap(), aid)
    }

    /// `turn.resend` with these params, until its reply is there: (message, reply).
    pub async fn resent(&mut self, params: Value) -> (i64, i64) {
        let started = self.call("turn.resend", params).await;
        let [user, reply] =
            ["user_node", "assistant_node"].map(|n| started[n]["id"].as_i64().unwrap());
        self.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == reply))
            .await;
        (user, reply)
    }

    pub async fn nodes(&mut self, pid: i64) -> Vec<Node> {
        serde_json::from_value(self.call("node.list", json!({"project_id": pid})).await).unwrap()
    }

    pub async fn control_request(&mut self) -> clerse_protocol::PermissionRequest {
        match self
            .wait_event(|e| matches!(e, Event::ControlRequest(_)))
            .await
        {
            Event::ControlRequest(r) => r,
            _ => unreachable!(),
        }
    }

    pub async fn resolved(&mut self) -> (bool, String) {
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

impl Env {
    /// `CLAUDE_CODE_TASK_LIST_ID` of the n-th `claude` process this env started (0-based).
    pub fn task_list(&self, n: usize) -> String {
        self.log()
            .lines()
            .filter_map(|l| l.strip_prefix("task_list "))
            .nth(n)
            .unwrap_or_else(|| panic!("no task_list line {n}:\n{}", self.log()))
            .to_owned()
    }

    /// The argv line of the n-th `claude` process this env started (0-based).
    pub fn argv(&self, n: usize) -> String {
        self.log()
            .lines()
            .filter(|l| l.starts_with("argv "))
            .nth(n)
            .unwrap_or_else(|| panic!("no argv line {n}:\n{}", self.log()))
            .to_owned()
    }
}

pub fn init_line() -> String {
    json!({"type":"system","subtype":"init","session_id":"s","model":"m"}).to_string()
}

pub fn text_start_line() -> String {
    json!({"type":"stream_event","parent_tool_use_id":null,
        "event":{"type":"content_block_start","content_block":{"type":"text"}}})
    .to_string()
}

pub fn delta_line(t: &str) -> String {
    json!({"type":"stream_event","parent_tool_use_id":null,
        "event":{"type":"content_block_delta","delta":{"type":"text_delta","text":t}}})
    .to_string()
}

pub fn assistant_text_line(t: &str) -> String {
    json!({"type":"assistant","parent_tool_use_id":null,
        "message":{"content":[{"type":"text","text":t}]}})
    .to_string()
}

pub fn tool_use_line(id: &str) -> String {
    json!({"type":"assistant","parent_tool_use_id":null,
        "message":{"content":[{"type":"tool_use","id":id,"name":"Bash","input":{}}]}})
    .to_string()
}

pub fn tool_result_line(id: &str) -> String {
    json!({"type":"user","parent_tool_use_id":null,
        "message":{"content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]}})
    .to_string()
}

pub fn ask_line(id: &str) -> String {
    json!({"type":"control_request","request_id":id,"request":{"subtype":"can_use_tool",
        "tool_name":"Bash","input":{"command":"ls"}}})
    .to_string()
}

pub fn result_line(t: &str) -> String {
    json!({"type":"result","is_error":false,"result":t,"session_id":"s"}).to_string()
}

/// The permission of the (single) tool of the last node that has one.
pub fn perm_of(nodes: &[Node]) -> ToolPermission {
    nodes
        .iter()
        .rev()
        .flat_map(|n| n.content.tools.iter())
        .find_map(|t| t.permission.clone())
        .expect("a tool with a permission")
}

pub fn sid_of(nodes: &[Node], id: i64) -> String {
    nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .claude_session_id
        .clone()
        .unwrap()
}

pub fn clerse_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

pub fn last_stdin(env: &Env) -> String {
    env.log()
        .lines()
        .rfind(|l| l.starts_with("stdin ") && !l.contains("get_context_usage"))
        .unwrap()
        .to_owned()
}

/// Two turns: root U0 -> A1 -> U2 -> A2. Returns (pid, a1, u2).
pub async fn two_turns(env: &Env, c: &mut Client) -> (i64, i64, i64) {
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let a2 = c.turn(a1, "second").await;
    let u2 = c
        .nodes(pid)
        .await
        .iter()
        .find(|n| n.id == a2)
        .unwrap()
        .parent_id
        .unwrap();
    (pid, a1, u2)
}

impl Client {
    /// A new empty chat (root draft) in project `pid`.
    pub async fn new_chat(&mut self, pid: i64) -> i64 {
        let n = self.call("branch.create", json!({"project_id": pid})).await;
        n["id"].as_i64().unwrap()
    }

    pub async fn start(&mut self, node: i64, prompt: &str) -> Result<Value, (String, String)> {
        self.try_call("turn.send", json!({"node_id": node, "prompt": prompt}))
            .await
    }

    pub async fn finished(&mut self, aid: i64) -> Event {
        self.wait_event(|e| match e {
            Event::Result { node_id, .. }
            | Event::Error {
                node_id: Some(node_id),
                ..
            } => *node_id == aid,
            _ => false,
        })
        .await
    }
}

/// 8 bytes of a PNG header: valid base64, not a real picture (the fake CLI does not decode it).
pub const PNG_B64: &str = "iVBORw0KGgo=";

impl Client {
    pub async fn aside_done(&mut self, id: i64) -> Value {
        match self
            .wait_event(|e| {
                matches!(e, Event::AsideUpdated { aside }
                    if aside.id == id && aside.status != NodeStatus::Streaming)
            })
            .await
        {
            Event::AsideUpdated { aside } => serde_json::to_value(aside).unwrap(),
            _ => unreachable!(),
        }
    }
}

/// From now on every CLI that the script `cli` starts has a command running as `claude` runs its own: in
/// a session of its own, so not in the CLI's process group.
pub fn give_command(cli: &Path) {
    let script = std::fs::read_to_string(cli).unwrap();
    let run =
        "#!/bin/sh\nsetsid sleep 600 >/dev/null 2>&1 </dev/null &\necho $! >> \"$0.commands\"\n";
    std::fs::write(cli, script.replacen("#!/bin/sh\n", run, 1)).unwrap();
}

/// Waits until the one command of [`give_command`] has ended.
pub async fn command_gone(cli: &Path, when: &str) {
    let pids = std::fs::read_to_string(format!("{}.commands", cli.display())).unwrap();
    let [pid] = pids.lines().collect::<Vec<_>>()[..] else {
        panic!("{when}: not one: {pids}")
    };
    for _ in 0..500 {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        if stat.is_empty() || stat.contains(") Z ") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{when}: the command {pid} lives on");
}

pub async fn setting(c: &mut Client, key: &str, value: Value) {
    c.call(
        "settings.set",
        json!({"scope": "global", "key": key, "value": value}),
    )
    .await;
}

pub fn spawns(env: &Env) -> usize {
    env.log().matches("argv ").count()
}
