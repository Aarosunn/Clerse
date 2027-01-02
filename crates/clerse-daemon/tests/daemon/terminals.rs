use crate::harness::{
    Client, Db, Env, WAIT, ask_line, init_line, result_line, tool_use_line, write_fake_claude,
};
use crate::once::{Asked, ID, is_again, is_error, is_new};
use crate::repos::{blank, made, named};
use crate::spawned::{HOLD, Mcp, calls, chat, spawn_line, until};
use crate::startup::config;
use base64::{Engine, prelude::BASE64_STANDARD};
use clerse_daemon::{Config, start};
use clerse_protocol::{
    ErrorCode, Event, Outcome, Response, Terminal, TerminalOutput, TerminalState,
};
use serde_json::{Value, json};
use stand_in::{EXIT, Keeper, MOST, bin, variables};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

mod stand_in;

type Refused = (String, String);

struct Stage {
    env: Env,
    keeper: Keeper,
}

fn short_folder() -> tempfile::TempDir {
    let mut folder = tempfile::Builder::new();
    folder.prefix("td").tempdir_in("/tmp").unwrap()
}

impl Stage {
    fn set() -> Self {
        let dir = short_folder();
        for folder in ["proj", "repo", "data"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        let keeper = Keeper::of(dir.path());
        let env = Env {
            dir,
            daemon: None,
            codex_bin: None,
            agy_bin: None,
        };
        Self { env, keeper }
    }

    async fn new() -> Self {
        let mut stage = Self::set();
        let daemon = env!("CARGO_BIN_EXE_clerse-daemon");
        std::os::unix::fs::symlink(daemon, bin(stage.dir())).unwrap();
        stage.daemon_starts().await;
        stage
    }

    async fn daemon_starts(&mut self) {
        let config = Config {
            agent_tools: Some(bin(self.dir())),
            claude_bin: self.dir().join("claude.sh"),
            ..config(self.dir(), "run/clerse.sock", "data/clerse.db")
        };
        self.env.daemon = Some(start(config).await.unwrap());
    }

    async fn daemon_ends(&mut self) {
        self.env.daemon.take().unwrap().shutdown().await;
    }

    fn dir(&self) -> &Path {
        self.env.dir.path()
    }

    fn db(&self) -> Db {
        self.env.db()
    }

    fn rows(&self) -> i64 {
        self.db().value("SELECT count(*) FROM terminals", [])
    }

    fn starts(&self) -> Vec<String> {
        let starts = std::fs::read_to_string(self.dir().join("starts"));
        starts
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    async fn window(&self) -> Window {
        self.window_with(self.env.client().await).await
    }

    async fn client_of_one_app(&self) -> Client {
        let mut client = self.env.stranger().await;
        let who = json!({"key": self.env.key(), "client": "0123456789abcdef0123456789abcdef"});
        client.ask("daemon.version", who).await;
        client
    }

    async fn window_with(&self, mut client: Client) -> Window {
        client.wait = WAIT * 6;
        let project = client
            .ask("project.add", json!({"path": self.env.proj()}))
            .await;
        Window {
            client,
            project: project["id"].as_i64().unwrap(),
        }
    }
}

struct Window {
    client: Client,
    project: i64,
}

fn sent(shell: &str, data: &[u8]) -> Value {
    json!({"shell": shell, "data": BASE64_STANDARD.encode(data)})
}

fn text(shown: &TerminalOutput) -> String {
    let all = shown.shown.pieces.iter().map(|piece| &piece.data.0[..]);
    String::from_utf8(all.collect::<Vec<_>>().concat()).unwrap()
}

impl Window {
    async fn try_open(&mut self, node: Option<i64>) -> Result<Terminal, Refused> {
        let params = json!({"project_id": self.project, "node_id": node, "cols": 80, "rows": 24});
        let opened = self.client.try_ask("terminal.open", params).await?;
        Ok(serde_json::from_value(opened).unwrap())
    }

    async fn opens(&mut self) -> Terminal {
        self.try_open(None).await.unwrap()
    }

    async fn list(&mut self) -> Vec<Terminal> {
        let of = json!({"project_id": self.project});
        serde_json::from_value(self.client.ask("terminal.list", of).await).unwrap()
    }

    async fn only(&mut self) -> Terminal {
        let mut all = self.list().await;
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    async fn until(&mut self, what: &str, is_so: impl Fn(&[Terminal]) -> bool) {
        let comes = async { while !is_so(&self.list().await) {} };
        timeout(WAIT * 3, comes).await.expect(what);
    }

    async fn listens(&mut self) {
        let to = json!({"project_id": self.project});
        self.client.ask("events.subscribe", to).await;
    }

    async fn is_told(&mut self) -> Event {
        let is_of_a_terminal = |e: &Event| {
            matches!(
                e,
                Event::TerminalUpdated { .. } | Event::TerminalClosed { .. }
            )
        };
        self.client.wait_event(is_of_a_terminal).await
    }

    async fn renames(&mut self, terminal: i64, name: &str) -> Terminal {
        let name = json!({"terminal_id": terminal, "name": name});
        let named = self.client.ask("terminal.rename", name).await;
        serde_json::from_value(named).unwrap()
    }

    async fn try_start(&mut self, terminal: i64) -> Result<Terminal, Refused> {
        let params = json!({"terminal_id": terminal, "cols": 90, "rows": 30});
        let started = self.client.try_ask("terminal.start", params).await?;
        Ok(serde_json::from_value(started).unwrap())
    }

    async fn try_close(&mut self, terminal: i64, anyway: bool) -> Result<Value, Refused> {
        let params = json!({"terminal_id": terminal, "anyway": anyway});
        self.client.try_ask("terminal.close", params).await
    }

    async fn try_read(&mut self, shell: &str, from: u64) -> Result<TerminalOutput, Refused> {
        let params = json!({"shell": shell, "from": from});
        let shown = self.client.try_ask("terminal.read", params).await?;
        Ok(serde_json::from_value(shown).unwrap())
    }

    async fn types(&mut self, shell: &str, data: &[u8]) {
        let typed = self.client.ask("terminal.write", sent(shell, data)).await;
        assert_eq!(typed, Value::Null);
    }

    async fn sends_all(&mut self, calls: impl IntoIterator<Item = (u64, &'static str, Value)>) {
        let line = |(id, method, params)| json!({"id": id, "method": method, "params": params});
        let lines: String = (calls.into_iter())
            .map(|call| format!("{}\n", line(call)))
            .collect();
        self.client.wr.write_all(lines.as_bytes()).await.unwrap();
    }

    async fn until_all_is_taken(&mut self) -> Vec<Response> {
        let list = json!({"project_id": self.project});
        self.sends_all([(LIST, "terminal.list", list)]).await;
        let mut before = vec![];
        loop {
            match self.client.raw("").await {
                answer if answer.id == LIST => return before,
                answer => before.push(answer),
            }
        }
    }

    async fn hears(&mut self, count: usize) -> Vec<Response> {
        let mut all = vec![];
        while all.len() < count {
            all.push(self.client.raw("").await);
        }
        all
    }

    async fn resizes(&mut self, shell: &str) {
        let size = json!({"shell": shell, "cols": 100, "rows": 40});
        self.client.ask("terminal.resize", size).await;
    }
}

const LIST: u64 = 90_000;
const ONE_ANSWER: usize = 256 * 1024;
const PLACES: usize = 32;

fn waiting_reads(shell: &str, count: u64) -> impl Iterator<Item = (u64, &'static str, Value)> {
    let params = json!({"shell": shell, "wait": true});
    (1000..1000 + count).map(move |id| (id, "terminal.read", params.clone()))
}

fn has_output(answer: &Response) -> bool {
    matches!(&answer.outcome, Outcome::Result(shown) if shown["pieces"][0]["data"] != "")
}

fn refusal(answer: &Response) -> Option<ErrorCode> {
    match &answer.outcome {
        Outcome::Result(_) => None,
        Outcome::Error(why) => Some(why.code),
    }
}

fn updated(terminal: &Terminal) -> Event {
    let terminal = terminal.clone();
    Event::TerminalUpdated { terminal }
}

fn closed(terminal: &Terminal) -> Event {
    Event::TerminalClosed {
        project_id: terminal.project_id,
        terminal_id: terminal.id,
    }
}

fn code<T: std::fmt::Debug>(answer: Result<T, Refused>) -> String {
    answer.unwrap_err().0
}

#[tokio::test]
async fn a_terminal_opens_in_the_folder_of_its_chat_or_of_its_project() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let (project, repo) = (window.project, stage.dir().join("repo"));
    let with_repo = made(&mut window.client, project, json!([repo])).await;
    let without = made(&mut window.client, project, json!([])).await;
    let in_repo = window.try_open(Some(with_repo)).await.unwrap();
    assert_eq!(Path::new(&in_repo.folder), repo);
    assert_eq!(in_repo.state, TerminalState::Open);
    assert_eq!((in_repo.cols, in_repo.rows), (Some(80), Some(24)));
    assert_eq!(in_repo.shell.0.len(), 32);
    let in_clerse = window.try_open(Some(without)).await.unwrap();
    let projects = window.client.ask("project.list", json!({})).await;
    let home = projects[0]["home"].as_str().unwrap();
    assert_eq!(in_clerse.folder, home);
    let free = window.opens().await;
    assert_eq!(PathBuf::from(&free.folder), stage.env.proj());
    let opened = stage.keeper.opened();
    let folders: Vec<_> = opened.iter().map(|open| open.folder.as_str()).collect();
    assert_eq!(folders, [&in_repo.folder, &in_clerse.folder, &free.folder]);
    assert!(opened.iter().all(|open| !open.program.is_empty()));
    let data = stage.dir().join("data");
    assert_eq!(stage.starts(), [data.to_str().unwrap()]);
    assert_eq!(window.list().await, [in_repo, in_clerse, free]);
}

#[tokio::test]
async fn a_folder_that_is_gone_is_said_and_leaves_no_row() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let (project, repo) = (window.project, stage.dir().join("repo"));
    let chat = made(&mut window.client, project, json!([repo])).await;
    std::fs::remove_dir(&repo).unwrap();
    assert_eq!(code(window.try_open(Some(chat)).await), "repo_missing");
    std::fs::remove_dir(stage.env.proj()).unwrap();
    assert_eq!(code(window.try_open(None).await), "repo_missing");
    assert_eq!(code(window.try_open(Some(99)).await), "not_found");
    assert_eq!((stage.rows(), stage.starts().len()), (0, 0));
    std::fs::create_dir(stage.env.proj()).unwrap();
    stage.keeper.refuses_to_open();
    assert_eq!(code(window.try_open(None).await), "bad_request");
    assert_eq!(stage.rows(), 0);
}

#[tokio::test]
async fn two_windows_that_open_the_first_terminals_at_once_start_one_keeper() {
    let stage = Stage::new().await;
    let (mut one, mut other) = (stage.window().await, stage.window().await);
    let (first, second) = tokio::join!(one.opens(), other.opens());
    assert_ne!((first.id, &first.shell), (second.id, &second.shell));
    assert_eq!(stage.starts().len(), 1);
    assert_eq!(one.list().await.len(), 2);
}

#[tokio::test]
async fn the_terminals_go_on_when_the_daemon_starts_again() {
    let mut stage = Stage::new().await;
    let mut window = stage.window().await;
    let before = window.opens().await;
    let shell = before.shell.0.clone();
    window.types(&shell, b"one\n").await;
    drop(window);
    stage.daemon_ends().await;
    stage.daemon_starts().await;
    let mut window = stage.window().await;
    assert_eq!(window.only().await, before);
    window.types(&shell, b"two\n").await;
    let shown = window.try_read(&shell, 0).await.unwrap();
    assert_eq!(text(&shown), "one\ntwo\n");
    assert_eq!(stage.starts().len(), 1);
}

#[tokio::test]
async fn after_the_keeper_is_gone_a_terminal_is_lost_until_the_user_starts_it() {
    let mut stage = Stage::new().await;
    let mut window = stage.window().await;
    let old = window.opens().await;
    stage.keeper.ends().await;
    window
        .until("it is lost", |all| all[0].state == TerminalState::Lost)
        .await;
    let was = window.try_read(&old.shell.0, 0).await;
    assert_eq!(code(was), "not_found");
    drop(window);
    stage.daemon_ends().await;
    stage.daemon_starts().await;
    let mut window = stage.window().await;
    let lost = window.only().await;
    assert_eq!((lost.state, lost.cols), (TerminalState::Lost, None));
    assert_eq!(stage.starts().len(), 1, "nothing starts by itself");
    let new = window.try_start(old.id).await.unwrap();
    assert_eq!((new.id, new.state), (old.id, TerminalState::Open));
    assert_eq!((&new.folder, new.cols), (&old.folder, Some(90)));
    assert_ne!(new.shell, old.shell);
    assert_eq!(code(window.try_read(&old.shell.0, 0).await), "not_found");
    assert!(window.try_read(&new.shell.0, 0).await.is_ok());
    assert_eq!(stage.starts().len(), 2);
    assert_eq!(code(window.try_start(old.id).await), "bad_request");
}

#[tokio::test]
async fn a_silent_keeper_is_left_alone_and_its_terminals_are_away() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let there = window.opens().await;
    stage.keeper.is_silent(true);
    let mut late = stage.window().await;
    let away = late.only().await;
    assert_eq!((away.state, away.cols), (TerminalState::Away, None));
    assert_eq!(code(late.try_start(there.id).await), "internal");
    assert_eq!(code(late.try_open(None).await), "internal");
    assert_eq!(code(late.try_close(there.id, true).await), "internal");
    assert_eq!((stage.rows(), stage.starts().len()), (1, 1));
    assert_eq!(stage.keeper.names(), [there.shell.0.as_str()]);
    stage.keeper.is_silent(false);
    let is_there = |all: &[Terminal]| all == [there.clone()];
    late.until("it is there again", is_there).await;
}

#[tokio::test]
async fn a_change_is_told_once_and_a_close_last() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    other.listens().await;
    let mut it = window.opens().await;
    assert_eq!(other.is_told().await, updated(&it));
    window.resizes(&it.shell.0).await;
    (it.cols, it.rows) = (Some(100), Some(40));
    assert_eq!(other.is_told().await, updated(&it));
    it = window.renames(it.id, "logs").await;
    assert_eq!(it.name.as_deref(), Some("logs"));
    assert_eq!(other.is_told().await, updated(&it));

