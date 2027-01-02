use clerse_daemon::{Config, Handle, Trash, guard_with, start};
use clerse_protocol::{
    ErrorCode, Event, Node, NodeStatus, Outcome, Request, Response, ServerMsg, ToolPermission,
    encode,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

pub(crate) const WAIT: Duration = Duration::from_secs(10);

pub(crate) struct Env {
    pub dir: tempfile::TempDir,
    pub daemon: Option<Handle>,
    pub codex_bin: Option<PathBuf>,
    pub agy_bin: Option<PathBuf>,
}

impl Env {
    pub(crate) async fn new(fixture: &str) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = format!(
            "{}/../../dev/fixtures/claude/{fixture}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        Env::build(dir, &path, "").await
    }

    pub(crate) async fn with_context(fixture: &str, context: &str) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = format!(
            "{}/../../dev/fixtures/claude/{fixture}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        Env::build(dir, &path, &format!("FAKE_CLAUDE_CONTEXT='{context}'")).await
    }

    pub(crate) async fn with_resumed(fixture: &str, resumed: &str) -> Env {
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

    pub(crate) async fn with_aside(fixture: &str, aside: &str, extra: &str) -> Env {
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

    pub(crate) async fn synthetic(lines: &[String]) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.ndjson");
        std::fs::write(&path, lines.join("\n")).unwrap();
        Env::build(dir, path.to_str().unwrap(), "").await
    }

    pub(crate) async fn build(dir: tempfile::TempDir, fixture: &str, extra_env: &str) -> Env {
        write_fake_claude(dir.path(), fixture, extra_env);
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

    pub(crate) async fn start(&mut self) {
        guard_with(env!("CARGO_BIN_EXE_clerse-daemon").into());
        let d = self.dir.path();
        let agy = self.agy_bin.clone();
        let config = Config {
            socket: d.join("run/clerse.sock"),
            db_path: self.db_path(),
            clerse_home: self.clerse_home(),
            claude_bin: d.join("claude.sh"),
            codex_bin: self.codex_bin.clone(),
            find_agy: Arc::new(move || agy.clone().filter(|bin| bin.is_file())),
            transcripts_dir: d.join("transcripts"),
            trash: Some(Trash::Freedesktop(d.join("Trash"))),
            agent_tools: Some(env!("CARGO_BIN_EXE_clerse-daemon").into()),
        };
        self.daemon = Some(start(config).await.expect("daemon starts"));
    }

    pub(crate) async fn restart(&mut self) {
        self.daemon.take().unwrap().shutdown().await;
        self.start().await;
    }

    pub(crate) fn as_after_a_crash(&self) -> Env {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["data", "proj"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        for file in ["claude.sh", "data/clerse.db", "data/clerse.db-wal"] {
            std::fs::copy(self.dir.path().join(file), dir.path().join(file)).unwrap();
        }
        Env {
            dir,
            daemon: None,
            codex_bin: self.codex_bin.clone(),
            agy_bin: self.agy_bin.clone(),
        }
    }

    pub(crate) fn key(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("run/clerse.sock.key")).unwrap()
    }

    pub(crate) async fn client(&self) -> Client {
        let mut c = self.stranger().await;
        let key = json!({"key": self.key()});
        c.first = Some(c.ask("daemon.version", key).await);
        c
    }

    pub(crate) async fn stranger(&self) -> Client {
        let s = UnixStream::connect(self.dir.path().join("run/clerse.sock"))
            .await
            .unwrap();
        let (rd, wr) = s.into_split();
        Client {
            lines: BufReader::new(rd).lines(),
            wr,
            next_id: 1,
            events: VecDeque::new(),
            first: None,
            wait: WAIT,
        }
    }

    pub(crate) fn cli_holds_memory(&self) -> PathBuf {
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

    fn db_path(&self) -> PathBuf {
        self.dir.path().join("data/clerse.db")
    }

    pub(crate) fn db(&self) -> Db {
        Db::open(&self.db_path())
    }

    pub(crate) fn proj(&self) -> PathBuf {
        self.dir.path().join("proj")
    }

    pub(crate) fn clerse_home(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("clerse-home")
    }

    pub(crate) fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("fake.log")).unwrap_or_default()
    }
}

pub(crate) fn write_fake_claude(dir: &Path, fixture: &str, extra_env: &str) {
    let script = dir.join("claude.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nFAKE_CLAUDE_LOG='{}' FAKE_CLAUDE_FIXTURE='{fixture}' {} exec '{}' \"$@\"\n",
            dir.join("fake.log").display(),
            extra_env,
            env!("CARGO_BIN_EXE_clerse-fake-claude"),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub(crate) struct Db(rusqlite::Connection);

impl Db {
    pub(crate) fn open(path: &Path) -> Db {
        Db(rusqlite::Connection::open(path).unwrap())
    }

    pub(crate) fn run(&self, statements: &str) {
        self.0.execute_batch(statements).unwrap();
    }

    pub(crate) fn change(&self, sql: &str, params: impl rusqlite::Params) -> usize {
        self.0.execute(sql, params).unwrap()
    }

    pub(crate) fn insert(&self, sql: &str, params: impl rusqlite::Params) -> i64 {
        assert_eq!(self.change(sql, params), 1, "{sql}");
        self.0.last_insert_rowid()
    }

    pub(crate) fn value<T: rusqlite::types::FromSql>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> T {
        self.0.query_row(sql, params, |r| r.get(0)).unwrap()
    }

    pub(crate) fn rows<T>(&self, sql: &str, params: impl rusqlite::Params) -> Vec<T>
    where
        T: for<'r> TryFrom<&'r rusqlite::Row<'r>, Error = rusqlite::Error>,
    {
        let mut stmt = self.0.prepare(sql).unwrap();
        let rows = stmt.query_map(params, |r| T::try_from(r)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    pub(crate) fn all_rows(&self) -> Vec<String> {
        let tables = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
        let mut all = vec![];
        for (table,) in self.rows::<(String,)>(tables, ()) {
            let mut stmt = self.0.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = stmt.column_count();
            let read = stmt.query_map((), |r| {
                let values = (0..columns).map(|i| r.get::<_, rusqlite::types::Value>(i));
                Ok(format!(
                    "{table} {:?}",
                    values.collect::<Result<Vec<_>, _>>()?
                ))
            });
            all.extend(read.unwrap().map(Result::unwrap));
        }
        all
    }

    pub(crate) fn events(&self, kind: &str) -> Vec<Value> {
        let sql = "SELECT payload_json FROM events WHERE kind = ?1 ORDER BY id";
        let rows = self.rows::<(String,)>(sql, [kind]).into_iter();
        rows.map(|(payload,)| serde_json::from_str(&payload).unwrap())
            .collect()
    }

    pub(crate) fn refuse(&self, write: &str) {
        self.run(&format!(
            "CREATE TRIGGER refused BEFORE {write} BEGIN SELECT RAISE(ABORT, 'no room'); END"
        ));
    }

    pub(crate) fn stop_refusing(&self) {
        self.run("DROP TRIGGER refused");
    }

    pub(crate) fn allow_rule(&self, project: i64, driver: &str, tool: &str, kind: &str) {
        self.insert(
            "INSERT INTO allow_rules (project_id, driver, tool, created_at, kind)
             VALUES (?1, ?2, ?3, 1, ?4)",
            (project, driver, tool, kind),
        );
    }
}

pub(crate) fn wire_code(code: ErrorCode) -> String {
    match serde_json::to_value(code) {
        Ok(Value::String(s)) => s,
        other => panic!("an error code serializes to a string: {other:?}"),
    }
}

pub(crate) struct Client {
    pub lines: Lines<BufReader<OwnedReadHalf>>,
    pub wr: OwnedWriteHalf,
    pub next_id: u64,
    pub events: VecDeque<Event>,
    pub first: Option<Value>,
    pub wait: Duration,
}

impl Client {
    pub(crate) async fn read(&mut self) -> ServerMsg {
        let line = tokio::time::timeout(self.wait, self.lines.next_line())
            .await
            .expect("daemon answered in time")
            .unwrap()
            .expect("connection open");
        serde_json::from_str(&line).unwrap_or_else(|e| {
            let may_show_a_terminal = line.contains("\"pieces\"");
            assert!(!may_show_a_terminal, "a bad answer of terminal.read");
            panic!("bad server line {line}: {e}")
        })
    }

    pub(crate) async fn raw(&mut self, line: &str) -> Response {
        self.wr.write_all(line.as_bytes()).await.unwrap();
        loop {
            match self.read().await {
                ServerMsg::Response(r) => return r,
                ServerMsg::Event(e) => self.events.push_back(e.event),
            }
        }
    }

    pub(crate) async fn try_call(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, (String, String)> {
        let id = self.next_id;
        self.next_id += 1;
        let req: Request =
            serde_json::from_value(json!({"id": id, "method": method, "params": params})).unwrap();
        self.answered(id, &encode(&req)).await
    }

    pub(crate) async fn try_ask(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, (String, String)> {
        let id = self.next_id;
        self.next_id += 1;
        let line = json!({"id": id, "method": method, "params": params});
        self.answered(id, &format!("{line}\n")).await
    }

    pub(crate) async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.try_ask(method, params)
            .await
            .unwrap_or_else(|e| panic!("{method} failed: {e:?}"))
    }

    async fn answered(&mut self, id: u64, line: &str) -> Result<Value, (String, String)> {
        let r = self.raw(line).await;
        assert_eq!(r.id, id);
        match r.outcome {
            Outcome::Result(v) => Ok(v),
            Outcome::Error(e) => Err((wire_code(e.code), e.message)),
        }
    }

    pub(crate) async fn burst(&mut self, calls: &[(&str, Value)]) -> Vec<Value> {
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

    pub(crate) async fn call(&mut self, method: &str, params: Value) -> Value {
        self.try_call(method, params)
            .await
            .unwrap_or_else(|e| panic!("{method} failed: {e:?}"))
    }

    pub(crate) async fn wait_event(&mut self, pred: impl Fn(&Event) -> bool) -> Event {
        while let Some(e) = self.events.pop_front() {
            if pred(&e) {
                return e;
            }
        }
        loop {
            if let ServerMsg::Event(e) = self.read().await
                && pred(&e.event)
            {
                return e.event;
            }
        }
    }

    pub(crate) async fn setup(&mut self, proj: &Path) -> (i64, i64) {
        let p = self.call("project.add", json!({"path": proj})).await;
        let pid = p["id"].as_i64().unwrap();
        self.call("events.subscribe", json!({"project_id": pid}))
            .await;
        let root = self.call("branch.create", json!({"project_id": pid})).await;
        (pid, root["id"].as_i64().unwrap())
    }

    pub(crate) async fn turn(&mut self, node_id: i64, prompt: &str) -> i64 {
        let started = self
            .call("turn.send", json!({"node_id": node_id, "prompt": prompt}))
            .await;
        let aid = started["assistant_node"]["id"].as_i64().unwrap();
        self.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
            .await;
        aid
    }

    pub(crate) async fn turn_with(
        &mut self,
        node_id: i64,
        prompt: &str,
        extra: Value,
    ) -> (i64, i64) {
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

    pub(crate) async fn resent(&mut self, params: Value) -> (i64, i64) {
        let started = self.call("turn.resend", params).await;
        let [user, reply] =
            ["user_node", "assistant_node"].map(|n| started[n]["id"].as_i64().unwrap());
        self.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == reply))
            .await;
        (user, reply)
    }

    pub(crate) async fn nodes(&mut self, pid: i64) -> Vec<Node> {
        serde_json::from_value(self.call("node.list", json!({"project_id": pid})).await).unwrap()
    }

    pub(crate) async fn control_request(&mut self) -> clerse_protocol::PermissionRequest {
        match self
            .wait_event(|e| matches!(e, Event::ControlRequest(_)))
            .await
        {
            Event::ControlRequest(r) => r,
            _ => unreachable!(),
        }
    }

    pub(crate) async fn resolved(&mut self) -> (bool, String) {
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
    pub(crate) fn task_list(&self, n: usize) -> String {
        self.log()
            .lines()
            .filter_map(|l| l.strip_prefix("task_list "))
            .nth(n)
            .unwrap_or_else(|| panic!("no task_list line {n}:\n{}", self.log()))
            .to_owned()
    }

    pub(crate) fn argv(&self, n: usize) -> String {
        self.log()
            .lines()
            .filter(|l| l.starts_with("argv "))
            .nth(n)
            .unwrap_or_else(|| panic!("no argv line {n}:\n{}", self.log()))
            .to_owned()
    }
}

pub(crate) fn init_line() -> String {
    json!({"type":"system","subtype":"init","session_id":"s","model":"m"}).to_string()
}

pub(crate) fn text_start_line() -> String {
    json!({"type":"stream_event","parent_tool_use_id":null,
        "event":{"type":"content_block_start","content_block":{"type":"text"}}})
    .to_string()
}

pub(crate) fn delta_line(t: &str) -> String {
    json!({"type":"stream_event","parent_tool_use_id":null,
        "event":{"type":"content_block_delta","delta":{"type":"text_delta","text":t}}})
    .to_string()
}

pub(crate) fn assistant_text_line(t: &str) -> String {
    json!({"type":"assistant","parent_tool_use_id":null,
        "message":{"content":[{"type":"text","text":t}]}})
    .to_string()
}

pub(crate) fn tool_use_line(id: &str) -> String {
    json!({"type":"assistant","parent_tool_use_id":null,
        "message":{"content":[{"type":"tool_use","id":id,"name":"Bash","input":{}}]}})
    .to_string()
}

pub(crate) fn tool_result_line(id: &str) -> String {
    json!({"type":"user","parent_tool_use_id":null,
        "message":{"content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]}})
    .to_string()
}

pub(crate) fn ask_line(id: &str) -> String {
    json!({"type":"control_request","request_id":id,"request":{"subtype":"can_use_tool",
        "tool_name":"Bash","input":{"command":"ls"}}})
    .to_string()
}

pub(crate) fn result_line(t: &str) -> String {
    json!({"type":"result","is_error":false,"result":t,"session_id":"s"}).to_string()
}

pub(crate) fn perm_of(nodes: &[Node]) -> ToolPermission {
    nodes
        .iter()
        .rev()
        .flat_map(|n| n.content.tools.iter())
        .find_map(|t| t.permission.clone())
        .expect("a tool with a permission")
}

pub(crate) fn sid_of(nodes: &[Node], id: i64) -> String {
    nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .claude_session_id
        .clone()
        .unwrap()
}

pub(crate) fn clerse_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

pub(crate) fn last_stdin(env: &Env) -> String {
    env.log()
        .lines()
        .rfind(|l| l.starts_with("stdin ") && !l.contains("get_context_usage"))
        .unwrap()
        .to_owned()
}

pub(crate) async fn two_turns(env: &Env, c: &mut Client) -> (i64, i64, i64) {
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
    pub(crate) async fn new_chat(&mut self, pid: i64) -> i64 {
        let n = self.call("branch.create", json!({"project_id": pid})).await;
        n["id"].as_i64().unwrap()
    }

    pub(crate) async fn start(
        &mut self,
        node: i64,
        prompt: &str,
    ) -> Result<Value, (String, String)> {
        self.try_call("turn.send", json!({"node_id": node, "prompt": prompt}))
            .await
    }

    pub(crate) async fn finished(&mut self, aid: i64) -> Event {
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

    pub(crate) async fn parked(&mut self) {
        let free = async {
            loop {
                let work = self.call("daemon.version", json!({})).await;
                if work["turns"] == 0 && work["agents"] == 0 {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        (tokio::time::timeout(Duration::from_secs(10), free).await).expect("the turns end");
    }
}

pub(crate) fn decided_in_log(env: &Env) -> Vec<(String, String)> {
    let events = env.db().events("permission_resolved").into_iter();
    let mut seen = std::collections::HashSet::new();
    let last = events
        .rev()
        .filter(|v| seen.insert(v["request_id"].to_string()));
    let last = last.map(|v| {
        (
            v["request_id"].as_str().unwrap().to_owned(),
            v["outcome"].as_str().unwrap_or_default().to_owned(),
        )
    });
    last.filter(|(_, outcome)| outcome != "cancelled").collect()
}

pub(crate) const PNG_B64: &str = "iVBORw0KGgo=";

impl Client {
    pub(crate) async fn aside_done(&mut self, id: i64) -> Value {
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

pub(crate) fn give_command(cli: &Path) {
    let script = std::fs::read_to_string(cli).unwrap();
    let run =
        "#!/bin/sh\nsetsid sleep 600 >/dev/null 2>&1 </dev/null &\necho $! >> \"$0.commands\"\n";
    std::fs::write(cli, script.replacen("#!/bin/sh\n", run, 1)).unwrap();
}

pub(crate) async fn command_gone(cli: &Path, when: &str) {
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

pub(crate) async fn setting(c: &mut Client, key: &str, value: Value) {
    c.call(
        "settings.set",
        json!({"scope": "global", "key": key, "value": value}),
    )
    .await;
}

pub(crate) fn spawns(env: &Env) -> usize {
    env.log().matches("argv ").count()
}

pub(crate) fn send_signal(pid: i32, signal: i32) {
    // SAFETY: `kill` takes two integers and touches no memory of this process.
    unsafe { libc::kill(pid, signal) };
}
