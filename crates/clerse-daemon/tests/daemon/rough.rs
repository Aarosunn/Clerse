//! Rough handling: the daemon's own process killed with SIGKILL at each moment of a chat and started
//! again, and orders that cross each other. Whatever the moment: no reply is left `streaming`, no
//! request waits, no agent or shell is said to run, no CLI of before is left, and the next message in
//! every chat gets its answer.

use crate::agy_chats::{self, agy_bin};
use crate::codex_chats::{self, codex_bin};
use crate::harness::*;
use crate::shells::{self, shells};
use crate::spawned::{
    HOLD, Mcp, agents, bash_line, calls, chat, second_account, spawn_line, until, works,
};
use crate::turns::{asks, chat_and_branch};
use clerse_protocol::{AgentStatus, EndReason, Event, Node, NodeStatus, ShellStatus};
use serde_json::{Value, json};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Stdio;
use tokio::process::{Child, Command};

fn reply_of(sent: Value) -> i64 {
    sent["assistant_node"]["id"].as_i64().unwrap()
}

/// Waits until no `claude` that was started so far, on either account, is there any more.
async fn no_cli_left(env: &Env) {
    let log = |name| std::fs::read_to_string(env.dir.path().join(name)).unwrap_or_default();
    let logs = log("fake.log") + &log("second.log");
    let gone = |pid: &str| {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.is_empty() || stat.contains(") Z ")
    };
    until("every CLI ends", || {
        logs.lines()
            .filter_map(|l| l.strip_prefix("pid "))
            .all(gone)
    })
    .await;
}

/// Sends a message after `node`, with a no to whatever is asked. Returns the reply once it is done.
async fn goes_on(c: &mut Client, node: i64) -> i64 {
    let id = reply_of(c.start(node, "go on").await.unwrap());
    loop {
        match c.wait_event(|_| true).await {
            Event::ControlRequest(asked) => {
                let no = json!({"request_id": asked.request_id, "decision": "deny"});
                c.call("permission.respond", no).await;
            }
            Event::Result { node_id, .. } if node_id == id => return id,
            Event::Error {
                node_id, message, ..
            } if node_id == Some(id) => panic!("{message}"),
            _ => {}
        }
    }
}

/// The nodes of the one project; none of them streams, and no request waits.
async fn at_rest(c: &mut Client) -> Vec<Node> {
    let nodes = c.nodes(1).await;
    assert!(nodes.iter().all(|n| n.status != NodeStatus::Streaming));
    let inbox = c.call("inbox.list", json!({"since": 0})).await;
    assert_eq!(inbox["pending"], json!([]));
    nodes
}

/// The daemon as a process, on the folders of `env`, whose own daemon has ended.
struct Daemon {
    env: Env,
    child: Child,
}

impl Daemon {
    async fn new(mut env: Env) -> Self {
        env.daemon.take().unwrap().shutdown().await;
        let child = Self::spawn(&env).await;
        Self { env, child }
    }

    async fn spawn(env: &Env) -> Child {
        let d = env.dir.path();
        let child = Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
            .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
            .env("CLERSE_DATA_DIR", d.join("data"))
            .env("CLERSE_CLAUDE_BIN", d.join("claude.sh"))
            .env("CLERSE_CODEX_BIN", "none")
            .env("CLERSE_AGY_BIN", "none")
            .env("CLERSE_TRANSCRIPTS_DIR", d.join("transcripts"))
            .env("CLERSE_TASKS_DIR", d.join("tasks"))
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        until("the daemon answers", || {
            UnixStream::connect(d.join("run/clerse.sock")).is_ok()
        })
        .await;
        child
    }