    let hold = stage.keeper.holds_the_next("list");
    stage.keeper.is_busy(&it.shell.0);
    hold.has_the_call().await;
    assert_eq!(window.try_close(it.id, true).await, Ok(Value::Null));
    hold.lets_it_go_on().await;
    assert_eq!(other.is_told().await, closed(&it));

    let back = window.try_start(it.id).await.unwrap();
    assert_eq!(other.is_told().await, updated(&back));
    assert_eq!(window.try_close(it.id, true).await, Ok(Value::Null));
    assert_eq!(other.is_told().await, closed(&it));
    let next = window.opens().await;
    assert_eq!(other.is_told().await, updated(&next));
}

#[tokio::test]
async fn a_terminal_opened_while_the_daemon_looks_is_not_told_as_lost() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    other.listens().await;
    let mut first = window.opens().await;
    assert_eq!(other.is_told().await, updated(&first));
    let hold = stage.keeper.holds_the_next("list");
    stage.keeper.is_busy(&first.shell.0);
    hold.has_the_call().await;
    let second = window.opens().await;
    hold.lets_it_go_on().await;
    let told = [other.is_told().await, other.is_told().await];
    first.busy = true;
    for it in [&first, &second] {
        assert!(told.contains(&updated(it)), "{told:?}");
    }
}

