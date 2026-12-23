//! Persistent sessions (ADR 0009): live `claude` processes, reuse, idle limits; and the slash
//! commands a process reports.

use crate::harness::{
    Client, Env, command_gone, give_command, last_stdin, setting, sid_of, spawns, wire_code,
};
use clerse_protocol::{EndReason, ErrorCode, Event, Node, NodeStatus, PermissionOutcome};
use serde_json::{Value, json};
use std::time::Duration;

#[tokio::test]
async fn continuing_from_the_tip_writes_to_the_live_process_without_a_spawn() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let a2 = c.turn(a1, "two").await;
    let a3 = c.turn(a2, "three").await;
    assert_eq!(spawns(&env), 1, "log:\n{}", env.log());
    let user_lines = env
        .log()
        .lines()
        .filter(|l| l.starts_with("stdin ") && l.contains(r#""type":"user""#))
        .count();
    assert_eq!(user_lines, 3);
    // One session holds all three nodes.
    let nodes = c.nodes(pid).await;
    assert_eq!(sid_of(&nodes, a1), sid_of(&nodes, a3));
    assert_eq!(sid_of(&nodes, a2), sid_of(&nodes, a3));
}

#[tokio::test]
async fn a_fork_from_an_older_node_respawns_cut_at_that_nodes_message() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    c.turn(a1, "two").await; // the live process now holds turn 2 as well
    let a3 = c.turn(a1, "fork").await; // not the tip: a fork
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
    let nodes = c.nodes(pid).await;
    let sid = sid_of(&nodes, a1);
    // Cut at turn 1's message, not turn 2's: the fork must not see "two".
    let argv = env.argv(1);
    let (argv, _) = argv.split_once(" --settings ").expect("what it holds");
    assert!(
        argv.ends_with(&format!(
            "--resume {sid} --resume-session-at u-{sid}-1 --fork-session"
        )),
        "{argv}"
    );
    assert_ne!(sid_of(&nodes, a3), sid);
}

#[tokio::test]
async fn a_different_model_effort_or_mode_spawns_instead_of_reusing() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let (_, a2) = c.turn_with(a1, "two", json!({"model": "opus"})).await;
    assert_eq!(spawns(&env), 2, "model change: {}", env.log());
    assert!(env.argv(1).contains("--model opus"));
    let (_, a3) = c.turn_with(a2, "three", json!({"model": "opus"})).await;
    assert_eq!(spawns(&env), 2, "same model reuses: {}", env.log());
    let (_, a4) = c
        .turn_with(a3, "four", json!({"model": "opus", "effort": "low"}))
        .await;
    assert_eq!(spawns(&env), 3, "effort change: {}", env.log());
    c.call("chat.set_mode", json!({"node_id": a4, "mode": "bypass"}))
        .await;
    c.turn_with(a4, "five", json!({"model": "opus", "effort": "low"}))
        .await;
    assert_eq!(spawns(&env), 4, "mode change: {}", env.log());
}

#[tokio::test]
async fn an_idle_process_is_killed_after_the_idle_timeout() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_idle_secs", json!(1)).await;
    let a1 = c.turn(root, "one").await;
    let first = fake_pids(&env)[0];
    let killed = async {
        while !is_dead(first) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let killed = tokio::time::timeout(Duration::from_secs(10), killed).await;
    killed.expect("the idle process is killed");
    c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
    assert!(env.argv(1).contains("--resume "));
}

#[tokio::test]
async fn the_process_of_a_deleted_branch_ends_and_after_an_undo_the_next_message_resumes() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let (branch, of_branch) = c.turn_with(a1, "two", json!({"model": "opus"})).await;
    c.call("node.delete", json!({"node_id": branch})).await;
    let [chats, branchs] = fake_pids(&env)[..] else {
        panic!("log:\n{}", env.log())
    };
    let ended = async {
        while !is_dead(branchs) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let ended = tokio::time::timeout(Duration::from_secs(10), ended).await;
    ended.expect("the process of the branch ends");
    assert!(!is_dead(chats));

    c.call("node.restore", json!({"node_id": branch})).await;
    let sid = sid_of(&c.nodes(pid).await, of_branch);
    c.turn_with(of_branch, "three", json!({"model": "opus"}))
        .await;
    assert_eq!(spawns(&env), 3, "log:\n{}", env.log());
    let argv = env.argv(2);
    assert!(argv.contains(&format!("--resume {sid} ")), "{argv}");
}