    /// SIGKILL, and a new one. Then what always must hold, with a message after each of `replies`.
    async fn dies_and_returns(&mut self, replies: &[i64]) -> Client {
        self.child.kill().await.unwrap();
        // A CLI that was being started holds the socket too, until it is one.
        let socket = self.env.dir.path().join("run/clerse.sock");
        until("nobody listens", || UnixStream::connect(&socket).is_err()).await;
        no_cli_left(&self.env).await;
        self.child = Self::spawn(&self.env).await;
        let mut c = self.env.client().await;
        c.call("events.subscribe", json!({"project_id": 1})).await;
        for n in at_rest(&mut c).await {
            let broken = n.status == NodeStatus::Error;
            assert_eq!(broken, n.content.end == Some(EndReason::DaemonRestarted));
            assert_eq!(broken, n.content.error.is_some());
        }
        assert_eq!(c.call("shell.running", json!({})).await, json!([]));
        for reply in replies {
            goes_on(&mut c, *reply).await;
        }
        c
    }
}

#[tokio::test]
async fn killed_right_after_a_send() {
    let mut daemon = Daemon::new(Env::new("deny").await).await;
    let mut c = daemon.env.client().await;
    let (_, root) = c.setup(&daemon.env.proj()).await;
    let reply = reply_of(c.start(root, "one").await.unwrap());
    let mut c = daemon.dies_and_returns(&[reply]).await;
    assert!(c.nodes(1).await.iter().any(|n| n.content.text == "one"));
}

#[tokio::test]
async fn killed_while_text_streams() {
    let mut lines = vec![init_line(), text_start_line()];
    lines.extend((0..20).map(|n| delta_line(&format!("{n} "))));
    lines.extend([assistant_text_line("all of it"), result_line("all of it")]);
    let env = chat(&lines, "FAKE_CLAUDE_DELAY_MS=20").await;
    let mut daemon = Daemon::new(env).await;
    let mut c = daemon.env.client().await;
    let (_, root) = c.setup(&daemon.env.proj()).await;
    let reply = reply_of(c.start(root, "one").await.unwrap());
    c.wait_event(|e| matches!(e, Event::AssistantDelta { .. }))
        .await;
    daemon.dies_and_returns(&[reply]).await;
}

#[tokio::test]
async fn killed_while_a_chat_and_its_branch_ask() {
    let mut daemon = Daemon::new(Env::new("deny").await).await;
    let mut c = daemon.env.client().await;
    let (_, a1, branch) = chat_and_branch(&daemon.env, &mut c).await;
    let replies = [
        reply_of(c.start(a1, "two").await.unwrap()),
        reply_of(c.start(branch, "instead").await.unwrap()),
    ];
    asks(&mut c, replies).await;
    daemon.dies_and_returns(&replies).await;
}

#[tokio::test]
async fn killed_while_shells_run_in_a_chat_and_in_a_deleted_branch() {
    let mut daemon = Daemon::new(shells::env(&["b1"], "resume", "").await).await;
    let mut c = daemon.env.client().await;
    let (_, root) = c.setup(&daemon.env.proj()).await;
    let a1 = c.turn(root, "start one").await;
    let branch = json!({"project_id": 1, "parent_id": a1});
    let branch = c.call("branch.create", branch).await["id"]
        .as_i64()
        .unwrap();
    c.turn(branch, "start another").await;
    c.call("node.delete", json!({"node_id": branch})).await;
    let mut c = daemon.dies_and_returns(&[a1]).await;
    assert!(c.nodes(1).await.iter().all(|n| n.id != branch));
    // The turn after the restart left one of its own.
    let shells = shells(&mut c, a1).await;
    let before = shells.iter().find(|s| s.parent_node_id == a1).unwrap();
    assert_eq!(before.status, ShellStatus::Stopped);
    c.call("node.restore", json!({"node_id": branch})).await;
    assert!(c.nodes(1).await.iter().any(|n| n.id == branch));
}

/// A chat that has called `spawn_agent` once, on a second account whose agents run until stopped.
async fn chat_with_an_agent() -> (Env, Value) {
    let task = json!({"name": "n", "task": "t", "account": 2});
    let env = chat(&[init_line(), spawn_line("c0", task.clone())], HOLD).await;
    (env, task)
}