#[tokio::test]
async fn a_silent_keeper_and_its_return_are_told() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    other.listens().await;
    let there = window.opens().await;
    assert_eq!(other.is_told().await, updated(&there));
    stage.keeper.is_silent(true);
    let mut late = stage.window().await;
    let away = late.only().await;
    assert_eq!(away.state, TerminalState::Away);
    assert_eq!(other.is_told().await, updated(&away));
    drop(late);
    stage.keeper.is_silent(false);
    assert_eq!(other.is_told().await, updated(&there));
}

#[tokio::test]
async fn a_shell_that_cannot_be_closed_holds_up_no_news() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    other.listens().await;
    let mut it = window.opens().await;
    assert_eq!(other.is_told().await, updated(&it));
    stage.keeper.refuses_to_close();
    stage.keeper.was_typed_in(&it.shell.0);
    stage.keeper.shell_ends(&it.shell.0, 0);
    (it.state, it.exit_code) = (TerminalState::Ended, Some(0));
    assert_eq!(other.is_told().await, updated(&it));
    it = window.renames(it.id, "logs").await;
    assert_eq!(other.is_told().await, updated(&it));
}

#[tokio::test]
async fn a_card_that_was_listed_and_then_not_opened_is_told_as_closed() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    other.listens().await;
    let hold = stage.keeper.holds_the_next("open");
    let meanwhile = async {
        hold.has_the_call().await;
        let seen = other.only().await;
        stage.keeper.refuses_to_open();
        hold.lets_it_go_on().await;
        seen
    };
    let (opened, seen) = tokio::join!(window.try_open(None), meanwhile);
    assert_eq!(code(opened), "bad_request");
    assert_eq!(other.is_told().await, closed(&seen));
    assert_eq!(other.list().await, []);
}

#[tokio::test]
async fn nothing_is_started_while_another_holds_the_lock_and_nobody_listens() {
    let stage = Stage::new().await;
    let lock = stage.keeper.holds_the_lock();
    let mut window = stage.window().await;
    assert_eq!(code(window.try_open(None).await), "internal");
    assert_eq!((stage.rows(), stage.starts().len()), (0, 0));
    drop(lock);
    window.opens().await;
    assert_eq!(stage.starts().len(), 1);
}

#[tokio::test]
async fn a_terminal_of_another_version_can_be_named_and_closed() {
    let mut stage = Stage::new().await;
    let mut window = stage.window().await;
    let there = window.opens().await;
    drop(window);
    stage.daemon_ends().await;
    stage.keeper.speaks(99);
    let before = stage.keeper.asked().len();
    stage.daemon_starts().await;
    let mut window = stage.window().await;
    let other = window.only().await;
    assert_eq!(other.state, TerminalState::OtherVersion);
    let name = json!({"terminal_id": there.id, "name": " my server "});
    let named = window.client.ask("terminal.rename", name).await;
    assert_eq!(named["name"], "my server");
    assert_eq!(named["state"], "other_version");
    let keys = sent(&there.shell.0, b"word");
    let typed = window.client.try_ask("terminal.write", keys).await;
    assert_eq!(code(typed), "internal");
    let (code, why) = window.try_open(None).await.unwrap_err();
    assert_eq!(code, "internal");
    assert!(why.contains("once they are closed"), "{why}");
    assert_eq!(window.try_close(there.id, false).await, Ok(Value::Null));
    assert_eq!(window.list().await, []);
    assert_eq!(stage.keeper.names(), [""; 0]);
    let asked = stage.keeper.asked().split_off(before);
    let may = ["hello", "list", "close"];
    assert!(asked.iter().all(|call| may.contains(call)), "{asked:?}");
}

