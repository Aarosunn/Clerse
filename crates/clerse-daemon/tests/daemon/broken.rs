use crate::codex_chats::{
    ASKS_AND_IS_DENIED, SAYS_PINEAPPLE, START, STARTS_A_THREAD, codex_bin, script,
};
use crate::harness::*;
use clerse_protocol::{EndReason, Event, Node, NodeContent, NodeStatus, ServerMsg};
use serde_json::{Value, json};
use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::thread::ScopedJoinHandle;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_millis(300);
const CODEX_STOP_LIMIT: Duration = Duration::from_secs(6);
const WAIT_FOR_50_MB: Duration = Duration::from_secs(180);

struct Broken {
    env: Env,
    c: Client,
    project: i64,
    account: Option<i64>,
}

#[derive(Clone, Copy)]
enum Cli {
    Claude,
    Codex,
}

type Case = (&'static str, usize, bool);

fn at_each(
    how: &'static str,
    lines: impl IntoIterator<Item = usize>,
    silent: &[usize],
) -> Vec<Case> {
    let case = |at| (how, at, silent.contains(&at));
    lines.into_iter().map(case).collect()
}

const DAEMONS: usize = 8;

fn breaks(cli: Cli, cases: &[Vec<Case>]) {
    let cases = &cases.concat();
    let failed: Vec<String> = std::thread::scope(|threads| {
        let daemons: Vec<_> = (0..DAEMONS.min(cases.len()))
            .map(|n| threads.spawn(move || one_daemon(cli, cases.iter().skip(n).step_by(DAEMONS))))
            .collect();
        let failure = |daemon: ScopedJoinHandle<Result<(), String>>| match daemon.join() {
            Ok(end) => end.err(),
            Err(panic) => Some(reason(panic)),
        };
        daemons.into_iter().filter_map(failure).collect()
    });
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

fn one_daemon<'a>(cli: Cli, cases: impl Iterator<Item = &'a Case>) -> Result<(), String> {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_all().build().unwrap();
    let mut broken = runtime.block_on(async {
        match cli {
            Cli::Claude => Broken::claude().await,
            Cli::Codex => Broken::codex().await,
        }
    });
    for &(how, at, silent) in cases {
        std::eprintln!("-- {how} at {at}");
        let case = AssertUnwindSafe(|| runtime.block_on(broken.breaks(how, at, silent)));
        catch_unwind(case).map_err(|why| format!("{how} at {at}: {}", reason(why)))?;
    }
    Ok(())
}

fn reason(panic: Box<dyn Any + Send>) -> String {
    match panic.downcast::<String>() {
        Ok(words) => *words,
        Err(panic) => (*panic.downcast::<&str>().expect("a panic says why")).to_owned(),
    }
}

async fn unless_silent(read: impl Future<Output = ServerMsg>, fault: &Path) -> Option<ServerMsg> {
    let mut read = pin!(read);
    loop {
        let broke = !fault.exists();
        match tokio::time::timeout(PATIENCE, read.as_mut()).await {
            Ok(msg) => return Some(msg),
            Err(_) if broke => return None,
            Err(_) => {}
        }
    }
}

impl Broken {
    async fn claude() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let fixture = format!(
            "{}/../../dev/fixtures/claude/deny.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        let extra = format!("FAKE_BREAK='{}/break'", dir.path().display());
        let env = Env::build(dir, &fixture, &extra).await;
        let mut c = env.client().await;
        let (project, _) = c.setup(&env.proj()).await;
        Self {
            env,
            c,
            project,
            account: None,
        }
    }

    async fn codex() -> Self {
        let env = Env::new("allow").await;
        let extra = format!("FAKE_BREAK='{}/break'", env.dir.path().display());
        let script = script(&[
            START,
            ASKS_AND_IS_DENIED,
            SAYS_PINEAPPLE,
            STARTS_A_THREAD,
            SAYS_PINEAPPLE,
        ]);
        let bin = codex_bin(&env, &script, &extra);
        let mut c = env.client().await;
        let account = json!({ "driver": "codex", "name": "Codex", "bin": bin });
        let account = c.call("account.add", account).await["id"].as_i64();
        let (project, _) = c.setup(&env.proj()).await;
        Self {
            env,
            c,
            project,
            account,
        }
    }

    fn fault(&self) -> PathBuf {
        self.env.dir.path().join("break")
    }

    async fn turn(&mut self, node: i64, silent: bool) -> Node {
        let mut send = json!({ "node_id": node, "prompt": "go" });
        if let Some(account) = self.account {
            send["account_id"] = account.into();
        }
        let started = self.c.call("turn.send", send).await;
        let id = started["assistant_node"]["id"].as_i64().unwrap();
        let fault = self.fault();
        let mut stops = silent;
        loop {
            let event = match self.c.events.pop_front() {
                Some(event) => event,
                None => {
                    let read = self.c.read();
                    let read = if stops {
                        unless_silent(read, &fault).await
                    } else {
                        Some(read.await)
                    };
                    match read {
                        Some(ServerMsg::Event(msg)) => msg.event,
                        Some(ServerMsg::Response(r)) => panic!("{r:?}"),
                        None => {
                            stops = false;
                            self.c.wait += CODEX_STOP_LIMIT;
                            self.c.call("turn.cancel", json!({ "node_id": id })).await;
                            continue;
                        }
                    }
                }
            };
            match event {
                Event::ControlRequest(asked) => {
                    let no = json!({ "request_id": asked.request_id, "decision": "deny" });
                    let _ = self.c.try_call("permission.respond", no).await;
                }
                Event::Result { node_id, .. } if node_id == id => break,
                Event::Error { node_id, .. } if node_id == Some(id) => break,
                _ => {}
            }
        }
        let nodes = self.c.nodes(self.project).await;
        nodes.into_iter().find(|n| n.id == id).unwrap()
    }

    async fn breaks(&mut self, how: &str, at: usize, silent: bool) {
        let shells = self.c.call("shell.running", json!({})).await;
        for shell in shells.as_array().unwrap() {
            let stop = json!({ "shell_id": shell["id"] });
            self.c.call("shell.stop", stop).await;
        }
        setting(&mut self.c, "live_memory_mb", json!(0)).await;
        self.no_cli().await;
        self.c.wait = match how {
            "long" => WAIT_FOR_50_MB,
            _ => WAIT,
        };
        setting(&mut self.c, "live_memory_mb", Value::Null).await;
        let root = self.c.new_chat(self.project).await;
        let file = self.fault();
        std::fs::write(&file, format!("{at} {how}")).unwrap();
        let reply = self.turn(root, silent).await;
        assert!(!file.exists(), "nothing broke");
        let c = &reply.content;
        assert_ne!(reply.status, NodeStatus::Streaming);
        let failed = reply.status == NodeStatus::Error;
        assert_eq!(c.error.is_some(), failed);
        assert!(c.error.as_deref() != Some(""), "no reason");
        assert_eq!(silent, c.end == Some(EndReason::Cancelled), "{c:?}");
        let open = self.c.call("inbox.list", json!({ "since": 0 })).await;
        assert_eq!(open["pending"], json!([]));

        self.says_how_it_died(how, c);

        let next = self.turn(reply.id, false).await;
        let c = &next.content;
        assert_eq!(next.status, NodeStatus::Done, "next: {c:?}");
        assert!(!c.text.is_empty(), "next");
    }

    fn says_how_it_died(&self, how: &str, reply: &NodeContent) {
        let says = match how {
            "dies" | "quiet" => "(exit status: 3)",
            "leaves" => "(exit status: 0)",
            "killed" => "SIGKILL",
            _ => return,
        };
        let why = reply.error.as_deref().unwrap();
        assert_eq!(reply.end, Some(EndReason::Crashed), "{why}");
        let name = if self.account.is_some() {
            "Codex"
        } else {
            "claude"
        };
        assert!(why.starts_with(name) && why.contains(says), "{why}");
        assert_eq!(why.contains("out of memory"), how == "dies", "{why}");
        assert!(!why.ends_with(": "), "{why}");
    }

    async fn no_cli(&self) {
        let ours = format!("FAKE_BREAK={}/break\0", self.env.dir.path().display());
        let any = || {
            (std::fs::read_dir("/proc").unwrap().flatten())
                .filter_map(|p| std::fs::read(p.path().join("environ")).ok())
                .any(|env| String::from_utf8_lossy(&env).contains(&ours))
        };
        let gone = async {
            while any() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let limit = Duration::from_secs(30);
        tokio::time::timeout(limit, gone)
            .await
            .expect("every CLI ends");
    }
}

/// The lines of Claude's turn (`deny.ndjson`): the ask, and the end.
const LINES: usize = 44;
const ASK: usize = 33;
const END: usize = LINES - 1;
const SOME: [usize; 9] = [0, 1, 6, 20, ASK - 1, ASK, ASK + 1, END - 1, END];
const CODEX_TAKES_THE_RULES: usize = 6;
const CODEX_ASK: usize = 14;
const CODEX_END: usize = 28;
const CODEX_OPENS: [usize; 5] = [0, 1, 2, 3, 4];
const CODEX_SOME: [usize; 10] = [
    0,
    2,
    4,
    CODEX_TAKES_THE_RULES,
    10,
    CODEX_ASK - 1,
    CODEX_ASK,
    CODEX_ASK + 1,
    CODEX_END - 1,
    CODEX_END,
];

const DEATHS: [&str; 4] = ["dies", "quiet", "leaves", "killed"];

#[test]
fn a_damaged_line_of_claude_does_not_hold_the_turn() {
    let cases = [
        at_each("bytes", 0..LINES, &[]),
        at_each("twice", SOME, &[]),
        at_each("cut", 0..LINES, &[]),
        at_each("long", [0, 6, ASK, END], &[]),
    ];
    breaks(Cli::Claude, &cases);
}

#[test]
fn a_lost_line_of_claude_costs_no_more_than_the_line() {
    let cases = [
        at_each("drop", 0..LINES, &[ASK, END]),
        at_each("glue", SOME, &[ASK, END]),
        at_each("swap", SOME, &[ASK, END]),
        at_each("type", SOME, &[ASK]),
    ];
    breaks(Cli::Claude, &cases);
}

#[test]
fn claude_may_die_or_go_silent_at_any_point() {
    let lines = [0, 12, ASK, END];
    let mut cases = DEATHS.map(|how| at_each(how, SOME, &[])).to_vec();
    cases.push(at_each("orphan", lines, &[]));
    cases.push(at_each("mute", lines, &lines));
    breaks(Cli::Claude, &cases);
}

#[test]
fn a_damaged_line_of_codex_does_not_hold_the_turn() {
    let cases = [
        at_each("bytes", 0..=CODEX_END, &[]),
        at_each("twice", 0..=CODEX_END, &[]),
        at_each("cut", 0..=CODEX_END, &[4]),
        at_each("long", [4, 6, 7, CODEX_ASK, CODEX_END], &[4]),
        at_each("type", 0..=CODEX_END, &[4, CODEX_END]),
    ];
    breaks(Cli::Codex, &cases);
}

#[test]
fn a_lost_line_of_codex_costs_no_more_than_the_line() {
    let of_the_turn = [CODEX_TAKES_THE_RULES, CODEX_ASK, CODEX_END];
    let needed = [&CODEX_OPENS[..], &of_the_turn].concat();
    let joined = [0, 1, 2, 4, 5, CODEX_TAKES_THE_RULES, CODEX_ASK, CODEX_END];
    let cases = [
        at_each("drop", 0..=CODEX_END, &needed),
        at_each(
            "swap",
            0..CODEX_END,
            &[0, 1, 2, 4, CODEX_TAKES_THE_RULES, CODEX_ASK],
        ),
        at_each("glue", 0..=CODEX_END, &joined),
    ];
    breaks(Cli::Codex, &cases);
}

#[test]
fn codex_may_die_or_go_silent_at_any_point() {
    let lines = [0, 1, 4, CODEX_TAKES_THE_RULES, CODEX_ASK, CODEX_END];
    let mut cases = DEATHS.map(|how| at_each(how, CODEX_SOME, &[])).to_vec();
    cases.push(at_each("orphan", [CODEX_ASK], &[]));
    cases.push(at_each("mute", lines, &lines));
    breaks(Cli::Codex, &cases);
}