#[tokio::test]
async fn killed_while_an_agent_works() {
    let (env, task) = chat_with_an_agent().await;
    let mut daemon = Daemon::new(env).await;
    let mut c = daemon.env.client().await;
    second_account(&daemon.env, &mut c, &[init_line(), bash_line()], HOLD).await;
    let (_, root) = c.setup(&daemon.env.proj()).await;
    calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&daemon.env.argv(0)).await;
    let id = mcp.spawn(&task).await.unwrap();
    works(&mut c, id).await;
    let mut c = daemon.dies_and_returns(&[]).await;
    let agents = agents(&mut c, root).await;
    assert_eq!(agents.len(), 1);
    assert_ne!(agents[0].status, AgentStatus::Running);
}

/// What the daemon answered is stored, also when it dies at once after.
#[tokio::test]
async fn killed_after_a_clear_and_an_undo() {
    let mut daemon = Daemon::new(Env::new("resume").await).await;
    let mut c = daemon.env.client().await;
    let (_, a1, u2) = two_turns(&daemon.env, &mut c).await;
    let branch = json!({"project_id": 1, "parent_id": a1});
    let branch = c.call("branch.create", branch).await["id"]
        .as_i64()
        .unwrap();
    let reply = c.turn(branch, "instead").await;
    c.call("node.delete", json!({"node_id": branch})).await;
    c.call("node.restore", json!({"node_id": branch})).await;
    c.call("node.delete", json!({"node_id": branch})).await;
    c.call("chat.clear", json!({"node_id": u2})).await;
    let mut c = daemon.dies_and_returns(&[]).await;
    let nodes = c.nodes(1).await;
    assert!(nodes.iter().all(|n| n.id != branch && n.id != reply));
    assert_eq!(nodes[0].content.window_session_epoch, Some(1));
    let last = nodes.iter().find(|n| n.parent_id == Some(u2)).unwrap().id;
    let after = goes_on(&mut c, last).await;
    let nodes = c.nodes(1).await;
    let after = nodes.iter().find(|n| n.id == after).unwrap();
    assert_eq!(after.content.session_epoch, 1);
}

/// A CLI is stopped (SIGSTOP) while what it started is looked up, and then killed. The daemon that dies
/// between the two must not leave it stopped, which would be for ever.
#[tokio::test]
async fn killed_while_it_ends_its_clis() {
    let state = |pid: i32| {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.rsplit(") ").next().and_then(|s| s.chars().next())
    };
    let pids = |env: &Env, file: &str, before: &str| -> Vec<i32> {
        let text = std::fs::read_to_string(env.dir.path().join(file)).unwrap_or_default();
        let pids = text.lines().filter_map(|l| l.strip_prefix(before));
        pids.filter_map(|pid| pid.trim().parse().ok()).collect()
    };
    let env = chat(&[init_line(), text_start_line()], HOLD).await;
    give_command(&env.dir.path().join("claude.sh"));
    let mut daemon = Daemon::new(env).await;
    let (project, _) = (daemon.env.client().await).setup(&daemon.env.proj()).await;
    let mut hits = 0;
    for round in 0..6 {
        let mut c = daemon.env.client().await;
        for _ in 0..2 {
            let root = c.new_chat(project).await;
            c.start(root, "one").await.unwrap();
        }
        until("they all run", || {
            pids(&daemon.env, "fake.log", "pid ").len() >= 2 * (round + 1)
        })
        .await;
        let clis = pids(&daemon.env, "fake.log", "pid ");
        // It ends them all, one after the other.
        let id = daemon.child.id().unwrap() as i32;
        // SAFETY: plain system calls, on a child that is not waited for yet.
        unsafe { libc::kill(id, libc::SIGTERM) };
        while daemon.child.try_wait().unwrap().is_none() {
            if clis.iter().any(|cli| state(*cli) == Some('T')) {
                unsafe { libc::kill(id, libc::SIGKILL) };
                hits += 1;
                break;
            }
        }
        daemon.child.wait().await.unwrap();
        no_cli_left(&daemon.env).await;
        let commands = pids(&daemon.env, "claude.sh.commands", "");
        assert!(commands.len() >= 2 * (round + 1));
        until("no command is stopped", || {
            commands.iter().all(|c| state(*c) != Some('T'))
        })
        .await;
        for command in commands {
            // Of this test: one whose CLI ended by itself goes on.
            let comm = std::fs::read_to_string(format!("/proc/{command}/comm"));
            if comm.is_ok_and(|name| name == "sleep\n") {
                unsafe { libc::kill(command, libc::SIGKILL) };
            }
        }
        daemon.child = Daemon::spawn(&daemon.env).await;
    }
    assert!(hits > 0, "the moment was never met");
}