#[tokio::test]
async fn ten_reads_that_wait_hold_up_nothing_and_end_with_their_connection() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let shell = window.opens().await.shell.0;
    until("the daemon and the window are connected", || {
        stage.keeper.connections() == 2
    })
    .await;
    let reads = |ids: std::ops::Range<u64>| -> String {
        let params = json!({"shell": shell, "wait": true});
        let read = |id| json!({"id": id, "method": "terminal.read", "params": params});
        ids.map(|id| format!("{}\n", read(id))).collect()
    };
    let list = json!({"id": 500, "method": "terminal.list", "params": {"project_id": 1}});
    let behind = format!("{}{list}\n", reads(1000..1010));
    assert_eq!(window.client.raw(&behind).await.id, 500);
    let params = sent(&shell, b"word");
    let typed = json!({"id": 501, "method": "terminal.write", "params": params});
    let mut answered = vec![window.client.raw(&format!("{typed}\n")).await.id];
    while answered.len() < 11 {
        answered.push(window.client.raw("").await.id);
    }
    answered.sort_unstable();
    let all: Vec<u64> = std::iter::once(501).chain(1000..1010).collect();
    assert_eq!(answered, all);
    let waits = json!({"id": 600, "method": "terminal.read",
        "params": {"shell": shell, "from": 4, "wait": true}});
    let reads_asked = || {
        let asked = stage.keeper.asked().into_iter();
        asked.filter(|call| *call == "read").count()
    };
    let before = reads_asked();
    let behind = format!("{waits}\n{list}\n");
    assert_eq!(window.client.raw(&behind).await.id, 500);
    until("the read waits", || reads_asked() == before + 1).await;
    drop(window);
    until("its line to the keeper ends", || {
        stage.keeper.connections() == 1
    })
    .await;
}

struct Program(tokio::process::Child);

impl Program {
    async fn starts(stage: &Stage) -> Self {
        let d = stage.dir();
        let log = std::fs::File::create(d.join("log")).unwrap();
        let daemon = Command::new(bin(d))
            .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
            .env("CLERSE_DATA_DIR", d.join("data"))
            .env("CLERSE_TRANSCRIPTS_DIR", d.join("transcripts"))
            .env("CLERSE_TASKS_DIR", d.join("tasks"))
            .env("CLERSE_CLAUDE_BIN", "none")
            .env("CLERSE_CODEX_BIN", "none")
            .env("CLERSE_AGY_BIN", "none")
            .env("ANTHROPIC_API_KEY", "a made-up key")
            .env("TERM", "dumb")
            .stdin(Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let socket = d.join("run/clerse.sock");
        until("it is up", || {
            std::os::unix::net::UnixStream::connect(&socket).is_ok()
        })
        .await;
        Self(daemon)
    }

    async fn stops(mut self, window: &mut Window) {
        window.client.ask("daemon.stop", json!({})).await;
        let ended = timeout(Duration::from_secs(30), self.0.wait()).await;
        assert!(ended.expect("it stops").unwrap().success());
    }
}

async fn as_installed() -> (Stage, Program) {
    let stage = Stage::set();
    std::fs::copy(env!("CARGO_BIN_EXE_clerse-daemon"), bin(stage.dir())).unwrap();
    let program = Program::starts(&stage).await;
    (stage, program)
}

#[tokio::test]
async fn the_shell_has_the_environment_of_the_daemon_without_the_variables_of_clerse() {
    let (stage, program) = as_installed().await;
    let mut window = stage.window().await;
    window.opens().await;
    let env = variables(&stage.keeper.opened()[0].env);
    let of_clerse: Vec<_> = (env.iter().map(|(name, _)| name))
        .filter(|name| name.starts_with("CLERSE_"))
        .collect();
    assert_eq!(of_clerse, [""; 0]);
    let all = |name: &str| -> Vec<&str> {
        let named = env.iter().filter(|(n, _)| n == name);
        named.map(|(_, value)| value.as_str()).collect()
    };
    assert_eq!(all("ANTHROPIC_API_KEY"), ["a made-up key"]);
    assert_eq!(all("TERM"), ["xterm-256color"]);
    assert_eq!(all("COLORTERM"), ["truecolor"]);
    assert_eq!(all("TERM_PROGRAM"), ["clerse"]);
    assert_eq!(all("PATH"), [std::env::var("PATH").unwrap()]);
    program.stops(&mut window).await;
}

fn files_with(folder: &Path, words: &[String]) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let holds_the_programs = path.ends_with("bin");
        if path.is_dir() && !holds_the_programs {
            found.extend(files_with(&path, words));
        } else if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            let has = |word: &String| bytes.windows(word.len()).any(|at| at == word.as_bytes());
            found.extend(words.iter().any(has).then_some(path));
        }
    }
    found
}

#[tokio::test]
async fn what_is_typed_and_shown_is_written_nowhere() {
    let (stage, program) = as_installed().await;
    let mut window = stage.window().await;
    let shell = window.opens().await.shell.0;
    let secret = "a-made-up-password";
    window.types(&shell, secret.as_bytes()).await;
    let shown = window.try_read(&shell, 0).await.unwrap();
    assert_eq!(text(&shown), secret);
    for wrong in [
        json!({"shell": shell, "data": format!("{secret}!")}),
        json!({"shell": "another", "data": BASE64_STANDARD.encode(secret)}),
    ] {
        let refused = window.client.try_ask("terminal.write", wrong).await;
        let (_, why) = refused.unwrap_err();
        assert!(!why.contains(secret), "{why}");
    }
    stage.keeper.ends().await;
    let keys = sent(&shell, secret.as_bytes());
    let refused = window.client.try_ask("terminal.write", keys).await;
    refused.unwrap_err();
    let words = [secret.to_owned(), BASE64_STANDARD.encode(secret)];
    let before_it_ends = files_with(stage.dir(), &words);
    assert_eq!(before_it_ends, Vec::<PathBuf>::new());
    program.stops(&mut window).await;
    assert_eq!(files_with(stage.dir(), &words), Vec::<PathBuf>::new());
    let of_the_card = files_with(stage.dir(), &[shell]);
    assert_eq!(of_the_card, [stage.dir().join("data/canvas.db")]);
    let db = Db::open(&stage.dir().join("data/canvas.db"));
    let told = "SELECT count(*) FROM events WHERE kind LIKE 'terminal%'";
    assert_eq!(db.value::<i64>(told, []), 0);
}