#[tokio::test]
async fn the_live_settings_are_checked() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    for (key, bad) in [
        ("live_memory_mb", json!(1_048_577)),
        ("live_memory_mb", json!("3")),
        ("live_idle_secs", json!(0)),
        ("live_idle_secs", json!(86_401)),
        ("max_agents", json!(4)),
        ("max_agents", json!(-1)),
    ] {
        let e = c
            .try_call(
                "settings.set",
                json!({"scope": "global", "key": key, "value": bad}),
            )
            .await;
        assert_eq!(e.unwrap_err().0, "bad_request", "{key} {bad}");
    }
    setting(&mut c, "live_memory_mb", json!(0)).await;
    setting(&mut c, "live_idle_secs", Value::Null).await;
    setting(&mut c, "max_agents", json!(0)).await;
}

#[tokio::test]
async fn a_budget_of_nothing_kills_the_idle_processes_at_once() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    tokio::time::sleep(Duration::from_millis(500)).await; // parked (after the context answer)
    setting(&mut c, "live_memory_mb", json!(0)).await;
    c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 2, "the parked one was killed: {}", env.log());
}

/// With what the system says is used.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_idle_process_that_uses_more_than_the_budget_ends() {
    let env = Env::new("allow").await;
    let ready = env.cli_holds_memory();
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "one").await;
    let process = fake_pids(&env)[0];
    let within = Duration::from_secs(10);
    let wait = async |what: &dyn Fn() -> bool| {
        while !what() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    (tokio::time::timeout(within, wait(&|| ready.exists())).await).expect("it holds its memory");
    tokio::time::sleep(Duration::from_millis(500)).await; // parked, and looked at
    assert!(!is_dead(process), "4 GB are enough");
    setting(&mut c, "live_memory_mb", json!(2)).await;
    (tokio::time::timeout(within, wait(&|| is_dead(process))).await).expect("it ends");
}

#[tokio::test]
async fn without_a_budget_nothing_is_kept_and_every_turn_forks() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
}

/// `cargo test -p clerse-daemon --test daemon measure_turn_overhead -- --ignored --nocapture`
/// Fake-claude timing only: wall time of 6 chained turns when every turn spawns (no budget) and when
/// they continue one live process. The fake replays instantly, so the difference is the daemon's
/// plus the process's spawn cost; the real CLI's spawn and resume cost is on top.
#[tokio::test]
#[ignore]
async fn measure_turn_overhead() {
    for (label, mb) in [("spawn every turn", 0), ("continue live process", 4096)] {
        let env = Env::new("allow").await;
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        setting(&mut c, "live_memory_mb", json!(mb)).await;
        let mut at = root;
        let t = std::time::Instant::now();
        for i in 0..6 {
            at = c.turn(at, &format!("turn {i}")).await;
        }
        eprintln!(
            "{label}: {:?} per turn, {} spawns",
            t.elapsed() / 6,
            spawns(&env)
        );
    }
}

#[tokio::test]
async fn a_turn_the_cli_starts_before_it_is_parked_leaves_the_finished_node_alone() {
    // Between a turn's result and its context answer the daemon still reads. What the CLI does
    // there by itself, here a whole turn that asks to write a file, belongs to no node: it is
    // interrupted, and its process goes on.
    let woken = format!(
        "{}/../../dev/fixtures/claude/deny.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    let env = Env::with_aside(
        "allow",
        "aside_A",
        &format!("FAKE_CLAUDE_CONTEXT=silent FAKE_CLAUDE_IDLE_FIXTURE='{woken}'"),
    )
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let node = |nodes: Vec<Node>| nodes.into_iter().find(|n| n.id == a1).unwrap();
    let before = node(c.nodes(pid).await);
    assert_eq!(before.status, NodeStatus::Done);
    let interrupted = tokio::time::timeout(Duration::from_secs(10), async {
        while !env.log().contains(r#""subtype":"interrupt""#) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    interrupted.await.expect("the CLI's turn is interrupted");

    let mut after = node(c.nodes(pid).await);
    after.content.cost_usd = before.content.cost_usd; // the CLI's turn is on the bill
    assert_eq!(
        serde_json::to_value(&after).unwrap(),
        serde_json::to_value(&before).unwrap()
    );
    let inbox = c.call("inbox.list", json!({})).await;
    assert_eq!(inbox["pending"], json!([]), "no card for nobody's ask");
    c.turn(a1, "second").await;
    assert_eq!(spawns(&env), 1, "the process goes on: {}", env.log());
}

/// Pids of the fake `claude` processes this env started, in order.
pub fn fake_pids(env: &Env) -> Vec<u32> {
    env.log()
        .lines()
        .filter_map(|l| l.strip_prefix("pid ")?.parse().ok())
        .collect()
}

/// The process is gone (or a zombie waiting to be reaped).
fn is_dead(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |s| s.contains(") Z "))
}

#[tokio::test]
async fn a_parked_process_that_died_is_replaced_by_a_fork_at_the_saved_cut() {
    // The pool entry is stale (the CLI crashed or was killed while idle).
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    tokio::time::sleep(Duration::from_millis(500)).await; // parked
    let victim = fake_pids(&env)[0];
    // SIGKILL by pid (the daemon only ever kills its own process groups).
    let st = std::process::Command::new("kill")
        .args(["-9", &victim.to_string()])
        .status()
        .unwrap();
    assert!(st.success());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let a2 = c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 2, "{}", env.log());
    assert!(
        env.argv(1).contains("--resume-session-at"),
        "{}",
        env.argv(1)
    );
    let n = c.nodes(pid).await.into_iter().find(|n| n.id == a2).unwrap();
    assert_eq!(n.status, NodeStatus::Done, "{n:?}");
}

#[tokio::test]
async fn a_continued_process_still_asks_through_the_permission_bridge() {
    // The second turn runs in the parked process; its tool request reaches the user,
    // is tied to the second node, and the answer lands on that node's tool.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c
        .call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let a1 = first["assistant_node"]["id"].as_i64().unwrap();
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a1))
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await; // parked
    let second = c
        .call("turn.send", json!({"node_id": a1, "prompt": "again"}))
        .await;
    let a2 = second["assistant_node"]["id"].as_i64().unwrap();
    let req2 = c.control_request().await;
    assert_eq!(req2.node_id, a2, "asked for the second turn's node");
    assert_ne!(req2.request_id, req.request_id);
    c.call(
        "permission.respond",
        json!({"request_id": req2.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2))
        .await;
    assert_eq!(spawns(&env), 1, "continued, not respawned: {}", env.log());
    let nodes = c.nodes(pid).await;
    let n = nodes.iter().find(|n| n.id == a2).unwrap();
    let outcome = n.content.tools[0].permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Denied);
}