/// The CLI of the script `cli` goes on when its input has closed, and runs a command in a session of its
/// own. Both ids of each of its processes go to a file beside it ([`pids`]).
fn never_ends(cli: &Path) {
    let script = std::fs::read_to_string(cli).unwrap();
    let run = script.strip_prefix("#!/bin/sh\n").unwrap();
    let text = format!(
        "#!/bin/sh\nfake() {{\n{run}}}\n[ \"$1\" = --version ] && fake \"$@\"\n\
         setsid sleep 600 >/dev/null 2>&1 </dev/null &\necho $! $$ >> \"$0.pids\"\n\
         (fake \"$@\")\nexec sleep 600\n"
    );
    std::fs::write(cli, text).unwrap();
}

fn pids(cli: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(format!("{}.pids", cli.display())).unwrap_or_default();
    text.split_whitespace().map(str::to_owned).collect()
}

fn ended(pid: &String) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.is_empty() || stat.contains(") Z ")
}

/// The guard that `daemon` has started.
fn guard_of(daemon: u32) -> Option<String> {
    let all = std::fs::read_dir("/proc").unwrap().flatten();
    all.filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok())
        .find_map(|stat| {
            let (pid, rest) = stat.split_once(" (clerse-guard) ")?;
            let parent = rest.split(' ').nth(1)?;
            (parent == daemon.to_string()).then(|| pid.to_owned())
        })
}

/// The daemon ends by `signal` while a process of `cli` runs, which does not mind.
async fn dies_before(daemon: &mut Daemon, cli: &Path, signal: i32) {
    until("it runs", || pids(cli).len() == 2).await;
    let id = daemon.child.id().unwrap();
    until("it is guarded", || guard_of(id).is_some()).await;
    let mut all = pids(cli);
    all.extend(guard_of(id));
    assert!(!all.iter().any(ended));
    // SAFETY: a plain system call, on a child that is not waited for yet.
    unsafe { libc::kill(id as i32, signal) };
    daemon.child.wait().await.unwrap();
    until("the CLI, its command and the guard end", || {
        all.iter().all(ended)
    })
    .await;
}

async fn a_claude_that_hangs_ends(signal: i32) {
    let env = chat(&[init_line()], "FAKE_CLAUDE_NO_READ=1").await;
    let cli = env.dir.path().join("claude.sh");
    never_ends(&cli);
    let mut daemon = Daemon::new(env).await;
    let mut c = daemon.env.client().await;
    let (_, root) = c.setup(&daemon.env.proj()).await;
    c.start(root, "one").await.unwrap();
    dies_before(&mut daemon, &cli, signal).await;
}

#[tokio::test]
async fn a_claude_that_hangs_ends_with_a_killed_daemon() {
    a_claude_that_hangs_ends(libc::SIGKILL).await;
}

#[tokio::test]
async fn a_claude_that_hangs_ends_with_a_stopped_daemon() {
    a_claude_that_hangs_ends(libc::SIGTERM).await;
}

/// A chat on a CLI of its own, whose process is kept after the first reply.
async fn a_kept_one_ends(env: Env, driver: &str, cli: &Path) {
    never_ends(cli);
    let mut daemon = Daemon::new(env).await;
    let mut c = daemon.env.client().await;
    let add = json!({"driver": driver, "name": "Other", "bin": cli});
    let account = c.call("account.add", add).await["id"].clone();
    let (_, root) = c.setup(&daemon.env.proj()).await;
    let send = json!({"node_id": root, "prompt": "hi", "account_id": account});
    let reply = reply_of(c.call("turn.send", send).await);
    c.finished(reply).await;
    dies_before(&mut daemon, cli, libc::SIGKILL).await;
}