#[tokio::test]
async fn the_agents_door_knows_no_terminals() {
    let spawns = [
        init_line(),
        spawn_line("s1", json!({"name": "n", "task": "t"})),
    ];
    let env = chat(&spawns, HOLD).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let tools = mcp.ask("tools/list", json!({})).await.unwrap();
    let names = tools["tools"].as_array().unwrap().iter();
    let names: Vec<_> = names.map(|tool| tool["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"spawn_agent"), "{names:?}");
    assert!(
        !names.iter().any(|name| name.contains("terminal")),
        "{names:?}"
    );
    let of = json!({"project_id": pid, "terminal_id": 1, "shell": "0", "data": "", "name": "n",
        "cols": 80, "rows": 24});
    for call in [
        "list", "open", "start", "rename", "close", "read", "write", "resize",
    ] {
        let method = format!("terminal.{call}");
        let as_a_tool = json!({"name": method, "arguments": of});
        assert_eq!(mcp.ask("tools/call", as_a_tool).await, Some(Value::Null));
        assert_eq!(mcp.ask(&method, of.clone()).await, Some(Value::Null));
    }
    let rows: i64 = env.db().value("SELECT count(*) FROM terminals", []);
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn a_shell_that_was_typed_in_takes_its_card_along_when_it_ends() {
    let mut stage = Stage::new().await;
    let mut window = stage.window().await;
    let [here, meanwhile, untouched] = [
        window.opens().await,
        window.opens().await,
        window.opens().await,
    ];
    window.types(&here.shell.0, EXIT).await;
    window.until("the card goes", |all| all.len() == 2).await;
    drop(window);
    stage.daemon_ends().await;
    let (typed, never) = (&meanwhile.shell.0, &untouched.shell.0);
    stage.keeper.was_typed_in(typed);
    stage.keeper.shell_ends(typed, 0);
    stage.keeper.shell_ends(never, 3);
    stage.daemon_starts().await;
    let mut window = stage.window().await;
    window.until("so does this one", |all| all.len() == 1).await;
    let stays = window.only().await;
    assert_eq!((stays.id, stays.exit_code), (untouched.id, Some(3)));
    assert_eq!(stays.state, TerminalState::Ended);
    until("the keeper forgets them", || {
        stage.keeper.names() == [never.clone()]
    })
    .await;
    let again = window.try_start(untouched.id).await.unwrap();
    assert_eq!(again.state, TerminalState::Open);
    assert_eq!(stage.keeper.names(), [again.shell.0]);
}

#[tokio::test]
async fn closing_asks_when_something_runs_and_an_undo_brings_the_card_back() {
    let mut stage = Stage::new().await;
    let mut window = stage.window().await;
    let open = window.opens().await;
    stage.keeper.is_busy(&open.shell.0);
    assert!(window.only().await.busy);
    assert_eq!(code(window.try_close(open.id, false).await), "busy");
    assert_eq!(window.only().await.id, open.id);
    assert_eq!(window.try_close(open.id, true).await, Ok(Value::Null));
    assert_eq!(window.list().await, []);
    assert_eq!(stage.keeper.names(), [""; 0]);
    assert_eq!(code(window.try_close(open.id, true).await), "not_found");
    assert_eq!(code(window.try_read(&open.shell.0, 0).await), "not_found");
    let back = window.try_start(open.id).await.unwrap();
    assert_ne!(back.shell, open.shell);
    assert_eq!(window.only().await, back);
    assert_eq!(window.try_close(open.id, false).await, Ok(Value::Null));
    drop(window);
    stage.daemon_ends().await;
    stage.daemon_starts().await;
    assert_eq!(stage.rows(), 0);
    let mut window = stage.window().await;
    assert_eq!(code(window.try_start(open.id).await), "not_found");
    assert_ne!(window.opens().await.id, open.id);
}

#[tokio::test]
async fn only_the_window_that_typed_or_set_the_size_last_answers_questions() {
    let stage = Stage::new().await;
    let (mut one, mut other) = (stage.window().await, stage.window().await);
    let shell = one.opens().await.shell.0;
    assert!(one.try_read(&shell, 0).await.unwrap().answers);
    assert!(!other.try_read(&shell, 0).await.unwrap().answers);
    other.resizes(&shell).await;
    assert_eq!(other.only().await.cols, Some(100));
    assert!(other.try_read(&shell, 0).await.unwrap().answers);
    assert!(!one.try_read(&shell, 0).await.unwrap().answers);
    let mut by_engine = sent(&shell, b"word");
    by_engine["answer"] = json!(true);
    one.client.ask("terminal.write", by_engine).await;
    assert!(!one.try_read(&shell, 0).await.unwrap().answers);
    drop(other);
    let takes_over = async { while !one.try_read(&shell, 0).await.unwrap().answers {} };
    timeout(WAIT, takes_over).await.expect("the one left does");
}

#[tokio::test]
async fn without_the_keepers_program_one_sentence_says_so_and_the_rest_works() {
    let stage = Stage::new().await;
    std::fs::remove_file(stage.dir().join("bin/clerse-shells")).unwrap();
    let mut window = stage.window().await;
    let (code, why) = window.try_open(None).await.unwrap_err();
    assert_eq!(code, "internal");
    assert!(why.contains("clerse-shells") && why.ends_with('.'), "{why}");
    assert!(!why.contains('\n'), "{why}");
    assert_eq!(stage.rows(), 0);
    assert_eq!(window.list().await, []);
    let other = blank(&mut window.client).await;
    let chat = made(&mut window.client, other, json!([])).await;
    let repo = named(chat, &stage.dir().join("repo"));
    window.client.ask("repo.add", repo).await;
}

#[tokio::test]
async fn a_new_shell_counts_also_when_the_old_one_cannot_be_closed() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let old = window.opens().await;
    stage.keeper.shell_ends(&old.shell.0, 3);
    stage.keeper.refuses_to_close();
    let new = window.try_start(old.id).await.unwrap();
    assert_eq!((new.id, new.state), (old.id, TerminalState::Open));
    assert_ne!(new.shell, old.shell);
    assert_eq!(window.only().await, new);
}

#[tokio::test]
async fn a_start_that_fails_says_why_and_leaves_the_card_as_it_was() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let open = window.opens().await;
    stage.keeper.ends().await;
    let program = stage.dir().join("bin/clerse-shells");
    std::fs::write(&program, "#!/bin/sh\necho 'No room here.' >&2\nexit 1\n").unwrap();
    let (code, why) = window.try_start(open.id).await.unwrap_err();
    assert_eq!(code, "internal");
    assert!(why.contains("No room here."), "{why}");
    let lost = window.only().await;
    assert_eq!((lost.state, lost.shell), (TerminalState::Lost, open.shell));
}

#[tokio::test]
async fn a_start_works_with_all_places_taken_when_its_own_shell_has_ended() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let old = window.opens().await;
    for _ in 1..MOST {
        window.opens().await;
    }
    stage.keeper.shell_ends(&old.shell.0, 3);
    assert_eq!(code(window.try_open(None).await), "busy");
    let new = window.try_start(old.id).await.unwrap();
    assert_eq!((new.id, new.state), (old.id, TerminalState::Open));
    let all = window.list().await;
    assert!(all.iter().all(|one| one.state == TerminalState::Open));
    let of_the_cards: Vec<_> = all.into_iter().map(|one| one.shell.0).collect();
    let (mut held, mut named) = (stage.keeper.names(), of_the_cards);
    held.sort_unstable();
    named.sort_unstable();
    assert_eq!((held.len(), held), (MOST, named));
}

