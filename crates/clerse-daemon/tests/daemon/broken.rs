//! A CLI that breaks: one line of its turn comes damaged, or the process dies there
//! (`src/bin/fake/damage.rs`). Tried at every line of a turn that asks for permission. However it
//! breaks: the turn ends, or a Stop ends it; an end that is an error says why; no request is left
//! open; and the next message in the same chat gets its answer.

use crate::codex_chats::{
    ASKS_AND_IS_DENIED, SAYS_PINEAPPLE, START, STARTS_A_THREAD, codex_bin, script,
};
use crate::harness::*;
use clerse_protocol::{EndReason, Event, Node, NodeStatus, ServerMsg};
use serde_json::json;
use std::time::Duration;

/// How long the user looks at a turn that will not go on before they stop it.
const PATIENCE: Duration = Duration::from_millis(300);

struct Broken {
    env: Env,
    c: Client,
    project: i64,
    /// Codex's; Claude's without.
    account: Option<i64>,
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
            // After an end that cannot be read the chat goes on in a new thread.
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

    async fn over(mut self) {
        self.env.daemon.take().unwrap().shutdown().await;
    }

    /// Sends a message after `node` and denies what is asked until the reply ends. `silent`: it will
    /// not end by itself, so it is stopped once nothing comes any more.
    async fn turn(&mut self, node: i64, silent: bool) -> Node {
        let mut send = json!({ "node_id": node, "prompt": "go" });
        if let Some(account) = self.account {
            send["account_id"] = account.into();
        }
        let started = self.c.call("turn.send", send).await;
        let id = started["assistant_node"]["id"].as_i64().unwrap();
        let mut stops = silent;
        loop {
            let event = match self.c.events.pop_front() {
                Some(event) => event,
                None => {
                    let read = self.c.read();
                    let read = if stops {
                        tokio::time::timeout(PATIENCE, read).await
                    } else {
                        Ok(read.await)
                    };
                    match read {
                        Ok(ServerMsg::Event(event)) => *event,
                        Ok(ServerMsg::Response(r)) => panic!("{r:?}"),
                        Err(_) => {
                            stops = false;
                            self.c.call("turn.cancel", json!({ "node_id": id })).await;
                            continue;
                        }
                    }
                }
            };
            match event {
                Event::ControlRequest(asked) => {
                    let no = json!({ "request_id": asked.request_id, "decision": "deny" });
                    // Not found: its turn has just ended.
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

    /// A chat whose first turn breaks at line `at`; that turn. `silent`: only a Stop ends it.
    async fn breaks(&mut self, how: &str, at: usize, silent: bool) -> Node {
        let case = format!("{how} at {at}");
        std::eprintln!("-- {case}");
        // The processes of the case before are gone, so a new one breaks. Codex's stays while a command
        // is thought to run: also one whose end was lost, until its list or a Stop says otherwise.
        let shells = self.c.call("shell.running", json!({})).await;
        for shell in shells.as_array().unwrap() {
            let stop = json!({ "shell_id": shell["id"] });
            self.c.call("shell.stop", stop).await;
        }
        setting(&mut self.c, "max_live_processes", json!(0)).await;
        no_children().await;
        setting(&mut self.c, "max_live_processes", json!(3)).await;
        let root = self.c.new_chat(self.project).await;
        let file = self.env.dir.path().join("break");
        std::fs::write(&file, format!("{at} {how}")).unwrap();
        let reply = self.turn(root, silent).await;
        assert!(!file.exists(), "{case}: nothing broke");
        let c = &reply.content;
        assert_ne!(reply.status, NodeStatus::Streaming, "{case}");
        let failed = reply.status == NodeStatus::Error;
        assert_eq!(c.error.is_some(), failed, "{case}");
        assert!(c.error.as_deref() != Some(""), "{case}: no reason");
        assert_eq!(silent, c.end == Some(EndReason::Cancelled), "{case}: {c:?}");
        let open = self.c.call("inbox.list", json!({ "since": 0 })).await;
        assert_eq!(open["pending"], json!([]), "{case}");

        let next = self.turn(reply.id, false).await;
        let c = &next.content;
        assert_eq!(next.status, NodeStatus::Done, "{case}, next: {c:?}");
        assert!(!c.text.is_empty(), "{case}, next");
        reply
    }

    /// Breaks a turn in one way at each of `lines`; `silent`: those at which only a Stop ends it.
    async fn at_each(
        &mut self,
        how: &str,
        lines: impl IntoIterator<Item = usize>,
        silent: &[usize],
    ) {
        for at in lines {
            self.breaks(how, at, silent.contains(&at)).await;
        }
    }

    /// The CLI dies at each of `lines`. The user reads how, and what it said last.
    async fn dies(&mut self, name: &str, lines: &[usize]) {
        for (how, says) in [
            ("dies", "(exit status: 3)"),
            ("quiet", "(exit status: 3)"),
            ("leaves", "(exit status: 0)"),
            ("killed", "SIGKILL"),
        ] {
            for &at in lines {
                let c = self.breaks(how, at, false).await.content;
                let why = c.error.unwrap();
                let case = format!("{how} at {at}: {why}");
                assert_eq!(c.end, Some(EndReason::Crashed), "{case}");
                assert!(why.starts_with(name) && why.contains(says), "{case}");
                assert_eq!(why.contains("out of memory"), how == "dies", "{case}");
                assert!(!why.ends_with(": "), "{case}");
            }
        }
    }
}

/// The lines of Claude's turn (`deny.ndjson`): the ask, and the end.
const LINES: usize = 44;
const ASK: usize = 33;
const END: usize = LINES - 1;
/// Where the rarer kinds of damage are tried: around the ask, around the end, and between.
const SOME: [usize; 9] = [0, 1, 6, 20, ASK - 1, ASK, ASK + 1, END - 1, END];
/// The same for Codex, with the replies that open its thread before the turn.
const CODEX_ASK: usize = 13;
const CODEX_END: usize = 27;
/// What a thread is not used without: four replies, and what rights it has.
const CODEX_OPENS: [usize; 5] = [0, 1, 2, 3, 4];
const CODEX_SOME: [usize; 9] = [0, 2, 4, 9, 12, CODEX_ASK, 14, 26, CODEX_END];

#[tokio::test]
async fn a_damaged_line_of_claude_does_not_hold_the_turn() {
    let mut cli = Broken::claude().await;
    cli.at_each("bytes", 0..LINES, &[]).await;
    cli.at_each("twice", SOME, &[]).await;
    // The id of the ask is in its first half: Claude is told no.
    cli.at_each("cut", 0..LINES, &[]).await;
}

/// What does not come at all, or never as a line, nobody can know of. Nor can Claude hear an answer
/// to an ask whose id is of another kind.
#[tokio::test]
async fn a_lost_line_of_claude_costs_no_more_than_the_line() {
    let mut cli = Broken::claude().await;
    cli.at_each("drop", 0..LINES, &[ASK, END]).await;
    cli.at_each("glue", SOME, &[ASK, END]).await;
    cli.at_each("swap", SOME, &[ASK, END]).await;
    cli.at_each("type", SOME, &[ASK]).await;
}

#[tokio::test]
async fn a_huge_line_of_a_cli_is_skipped() {
    let mut cli = Broken::claude().await;
    cli.at_each("long", [0, 6, ASK, END], &[]).await;
    cli.over().await;
    let mut cli = Broken::codex().await;
    cli.at_each("long", [4, 6, CODEX_ASK, CODEX_END], &[4])
        .await;
}

#[tokio::test]
async fn claude_may_die_at_any_point() {
    let mut cli = Broken::claude().await;
    cli.dies("claude", &SOME).await;
}

#[tokio::test]
async fn codex_may_die_at_any_point() {
    let mut cli = Broken::codex().await;
    cli.dies("Codex", &CODEX_SOME).await;
}

#[tokio::test]
async fn a_cli_that_dies_with_its_output_held_open_has_died() {
    let mut cli = Broken::claude().await;
    cli.at_each("orphan", [0, 12, ASK, END], &[]).await;
    cli.over().await;
    let mut cli = Broken::codex().await;
    cli.at_each("orphan", [CODEX_ASK], &[]).await;
}

/// It neither says nor reads anything from there on.
#[tokio::test]
async fn a_cli_that_goes_silent_is_stopped() {
    let mut cli = Broken::claude().await;
    let lines = [0, 12, ASK, END];
    cli.at_each("mute", lines, &lines).await;
    cli.over().await;
    let mut cli = Broken::codex().await;
    let lines = [0, 1, 4, CODEX_ASK, CODEX_END];
    cli.at_each("mute", lines, &lines).await;
}

#[tokio::test]
async fn a_damaged_line_of_codex_does_not_hold_the_turn() {
    let mut cli = Broken::codex().await;
    cli.at_each("bytes", 0..=CODEX_END, &[]).await;
    cli.at_each("twice", 0..=CODEX_END, &[]).await;
    // Nothing is sent before Codex has said what the thread may do.
    cli.at_each("cut", 0..=CODEX_END, &[4]).await;
    // An end that does not say of which thread is nobody's.
    cli.at_each("type", 0..=CODEX_END, &[4, CODEX_END]).await;
}

#[tokio::test]
async fn a_lost_line_of_codex_costs_no_more_than_the_line() {
    let mut cli = Broken::codex().await;
    let needed = [&CODEX_OPENS[..], &[CODEX_ASK, CODEX_END]].concat();
    cli.at_each("drop", 0..=CODEX_END, &needed).await;
    // The reply about the rights may come after the rights.
    let needed = [0, 1, 2, 4, CODEX_ASK];
    cli.at_each("swap", 0..CODEX_END, &needed).await;
    // Half a line is none before the next one comes.
    let needed = [0, 1, 2, 4, CODEX_ASK, CODEX_END];
    cli.at_each("glue", 0..=CODEX_END, &needed).await;
}