#[tokio::test]
async fn a_codex_that_hangs_ends_with_a_killed_daemon() {
    let env = Env::new("allow").await;
    let script = codex_chats::script(&[codex_chats::START, codex_chats::SAYS_PINEAPPLE]);
    let cli = codex_bin(&env, &script, "");
    a_kept_one_ends(env, "codex", &cli).await;
}

#[tokio::test]
async fn an_antigravity_that_hangs_ends_with_a_killed_daemon() {
    let env = Env::new("allow").await;
    let script = [
        agy_chats::start(),
        agy_chats::turn(agy_chats::ONE, 60, "hello"),
    ]
    .concat();
    let cli = agy_bin(&env, &script, "");
    a_kept_one_ends(env, "antigravity", &cli).await;
}

/// The call and the Stop come on two connections at the same moment, in whichever order.
#[tokio::test]
async fn a_stop_that_crosses_the_start_of_an_agent_leaves_none_running() {
    let (env, task) = chat_with_an_agent().await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), bash_line()], HOLD).await;
    let (pid, mut root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    for n in 0..8 {
        let reply = calls(&mut c, root, "go", 1).await;
        let mut mcp = Mcp::start(&env.argv(n)).await;
        let stop = json!({"node_id": reply});
        let (_, _) = tokio::join!(mcp.spawn(&task), c.call("turn.cancel", stop));
        // The Stop of an agent is told after the end of its chat's reply.
        no_cli_left(&env).await;
        at_rest(&mut c).await;
        for agent in agents(&mut c, root).await {
            assert_eq!(agent.status, AgentStatus::Stopped, "round {n}");
        }
        root = c.new_chat(pid).await;
    }
}

#[tokio::test]
async fn a_branch_deleted_while_its_agent_works_takes_it_along() {
    let (env, task) = chat_with_an_agent().await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), bash_line()], HOLD).await;
    let (_, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = calls(&mut c, root, "go", 1).await;
    c.call("turn.cancel", json!({"node_id": a1})).await;
    c.finished(a1).await;
    let branch = json!({"project_id": 1, "parent_id": a1});
    let branch = c.call("branch.create", branch).await["id"]
        .as_i64()
        .unwrap();
    let reply = calls(&mut c, branch, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(1)).await;
    let id = mcp.spawn(&task).await.unwrap();
    works(&mut c, id).await;
    c.call("node.delete", json!({"node_id": branch})).await;
    no_cli_left(&env).await;
    c.call("node.restore", json!({"node_id": branch})).await;
    let nodes = at_rest(&mut c).await;
    let reply = nodes.iter().find(|n| n.id == reply).expect("it is back");
    assert_eq!(reply.content.end, Some(EndReason::Cancelled));
    let agents = agents(&mut c, branch).await;
    assert_eq!(agents[0].status, AgentStatus::Stopped);
}

#[tokio::test]
async fn undo_redo_stop_and_send_in_quick_turns() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, a1, branch) = chat_and_branch(&env, &mut c).await;
    let main = reply_of(c.start(a1, "two").await.unwrap());
    let mut last = reply_of(c.start(branch, "instead").await.unwrap());
    for n in 0..10 {
        c.call("node.delete", json!({"node_id": branch})).await;
        c.call("node.restore", json!({"node_id": branch})).await;
        c.call("turn.cancel", json!({"node_id": last})).await;
        // The turn before may still be ending: then the send is refused, and nothing is left of it.
        let count = c.nodes(1).await.len();
        match c.start(last, "again").await {
            Ok(sent) => last = reply_of(sent),
            Err((code, _)) => {
                assert_eq!(code, "busy", "round {n}");
                assert_eq!(c.nodes(1).await.len(), count);
            }
        }
    }
    c.call("turn.cancel", json!({"node_id": last})).await;
    c.call("turn.cancel", json!({"node_id": main})).await;
    c.finished(main).await;
    while c.start(last, "at last").await.is_err() {
        c.wait_event(|e| matches!(e, Event::Error { .. })).await;
    }
    c.call("turn.cancel", json!({})).await;
}