#[tokio::test]
async fn a_start_that_finds_no_place_and_can_make_none_leaves_the_card_as_it_was() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let old = window.opens().await;
    for _ in 1..MOST {
        window.opens().await;
    }
    stage.keeper.shell_ends(&old.shell.0, 3);
    stage.keeper.refuses_to_close();
    let before = window.list().await;
    assert_eq!(code(window.try_start(old.id).await), "busy");
    assert_eq!(window.list().await, before);
}

#[tokio::test]
async fn the_text_of_an_ended_shell_outlives_a_start_that_fails() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    let (old, typed) = (window.opens().await, window.opens().await);
    let mut by_engine = sent(&old.shell.0, b"made-up words");
    by_engine["answer"] = json!(true);
    window.client.ask("terminal.write", by_engine).await;
    stage.keeper.shell_ends(&old.shell.0, 3);
    let before = window.list().await.remove(0);
    assert_eq!(before.state, TerminalState::Ended);
    let hold = stage.keeper.holds_the_next("open");
    let meanwhile = async {
        hold.has_the_call().await;
        stage.keeper.shell_ends(&old.shell.0, 3);
        stage.keeper.was_typed_in(&typed.shell.0);
        stage.keeper.shell_ends(&typed.shell.0, 0);
        let is_heard = |all: &[Terminal]| all.len() == 1;
        other.until("the daemon has heard of both", is_heard).await;
        stage.keeper.refuses_to_open();
        hold.lets_it_go_on().await;
    };
    let (started, ()) = tokio::join!(window.try_start(old.id), meanwhile);
    assert_eq!(code(started), "bad_request");
    assert_eq!(window.only().await, before);
    let shown = window.try_read(&old.shell.0, 0).await.unwrap();
    assert_eq!(text(&shown), "made-up words");
}

#[tokio::test]
async fn a_card_closed_while_its_start_runs_stays_closed() {
    for (fails, says) in [(true, "bad_request"), (false, "not_found")] {
        let stage = Stage::new().await;
        let (mut window, mut other) = (stage.window().await, stage.window().await);
        let old = window.opens().await;
        stage.keeper.shell_ends(&old.shell.0, 3);
        let hold = stage.keeper.holds_the_next("open");
        let meanwhile = async {
            hold.has_the_call().await;
            assert_eq!(other.try_close(old.id, false).await, Ok(Value::Null));
            if fails {
                stage.keeper.refuses_to_open();
            }
            hold.lets_it_go_on().await;
        };
        let (started, ()) = tokio::join!(window.try_start(old.id), meanwhile);
        assert_eq!(code(started), says);
        assert_eq!(window.list().await, [], "the start fails: {fails}");
        until("no shell is left", || stage.keeper.names().is_empty()).await;
    }
}

#[tokio::test]
async fn a_close_goes_on_with_the_shell_that_a_start_gave_the_card() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    let old = window.opens().await;
    stage.keeper.shell_ends(&old.shell.0, 3);
    let hold = stage.keeper.holds_the_next("close");
    let meanwhile = async {
        hold.has_the_call().await;
        other.try_start(old.id).await.unwrap();
        hold.lets_it_go_on().await;
    };
    let (closed, ()) = tokio::join!(window.try_close(old.id, false), meanwhile);
    assert_eq!(closed, Ok(Value::Null));
    assert_eq!(window.list().await, []);
    assert_eq!(stage.keeper.names(), [""; 0]);
}

#[tokio::test]
async fn a_close_leaves_the_shell_a_start_gave_the_card_when_something_runs_in_it() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    let old = window.opens().await;
    stage.keeper.shell_ends(&old.shell.0, 3);
    let hold = stage.keeper.holds_the_next("close");
    let meanwhile = async {
        hold.has_the_call().await;
        let new = other.try_start(old.id).await.unwrap();
        stage.keeper.is_busy(&new.shell.0);
        hold.lets_it_go_on().await;
        new
    };
    let (closed, new) = tokio::join!(window.try_close(old.id, false), meanwhile);
    assert_eq!(code(closed), "busy");
    let stays = window.only().await;
    assert!(stays.busy);
    assert_eq!((stays.id, &stays.shell), (new.id, &new.shell));
    assert_eq!(stage.keeper.names(), [new.shell.0]);
}

#[tokio::test]
async fn an_archived_project_keeps_its_terminals() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let open = window.opens().await;
    for state in ["archived", "active"] {
        let to = json!({"project_id": window.project, "state": state});
        window.client.ask("project.update", to).await;
        assert_eq!(stage.keeper.names(), [open.shell.0.as_str()]);
    }
    assert_eq!(window.list().await, [open]);
}