/// The node of the turn `id`, once a Stop has ended it.
async fn stopped(c: &mut Client, pid: i64, id: i64) -> Node {
    c.call("turn.cancel", json!({"node_id": id})).await;
    let ev = c.finished(id).await;
    let cancelled = Some(EndReason::Cancelled);
    assert!(
        matches!(&ev, Event::Error { reason, .. } if *reason == cancelled),
        "{ev:?}"
    );
    let node = c.nodes(pid).await.into_iter().find(|n| n.id == id).unwrap();
    assert_eq!(node.status, NodeStatus::Error);
    assert_eq!(node.content.end, cancelled);
    node
}

#[tokio::test]
async fn a_stop_is_the_clis_own_interrupt() {
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='50'").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c.start(root, "one").await.unwrap();
    let id = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::ToolUse { .. })).await;
    let node = stopped(&mut c, pid, id).await;
    assert_eq!(
        node.content.cost_usd,
        Some(0.0031),
        "a stopped turn says what it cost"
    );
    assert_eq!(node.content.tools.len(), 1);
    let log = env.log();
    assert_eq!(log.matches(r#""subtype":"interrupt""#).count(), 1, "{log}");

    // Its process is kept, and knows what it wrote: the next message goes there as it is.
    c.turn(id, "go on").await;
    assert_eq!(spawns(&env), 1, "{}", env.log());
    let sent = last_stdin(&env);
    assert!(sent.contains("go on") && !sent.contains("one"), "{sent}");
}

#[tokio::test]
async fn a_cli_that_ignores_the_interrupt_is_killed() {
    let extra = "FAKE_CLAUDE_DEAF=1 FAKE_CLAUDE_DELAY_MS='400'";
    let env = Env::with_aside("allow", "aside_A", extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c.start(root, "one").await.unwrap();
    let id = started["assistant_node"]["id"].as_i64().unwrap();
    while c
        .nodes(pid)
        .await
        .last()
        .unwrap()
        .claude_session_id
        .is_none()
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let node = stopped(&mut c, pid, id).await;
    assert_eq!(node.content.cost_usd, None, "nobody said what it cost");
    assert!(env.log().contains(r#""subtype":"interrupt""#));
    assert!(is_dead(fake_pids(&env)[0]), "before the turn is over");
}

/// The CLI takes an open permission request back when it is interrupted (`interrupt_ask`): it gets no
/// answer, also not from a user who is late, and goes on in the same process.
#[tokio::test]
async fn a_stop_with_an_open_request_gives_no_answer_and_keeps_the_process() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c.start(root, "write").await.unwrap();
    let id = started["assistant_node"]["id"].as_i64().unwrap();
    let ask = c.control_request().await;
    let node = stopped(&mut c, pid, id).await;
    let outcome = node.content.tools[0].permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Cancelled);
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    assert!(c.try_call("permission.respond", yes).await.is_err());
    let log = env.log();
    assert_eq!(log.matches(r#""subtype":"interrupt""#).count(), 1, "{log}");
    assert!(!log.contains(r#""behavior""#), "{log}");

    c.start(id, "go on").await.unwrap();
    c.control_request().await;
    assert_eq!(spawns(&env), 1, "{}", env.log());
}

/// `claude` runs its commands in sessions of their own: no signal to its group reaches them.
#[tokio::test]
async fn a_process_that_is_killed_takes_its_commands_along() {
    for when in ["no reaction to Stop", "evicted", "idle", "shutdown"] {
        let deaf = when == "no reaction to Stop";
        let extra = match deaf {
            true => "FAKE_CLAUDE_DEAF=1 FAKE_CLAUDE_DELAY_MS=400",
            false => "",
        };
        let mut env = Env::with_aside("allow", "aside_A", extra).await;
        let cli = env.dir.path().join("claude.sh");
        give_command(&cli);
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        if deaf {
            let started = c.start(root, "one").await.unwrap();
            c.wait_event(|e| matches!(e, Event::ToolUse { .. })).await;
            let id = &started["assistant_node"]["id"];
            c.call("turn.cancel", json!({"node_id": id})).await;
        } else {
            if when == "idle" {
                setting(&mut c, "live_idle_secs", json!(1)).await;
            }
            c.turn(root, "one").await;
        }
        match when {
            "evicted" => setting(&mut c, "live_memory_mb", json!(0)).await,
            "shutdown" => env.daemon.take().unwrap().shutdown().await,
            _ => {}
        }
        command_gone(&cli, when).await;
    }
}

#[tokio::test]
async fn shutdown_kills_a_parked_process() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "one").await;
    tokio::time::sleep(Duration::from_millis(500)).await; // parked
    let victim = fake_pids(&env)[0];
    assert!(!is_dead(victim));
    env.daemon.take().unwrap().shutdown().await;
    for _ in 0..50 {
        if is_dead(victim) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("pid {victim} survived the shutdown");
}

/// C20a: `chat.commands` returns `[]` before a process runs, populates from `init` and
/// `commands_changed` with `chat_commands_updated` events, resolves any node in the chat to its
/// root, and survives client reconnect and daemon restart.
#[tokio::test]
async fn chat_commands_are_captured_from_init_and_survive_reconnect_and_restart() {
    let mut env = Env::new("subagent").await;
    let mut c = env.client().await;
    let (_pid, root) = c.setup(&env.proj()).await;

    // Unknown node is not_found.
    let missing = c.try_call("chat.commands", json!({"node_id": 99999})).await;
    assert_eq!(missing.unwrap_err().0, wire_code(ErrorCode::NotFound));

    // Before any process has run for this chat, return an empty list.
    let before: Vec<clerse_protocol::SlashCommand> =
        serde_json::from_value(c.call("chat.commands", json!({"node_id": root})).await).unwrap();
    assert!(before.is_empty());

    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let asst_id = started["assistant_node"]["id"].as_i64().unwrap();

    // `init` emits `chat_commands_updated` for the chat root, then `commands_changed` enriches it.
    let mut saw_updated = Vec::new();
    loop {
        let ev = c
            .wait_event(|e| matches!(e, Event::ChatCommandsUpdated { .. } | Event::Result { .. }))
            .await;
        match ev {
            Event::ChatCommandsUpdated {
                node_id,
                account_id,
                commands,
            } => {
                assert_eq!((node_id, account_id), (root, 1));
                saw_updated.push(commands);
            }
            Event::Result { .. } => break,
            _ => unreachable!(),
        }
    }
    assert!(
        !saw_updated.is_empty(),
        "expected at least one chat_commands_updated event"
    );

    // Querying by either the chat root or the assistant node returns the enriched list.
    let cmds: Vec<clerse_protocol::SlashCommand> =
        serde_json::from_value(c.call("chat.commands", json!({"node_id": asst_id})).await).unwrap();
    assert_eq!(cmds, *saw_updated.last().unwrap());
    let compact = cmds.iter().find(|c| c.name == "compact").expect("compact");
    assert!(!compact.is_skill);
    assert!(!compact.terminal_only);
    assert!(compact.description.is_some());
    assert!(compact.argument_hint.is_some());
    let verify = cmds.iter().find(|c| c.name == "verify").expect("verify");
    assert!(verify.is_skill);
    assert_eq!(
        verify.description.as_deref(),
        Some("Try your change and report if it works")
    );
    let doctor = cmds.iter().find(|c| c.name == "doctor").expect("doctor");
    assert!(doctor.terminal_only);

    // Survives client reconnect and daemon restart.
    drop(c);
    let mut c2 = env.client().await;
    let reconnected: Vec<clerse_protocol::SlashCommand> =
        serde_json::from_value(c2.call("chat.commands", json!({"node_id": root})).await).unwrap();
    assert_eq!(reconnected, cmds);
    drop(c2);

    env.restart().await;
    let mut c3 = env.client().await;
    let restarted: Vec<clerse_protocol::SlashCommand> =
        serde_json::from_value(c3.call("chat.commands", json!({"node_id": root})).await).unwrap();
    assert_eq!(restarted, cmds);
}