#[tokio::test]
async fn a_terminal_is_opened_named_closed_and_started_once() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let mut other = stage.window().await;
    let params = json!({"project_id": window.project, "cols": 80, "rows": 24});
    let open = Asked::new(&window.client, ID, "terminal.open", params);
    let first = is_new(&open.by(&mut window.client).await).clone();
    assert_eq!(is_again(&open.by(&mut other.client).await), &first);
    assert_eq!(stage.rows(), 1);

    let it = first["id"].as_i64().unwrap();
    let name = json!({"terminal_id": it, "name": "logs"});
    let name = Asked::new(&window.client, ID + 1, "terminal.rename", name);
    let named = is_new(&name.by(&mut window.client).await).clone();
    assert_eq!(is_again(&name.by(&mut other.client).await), &named);

    let close = json!({"terminal_id": it, "anyway": true});
    let close = Asked::new(&window.client, ID + 2, "terminal.close", close);
    is_new(&close.by(&mut window.client).await);
    assert_eq!(is_again(&open.by(&mut other.client).await), &Value::Null);

    let start = json!({"terminal_id": it, "cols": 90, "rows": 30});
    let start = Asked::new(&window.client, ID + 3, "terminal.start", start);
    let started = is_new(&start.by(&mut window.client).await).clone();
    assert_ne!(started["shell"], first["shell"]);
    assert_eq!(is_again(&close.by(&mut other.client).await), &Value::Null);
    assert_eq!(is_again(&start.by(&mut other.client).await), &started);
    assert_eq!(window.only().await.state, TerminalState::Open);

    let none = json!({"terminal_id": 999, "anyway": true});
    let none = Asked::new(&window.client, ID + 4, "terminal.close", none);
    is_error(
        &none.by(&mut window.client).await,
        ErrorCode::NotFound,
        false,
    );
    is_error(&none.by(&mut other.client).await, ErrorCode::NotFound, true);
}

#[tokio::test]
async fn an_approval_behind_a_message_overtakes_output() {
    let stage = Stage::new().await;
    let lines = [
        init_line(),
        tool_use_line("t1"),
        ask_line("r1"),
        result_line("done"),
    ];
    let fixture = stage.dir().join("fixture.ndjson");
    std::fs::write(&fixture, lines.join("\n")).unwrap();
    write_fake_claude(stage.dir(), fixture.to_str().unwrap(), "");
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    let shell = window.opens().await.shell.0;
    window.listens().await;
    let chat = made(&mut window.client, window.project, json!([])).await;
    let another = made(&mut window.client, window.project, json!([])).await;
    let go = json!({"node_id": chat, "prompt": "go"});
    window.client.ask("turn.send", go).await;
    let asked = window.client.control_request().await.request_id;

    window.sends_all(waiting_reads(&shell, 32)).await;
    until("all reads wait", || stage.keeper.was_asked_to("read") == 32).await;
    stage.keeper.prints(&shell, &vec![b'y'; ONE_ANSWER]);
    until("all are answered", || stage.keeper.reads_answered() == 32).await;
    other.list().await;
    let yes = json!({"request_id": asked, "decision": "allow"});
    let message = json!({"node_id": another, "prompt": "go"});
    window
        .sends_all([(1, "turn.send", message), (2, "permission.respond", yes)])
        .await;
    other.list().await;
    let answers = window.hears(34).await;
    let place = |id| answers.iter().position(|answer| answer.id == id).unwrap();
    let (message, yes) = (place(1), place(2));
    assert!(message < yes, "the order of two requests");
    assert!(yes <= 2, "{} answers with output came first", yes - 1);
    assert_eq!([message, yes].map(|at| refusal(&answers[at])), [None; 2]);
    assert!(answers.iter().all(|one| one.id <= 2 || has_output(one)));
}

#[tokio::test]
async fn a_client_that_never_reads_has_a_limit() {
    let stage = Stage::new().await;
    let (mut hangs, mut other) = (stage.window().await, stage.window().await);
    let (full, quick) = (hangs.opens().await.shell.0, other.opens().await.shell.0);
    hangs.sends_all(waiting_reads(&full, 100)).await;
    until("all reads wait", || {
        stage.keeper.was_asked_to("read") == 100
    })
    .await;
    stage.keeper.prints(&full, &vec![b'y'; ONE_ANSWER]);
    until("all are answered", || stage.keeper.reads_answered() == 100).await;
    for typed in 1..=10 {
        other.types(&quick, b"k").await;
        let shown = other.try_read(&quick, 0).await.unwrap();
        assert_eq!(text(&shown), "k".repeat(typed));
    }

    let answers = hangs.hears(100).await;
    let with_output = answers.iter().filter(|one| has_output(one)).count();
    assert!(with_output <= PLACES + 1, "{with_output} answers were held");
    let refused = answers.iter().filter_map(refusal);
    assert_eq!(refused.clone().count(), 100 - with_output);
    assert!(refused.into_iter().all(|code| code == ErrorCode::Busy));
    let again = hangs.try_read(&full, 0).await.unwrap();
    assert_eq!(again.shown.end, ONE_ANSWER as u64, "the places are free");
}

#[tokio::test]
async fn forty_waiting_reads_are_no_limit() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let (quiet, other) = (window.opens().await.shell.0, window.opens().await.shell.0);
    window.sends_all(waiting_reads(&quiet, 40)).await;
    until("all reads wait", || stage.keeper.was_asked_to("read") == 40).await;
    window.types(&other, b"word").await;
    let shown = window.try_read(&other, 0).await.unwrap();
    assert_eq!(text(&shown), "word");
}

#[tokio::test]
async fn keys_of_a_cut_connection_are_dropped() {
    let stage = Stage::new().await;
    let (mut cut, mut other) = (stage.window().await, stage.window().await);
    let shell = other.opens().await.shell.0;
    other.types(&shell, b"0").await;
    cut.only().await;
    let connections = stage.keeper.connections();
    let hold = stage.keeper.holds_the_next("write");
    let keys = [(1, "a"), (2, "b"), (3, "c")];
    let keys = keys.map(|(id, key)| (id, "terminal.write", sent(&shell, key.as_bytes())));
    cut.sends_all(keys).await;
    hold.has_the_call().await;
    cut.until_all_is_taken().await;
    assert!(!other.try_read(&shell, 0).await.unwrap().answers);
    drop(cut);
    until("its line to the keeper ends", || {
        stage.keeper.connections() == connections - 1
    })
    .await;
    let takes_over = async { while !other.try_read(&shell, 0).await.unwrap().answers {} };
    timeout(WAIT, takes_over).await.expect("the one left does");
    other.types(&shell, b"z").await;
    assert_eq!(text(&other.try_read(&shell, 0).await.unwrap()), "0z");
    assert_eq!(stage.keeper.was_asked_to("write"), 3, "0, a and z");
}

async fn waiting_keys_are_dropped_when<T>(it_ends: impl AsyncFnOnce(&Stage, Window) -> T) {
    let stage = Stage::new().await;
    let mut cut = stage.window_with(stage.client_of_one_app().await).await;
    let mut other = stage.window().await;
    let shell = other.opens().await.shell.0;
    let connections = stage.keeper.connections();
    let [open, write] = ["open", "write"].map(|call| stage.keeper.holds_the_next(call));
    let new = json!({"project_id": cut.project, "cols": 80, "rows": 24});
    cut.sends_all([
        (1, "terminal.open", new),
        (2, "terminal.write", sent(&shell, b"a")),
        (3, "terminal.write", sent(&shell, b"b")),
    ])
    .await;
    open.has_the_call().await;
    write.has_the_call().await;
    cut.until_all_is_taken().await;
    let _still_there = it_ends(&stage, cut).await;
    for _ in 0..3 {
        other.list().await;
    }
    write.lets_it_go_on().await;
    let typed = async { while text(&other.try_read(&shell, 0).await.unwrap()).is_empty() {} };
    timeout(WAIT, typed).await.expect("what it had is typed");
    other.types(&shell, b"z").await;
    assert_eq!(text(&other.try_read(&shell, 0).await.unwrap()), "az");
    assert_eq!(
        stage.keeper.connections(),
        connections + 1,
        "its line stays"
    );
    open.lets_it_go_on().await;
}

#[tokio::test]
async fn keys_of_a_cut_connection_are_dropped_also_while_another_call_of_it_goes_on() {
    waiting_keys_are_dropped_when(async |_, cut| drop(cut)).await;
}

#[tokio::test]
async fn keys_of_a_connection_are_dropped_when_a_newer_one_of_its_app_comes() {
    waiting_keys_are_dropped_when(async |stage, older| (older, stage.client_of_one_app().await))
        .await;
}

#[tokio::test]
async fn many_keys_keep_their_order() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let shell = window.opens().await.shell.0;
    let hold = stage.keeper.holds_the_next("write");
    let words: Vec<_> = (0..300).map(|number| format!("{number} ")).collect();
    let keys = (1..).zip(&words);
    let keys = keys.map(|(id, word)| (id, "terminal.write", sent(&shell, word.as_bytes())));
    window.sends_all(keys).await;
    hold.has_the_call().await;
    let mut answers = window.until_all_is_taken().await;
    hold.lets_it_go_on().await;
    answers.extend(window.hears(300 - answers.len()).await);
    assert!(answers.iter().all(|one| refusal(one).is_none()));
    let shown = window.try_read(&shell, 0).await.unwrap();
    assert_eq!(text(&shown), words.concat());
}

#[tokio::test]
async fn keys_behind_some_that_failed_are_not_typed() {
    let stage = Stage::new().await;
    let (mut window, mut other) = (stage.window().await, stage.window().await);
    let opened = window.opens().await;
    let hold = stage.keeper.holds_the_next("write");
    let keys = [(1, "rm a"), (2, "b"), (3, "\n")];
    let keys = keys.map(|(id, key)| (id, "terminal.write", sent(&opened.shell.0, key.as_bytes())));
    window.sends_all(keys).await;
    hold.has_the_call().await;
    let mut answers = window.until_all_is_taken().await;
    other.try_close(opened.id, true).await.unwrap();
    hold.lets_it_go_on().await;
    answers.extend(window.hears(3 - answers.len()).await);
    assert_eq!(
        answers.iter().map(|one| one.id).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let gone = |one: &Response| refusal(one) == Some(ErrorCode::NotFound);
    assert!(answers.iter().all(gone), "{answers:?}");
    assert_eq!(stage.keeper.was_asked_to("write"), 1);
}

#[tokio::test]
async fn at_most_a_megabyte_of_keys_waits_for_one_terminal() {
    const MB: usize = 1024 * 1024;
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let (shell, second) = (window.opens().await.shell.0, window.opens().await.shell.0);
    let hold = stage.keeper.holds_the_next("write");
    let all = |id, key, count| (id, "terminal.write", sent(&shell, &vec![key; count]));
    window
        .sends_all([
            all(1, b'a', MB - 1000),
            all(2, b'b', 1001),
            all(3, b'c', 1000),
        ])
        .await;
    hold.has_the_call().await;
    let refused = window.hears(1).await;
    assert_eq!(
        (refused[0].id, refusal(&refused[0])),
        (2, Some(ErrorCode::Busy))
    );
    window.types(&second, &vec![b'd'; MB]).await;
    hold.lets_it_go_on().await;
    let answers = window.hears(2).await;
    assert!(answers.iter().all(|one| refusal(one).is_none()));
    let shown = text(&window.try_read(&shell, 0).await.unwrap());
    assert!(shown == "a".repeat(MB - 1000) + &"c".repeat(1000));
    window.types(&shell, &vec![b'e'; MB]).await;
}

#[tokio::test]
async fn a_daemon_says_that_it_does_terminals_when_the_keepers_program_is_there() {
    let stage = Stage::new().await;
    let said = |window: Window| window.client.first.unwrap()["can"].take();
    let all = json!(["numbers", "once", "files", "terminals"]);
    assert_eq!(said(stage.window().await), all);
    std::fs::remove_file(stage.dir().join("bin/clerse-shells")).unwrap();
    let without = json!(["numbers", "once", "files"]);
    assert_eq!(said(stage.window().await), without);
}

#[tokio::test]
async fn a_read_of_nothing_or_of_too_much_is_refused() {
    let stage = Stage::new().await;
    let mut window = stage.window().await;
    let shell = window.opens().await.shell.0;
    for (most, is_right) in [(0, false), (1, true), (262_144, true), (262_145, false)] {
        let read = json!({"shell": shell, "most": most, "skip": true});
        let answer = window.client.try_ask("terminal.read", read).await;
        match is_right {
            true => drop(answer.unwrap()),
            false => assert_eq!(code(answer), "bad_request", "{most}"),
        }
    }
}
