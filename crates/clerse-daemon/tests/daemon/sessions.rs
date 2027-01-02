use crate::harness::{
    Client, Env, PNG_B64, assistant_text_line, command_gone, give_command, init_line, last_stdin,
    result_line, setting, sid_of, spawns, tool_use_line, wire_code,
};
use crate::messages::{inbox, reply_to, sent_as};
use crate::once::{Asked, ID, is_again};
use crate::repos::{blank, folders, last_start, made, named, note_folders};
use crate::{agy_chats, codex_chats, shells, spawned};
use clerse_protocol::{
    Author, EndReason, ErrorCode, Event, Node, NodeStatus, PermissionOutcome, SessionNote,
};
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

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
    c.turn(a1, "two").await;
    let a3 = c.turn(a1, "fork").await;
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
    let nodes = c.nodes(pid).await;
    let sid = sid_of(&nodes, a1);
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
    until(
        Duration::from_secs(10),
        "the idle process is killed",
        || is_dead(first),
    )
    .await;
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
    let draft = json!({"project_id": pid, "parent_id": a1});
    let draft = c.call("branch.create", draft).await["id"].as_i64().unwrap();
    let (branch, of_branch) = c.turn_with(draft, "two", json!({"model": "opus"})).await;
    c.call("node.delete", json!({"node_id": branch})).await;
    let [chats, branchs] = fake_pids(&env)[..] else {
        panic!("log:\n{}", env.log())
    };
    until(
        Duration::from_secs(10),
        "the process of the branch ends",
        || is_dead(branchs),
    )
    .await;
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
async fn archiving_a_chat_ends_its_idle_processes_and_after_a_restore_it_goes_on() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let branch = c
        .call(
            "branch.create",
            json!({"project_id": pid, "message_id": root}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    c.turn(branch, "one, another way").await;
    let other = c.call("branch.create", json!({"project_id": pid})).await["id"]
        .as_i64()
        .unwrap();
    c.turn(other, "elsewhere").await;
    c.parked().await;
    let [chats, branchs, others] = fake_pids(&env)[..] else {
        panic!("log:\n{}", env.log())
    };

    c.call("chat.update", archive(root, "archived")).await;
    until(
        Duration::from_secs(10),
        "the processes of the archived chat end",
        || is_dead(chats) && is_dead(branchs),
    )
    .await;
    assert!(!is_dead(others));

    c.call("chat.update", archive(root, "active")).await;
    let sid = sid_of(&c.nodes(pid).await, a1);
    c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 4, "log:\n{}", env.log());
    let argv = env.argv(3);
    assert!(argv.contains(&format!("--resume {sid} ")), "{argv}");
}

#[tokio::test]
async fn a_reply_of_an_archived_chat_runs_to_its_end_and_then_its_process_ends() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    let ask = c.control_request().await;
    let process = fake_pids(&env)[0];

    c.call("chat.update", archive(root, "archived")).await;
    assert!(!is_dead(process), "its reply still runs");
    c.call(
        "permission.respond",
        json!({"request_id": ask.request_id, "decision": "deny"}),
    )
    .await;
    let end = c.finished(reply).await;
    assert!(matches!(end, Event::Result { .. }), "{end:?}");
    until(Duration::from_secs(10), "its process ends", || {
        is_dead(process)
    })
    .await;
}

#[tokio::test]
async fn archiving_a_workspace_ends_its_idle_processes_and_a_message_there_goes_on() {
    for (method, wrap) in [("project.update", false), ("project.update_many", true)] {
        let env = Env::new("allow").await;
        let mut c = env.client().await;
        let (pid, root) = c.setup(&env.proj()).await;
        let a1 = c.turn(root, "one").await;
        let dir = env.dir.path().join("other");
        std::fs::create_dir(&dir).unwrap();
        let (_, elsewhere) = c.setup(&dir).await;
        c.turn(elsewhere, "elsewhere").await;
        c.parked().await;
        let [here, there] = fake_pids(&env)[..] else {
            panic!("log:\n{}", env.log())
        };

        let change = json!({"project_id": pid, "state": "archived"});
        let change = if wrap {
            json!({"updates": [change]})
        } else {
            change
        };
        c.call(method, change).await;
        until(
            Duration::from_secs(10),
            "the process of the archived workspace ends",
            || is_dead(here),
        )
        .await;
        assert!(!is_dead(there), "{method}");

        c.call("events.subscribe", json!({"project_id": pid})).await;
        let sid = sid_of(&c.nodes(pid).await, a1);
        c.turn(a1, "two").await;
        c.parked().await;
        let argv = env.argv(2);
        assert!(argv.contains(&format!("--resume {sid} ")), "{argv}");
        let restored = *fake_pids(&env).last().unwrap();
        assert!(
            !is_dead(restored),
            "{method}: a message restores the workspace"
        );
    }
}

fn archive(node_id: i64, state: &str) -> Value {
    json!({"node_id": node_id, "by": "owner", "state": state})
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
        ("max_agents", json!(31)),
        ("max_agents", json!(-1)),
        ("max_agents_per_chat", json!(11)),
        ("max_agents_per_chat", json!(-1)),
        ("figures", json!("no")),
        ("agents_may_start", json!("no")),
        ("agents_may_write", json!(1)),
        ("agents_may_open", json!("yes")),
        ("agents_may_branch", json!([])),
        ("agents_may_list", json!("on")),
        ("agents_may_read", json!(0)),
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
    for (key, most) in [("max_agents", 30), ("max_agents_per_chat", 10)] {
        for good in [json!(0), json!(most), Value::Null] {
            setting(&mut c, key, good).await;
        }
    }
    setting(&mut c, "agents_may_start", json!(false)).await;
}

#[tokio::test]
async fn a_budget_of_nothing_kills_the_idle_processes_at_once() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    c.parked().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 2, "the parked one was killed: {}", env.log());
}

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
    until(within, "it holds its memory", || ready.exists()).await;
    c.parked().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!is_dead(process), "4 GB are enough");
    setting(&mut c, "live_memory_mb", json!(2)).await;
    until(within, "it ends", || is_dead(process)).await;
}

#[tokio::test]
async fn without_a_budget_nothing_is_kept_and_every_turn_forks() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
    goes_on_in(&env.argv(1), &sid_of(&c.nodes(pid).await, a1));
    c.turn(a1, "another way").await;
    assert_eq!(spawns(&env), 3, "log:\n{}", env.log());
    assert!(env.argv(2).contains("--fork-session"), "{}", env.argv(2));
}

pub(crate) fn goes_on_in(argv: &str, session: &str) {
    assert!(argv.contains(&format!("--resume {session} ")), "{argv}");
    for of_a_copy in ["--fork-session", "--resume-session-at"] {
        assert!(!argv.contains(of_a_copy), "{argv}");
    }
}

#[tokio::test]
async fn three_messages_each_with_a_new_process_are_one_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    let a2 = c.turn(a1, "two").await;
    let a3 = c.turn(a2, "three").await;
    assert_eq!(spawns(&env), 3, "log:\n{}", env.log());
    let nodes = c.nodes(pid).await;
    let session = sid_of(&nodes, a1);
    for n in [1, 2] {
        goes_on_in(&env.argv(n), &session);
    }
    assert_eq!([a2, a3].map(|a| sid_of(&nodes, a)), [&*session, &*session]);
}

#[tokio::test]
async fn the_second_message_of_a_branch_goes_on_in_the_branchs_own_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    c.turn(a1, "two").await;
    let b1 = c.turn(a1, "another way").await;
    let copy = env.argv(2);
    assert!(copy.contains("--fork-session"), "{copy}");
    let b2 = c.turn(b1, "and on").await;
    let nodes = c.nodes(pid).await;
    let session = sid_of(&nodes, b1);
    assert_ne!(session, sid_of(&nodes, a1));
    goes_on_in(&env.argv(3), &session);
    assert_eq!(sid_of(&nodes, b2), session);
}

#[tokio::test]
async fn another_model_ends_the_old_process_and_goes_on_in_its_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    c.parked().await;
    let old = fake_pids(&env)[0];
    assert!(!is_dead(old));
    let (cli, early) = (
        env.dir.path().join("claude.sh"),
        env.dir.path().join("early"),
    );
    let looks = format!(
        "#!/bin/sh\ncase \"$*\" in *--resume*) kill -0 {old} 2>/dev/null; echo $? > '{}';; esac\n",
        early.display()
    );
    let script = std::fs::read_to_string(&cli).unwrap();
    std::fs::write(&cli, script.replacen("#!/bin/sh\n", &looks, 1)).unwrap();
    c.turn_with(a1, "two", json!({"model": "opus"})).await;
    assert!(is_dead(old), "log:\n{}", env.log());
    let seen = std::fs::read_to_string(&early).unwrap();
    assert_eq!(seen, "1\n", "the old one is gone when the new one starts");
    goes_on_in(&env.argv(1), &sid_of(&c.nodes(pid).await, a1));
}

#[tokio::test]
async fn after_the_last_message_was_deleted_the_next_one_gets_a_copy_without_it() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let (u2, _) = c.turn_with(a1, "two", json!({})).await;
    let session = sid_of(&c.nodes(pid).await, a1);
    c.call("node.delete", json!({"node_id": u2})).await;
    let a3 = c.turn(a1, "two, better").await;
    let cut = format!("--resume {session} --resume-session-at u-{session}-1 --fork-session");
    assert!(env.argv(1).contains(&cut), "{}", env.argv(1));
    assert_ne!(sid_of(&c.nodes(pid).await, a3), session);
}

#[tokio::test]
async fn after_a_reply_without_a_message_the_next_is_a_copy_that_an_edit_does_not_hold() {
    let env = Env::synthetic(&[init_line(), result_line("done")]).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let (u2, a2) = c.turn_with(a1, "two", json!({})).await;
    let edit = json!({"node_id": u2, "prompt": "two, better"});
    let edited = c.call("turn.resend", edit).await["assistant_node"]["id"].clone();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if edited == *node_id))
        .await;
    let nodes = c.nodes(pid).await;
    let session = sid_of(&nodes, a1);
    assert_ne!(sid_of(&nodes, a2), session);
    for n in [1, 2] {
        let argv = env.argv(n);
        assert!(argv.contains(&format!("--resume {session} ")), "{argv}");
        assert!(argv.contains("--fork-session"), "{argv}");
        assert!(!argv.contains("--resume-session-at"), "no point: {argv}");
    }
}

#[tokio::test]
async fn each_reply_of_a_session_costs_its_own_part_over_three_processes() {
    for says_the_turns_cost in [true, false] {
        let env = Env::new("allow").await;
        let dir = env.dir.path();
        for n in 1..=3 {
            let recorded = format!(
                "{}/../../dev/fixtures/claude/resume_in_place_{n}.ndjson",
                env!("CARGO_MANIFEST_DIR")
            );
            let mut lines = std::fs::read_to_string(recorded).unwrap();
            if !says_the_turns_cost {
                lines = lines.replace("model_usage_since_last_result", "left_out");
            }
            std::fs::write(dir.join(format!("turn_{n}.ndjson")), lines).unwrap();
        }
        let cli = dir.join("claude.sh");
        let script = std::fs::read_to_string(&cli).unwrap();
        let nth = format!(
            "#!/bin/sh\necho >> '{0}/starts'\nexport FAKE_CLAUDE_RESUMED_FIXTURE=\"{0}/turn_$(wc -l < '{0}/starts' | tr -d ' ').ndjson\"\n",
            dir.display()
        );
        let first = format!("FAKE_CLAUDE_FIXTURE='{}/turn_1.ndjson' exec", dir.display());
        let script = script.replacen("#!/bin/sh\n", &nth, 1);
        std::fs::write(&cli, script.replacen("exec", &first, 1)).unwrap();

        let mut c = env.client().await;
        let (pid, root) = c.setup(&env.proj()).await;
        setting(&mut c, "live_memory_mb", json!(0)).await;
        let a1 = c.turn(root, "one").await;
        let a2 = c.turn(a1, "two").await;
        let a3 = c.turn(a2, "three").await;
        let nodes = c.nodes(pid).await;
        let cost = |id| {
            let node = nodes.iter().find(|n| n.id == id).unwrap();
            node.content.cost_usd.expect("a known cost")
        };
        for (reply, part) in [(a1, 0.0044358), (a2, 0.00023807), (a3, 0.00137697)] {
            assert!((cost(reply) - part).abs() < 1e-9, "{}", cost(reply));
        }
        let sessions = [a1, a2, a3].map(|a| sid_of(&nodes, a));
        assert!(sessions.iter().all(|s| *s == sessions[0]), "{sessions:?}");
    }
}

#[tokio::test]
#[ignore = "prints wall times: run it with --nocapture"]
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
    until(
        Duration::from_secs(10),
        "the CLI's turn is interrupted",
        || env.log().contains(r#""subtype":"interrupt""#),
    )
    .await;

    let mut after = node(c.nodes(pid).await);
    after.content.cost_usd = before.content.cost_usd;
    assert_eq!(
        serde_json::to_value(&after).unwrap(),
        serde_json::to_value(&before).unwrap()
    );
    let inbox = c.call("inbox.list", json!({})).await;
    assert_eq!(inbox["pending"], json!([]), "no card for nobody's ask");
    c.turn(a1, "second").await;
    assert_eq!(spawns(&env), 1, "the process goes on: {}", env.log());
}

pub(crate) async fn until(limit: Duration, what: &str, ready: impl Fn() -> bool) {
    tokio::time::timeout(limit, crate::spawned::until(what, ready))
        .await
        .expect(what);
}

pub(crate) fn fake_pids(env: &Env) -> Vec<u32> {
    env.log()
        .lines()
        .filter_map(|l| l.strip_prefix("pid ")?.parse().ok())
        .collect()
}

pub(crate) fn is_dead(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |s| s.contains(") Z "))
}

#[tokio::test]
async fn a_parked_process_that_died_is_replaced_by_a_fork_at_the_saved_cut() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    c.parked().await;
    let victim = fake_pids(&env)[0];
    let st = std::process::Command::new("kill")
        .args(["-9", &victim.to_string()])
        .status()
        .unwrap();
    assert!(st.success());
    let process = std::path::Path::new("/proc").join(victim.to_string());
    until(
        Duration::from_secs(10),
        "the killed process is reaped",
        || !process.exists(),
    )
    .await;
    let a2 = c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 2, "{}", env.log());
    let sid = sid_of(&c.nodes(pid).await, a1);
    goes_on_in(&env.argv(1), &sid);
    c.turn(a1, "another way").await;
    let cut = format!("--resume {sid} --resume-session-at u-{sid}-1 --fork-session");
    assert!(env.argv(2).contains(&cut), "{}", env.argv(2));
    let n = c.nodes(pid).await.into_iter().find(|n| n.id == a2).unwrap();
    assert_eq!(n.status, NodeStatus::Done, "{n:?}");
}

#[tokio::test]
async fn a_continued_process_still_asks_through_the_permission_bridge() {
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
    c.parked().await;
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

async fn held_turn(extra: &str) -> Env {
    let later = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/claude/allow.ndjson"
    );
    let options = format!(
        "{} FAKE_CLAUDE_LATER_FIXTURE='{later}' {extra}",
        crate::spawned::HOLD
    );
    crate::spawned::chat(&[init_line(), tool_use_line("tool")], &options).await
}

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
    let env = held_turn("").await;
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

    c.turn(id, "go on").await;
    assert_eq!(spawns(&env), 1, "{}", env.log());
    let sent = last_stdin(&env);
    assert!(sent.contains("go on") && !sent.contains("one"), "{sent}");
}

#[tokio::test]
async fn a_cli_that_ignores_the_interrupt_is_killed() {
    let env = held_turn("FAKE_CLAUDE_DEAF=1").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c.start(root, "one").await.unwrap();
    let id = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::ToolUse { .. })).await;
    let node = stopped(&mut c, pid, id).await;
    assert_eq!(node.content.cost_usd, None, "nobody said what it cost");
    assert!(env.log().contains(r#""subtype":"interrupt""#));
    assert!(is_dead(fake_pids(&env)[0]), "before the turn is over");
}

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

#[tokio::test]
async fn a_process_that_is_killed_takes_its_commands_along() {
    for when in ["no reaction to Stop", "evicted", "idle", "shutdown"] {
        let deaf = when == "no reaction to Stop";
        let mut env = if deaf {
            held_turn("FAKE_CLAUDE_DEAF=1").await
        } else {
            Env::new("allow").await
        };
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
    c.parked().await;
    let victim = fake_pids(&env)[0];
    assert!(!is_dead(victim));
    env.daemon.take().unwrap().shutdown().await;
    until(
        Duration::from_secs(2),
        &format!("pid {victim} survived the shutdown"),
        || is_dead(victim),
    )
    .await;
}

#[tokio::test]
async fn a_list_stored_without_the_terminals_commands_is_answered_with_them() {
    let env = Env::new("subagent").await;
    let mut c = env.client().await;
    let (_pid, root) = c.setup(&env.proj()).await;
    let old = json!({"scope": format!("chat:{root}"), "key": "slash_commands:1",
        "value": [{"name": "compact"}, {"name": "config"}]});
    c.call("settings.set", old).await;
    let list = c.call("chat.commands", json!({"node_id": root})).await;
    let list: Vec<clerse_protocol::SlashCommand> = serde_json::from_value(list).unwrap();
    assert_eq!(list[0].name, "compact");
    let terminal =
        clerse_protocol::CLAUDE_TERMINAL_ONLY.map(clerse_protocol::SlashCommand::terminal_only);
    assert_eq!(list[1..], terminal);
}

#[tokio::test]
async fn chat_commands_are_captured_from_init_and_survive_reconnect_and_restart() {
    let mut env = Env::new("subagent").await;
    let mut c = env.client().await;
    let (_pid, root) = c.setup(&env.proj()).await;

    let missing = c.try_call("chat.commands", json!({"node_id": 99999})).await;
    assert_eq!(missing.unwrap_err().0, wire_code(ErrorCode::NotFound));

    let before: Vec<clerse_protocol::SlashCommand> =
        serde_json::from_value(c.call("chat.commands", json!({"node_id": root})).await).unwrap();
    let terminal =
        clerse_protocol::CLAUDE_TERMINAL_ONLY.map(clerse_protocol::SlashCommand::terminal_only);
    assert_eq!(
        before, terminal,
        "before any process: what needs Claude's terminal"
    );

    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let asst_id = started["assistant_node"]["id"].as_i64().unwrap();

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

const FIRST: &str = "11111111-1111-4111-8111-111111111111";
const SECOND: &str = "22222222-2222-4222-8222-222222222222";
const THIRD: &str = "33333333-3333-4333-8333-333333333333";
const FOURTH: &str = "44444444-4444-4444-8444-444444444444";
const FIFTH: &str = "55555555-5555-4555-8555-555555555555";

const TEN_O_CLOCK: i64 = 1_798_192_800_000;

fn session_path(projects: &Path, folder: &Path, id: &str) -> PathBuf {
    let folder = folder.canonicalize().unwrap();
    let is_other = |c: char| !c.is_ascii_alphanumeric();
    let dir = projects.join(folder.to_str().unwrap().replace(is_other, "-"));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{id}.jsonl"))
}

pub(crate) fn write_session(projects: &Path, folder: &Path, id: &str, text: &str) {
    std::fs::write(session_path(projects, folder, id), text).unwrap();
}

pub(crate) fn typed(program: &str, minute: u32, text: &str) -> String {
    let at = format!("2026-12-25T10:{minute:02}:00.000Z");
    let message = json!({"role": "user", "content": text});
    let row = json!({"type": "user", "entrypoint": program, "timestamp": at, "message": message});
    format!("{row}\n")
}

fn session(id: &str, account: i64, minute: i64, title: &str) -> Value {
    json!({"session_id": id, "account_id": account, "title": title,
        "last_used": TEN_O_CLOCK + minute * 60_000, "messages": 1})
}

pub(crate) async fn listed(c: &mut Client, pid: i64) -> Value {
    c.ask("session.list", json!({"project_id": pid})).await
}

#[tokio::test]
async fn the_sessions_of_a_folder_are_listed_newest_first_with_title_time_and_number() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let projects = env.dir.path().join("transcripts");
    let reply = json!({"type": "assistant", "timestamp": "2026-12-25T10:07:00.000Z",
        "message": {"role": "assistant", "content": [{"type": "text", "text": "Done."}]}});
    let named = json!({"type": "custom-title", "customTitle": "The parser"});
    let long = format!("{}{reply}\n{named}\n", typed("cli", 1, "Fix it"));
    let image = json!({"type": "user", "timestamp": "2026-12-25T10:03:00.000Z",
        "message": {"role": "user", "content": [{"type": "image"}]}});
    write_session(&projects, &env.proj(), FIRST, &typed("cli", 5, "Middle"));
    write_session(&projects, &env.proj(), SECOND, &long);
    write_session(&projects, &env.proj(), THIRD, &format!("{image}\n"));
    let other = env.dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    write_session(&projects, &other, FOURTH, &typed("cli", 9, "Elsewhere"));

    let expected = json!([
        {"session_id": SECOND, "account_id": 1, "title": "The parser",
            "last_used": TEN_O_CLOCK + 7 * 60_000, "messages": 2},
        session(FIRST, 1, 5, "Middle"),
        {"session_id": THIRD, "account_id": 1,
            "last_used": TEN_O_CLOCK + 3 * 60_000, "messages": 1},
    ]);
    assert_eq!(listed(&mut c, pid).await, expected);

    write_session(&projects, &env.proj(), FIRST, &typed("cli", 8, "Newer"));
    let again = listed(&mut c, pid).await;
    assert_eq!(again[0], session(FIRST, 1, 8, "Newer"), "read anew");
}

#[tokio::test]
async fn only_a_session_that_a_script_started_is_left_out_for_its_program() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let projects = env.dir.path().join("transcripts");
    for (id, program, minute) in [
        (FIRST, "sdk-cli", 3),
        (SECOND, "clerse", 2),
        (THIRD, "cli", 1),
    ] {
        let text = typed(program, minute, program);
        write_session(&projects, &env.proj(), id, &text);
    }
    assert_eq!(
        listed(&mut c, pid).await,
        json!([session(SECOND, 1, 2, "clerse"), session(THIRD, 1, 1, "cli")])
    );
}

#[tokio::test]
async fn a_session_that_our_database_knows_is_not_listed() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let projects = env.dir.path().join("transcripts");
    for (minute, id) in [FIRST, SECOND, THIRD, FOURTH, FIFTH].iter().enumerate() {
        let text = typed("cli", minute as u32, "Hello");
        write_session(&projects, &env.proj(), id, &text);
    }
    let chat = c.turn(root, "one").await;
    let ask = json!({"node_id": chat, "prompt": "what is 2+2?"});
    let aside = c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    let draft = json!({"project_id": pid, "parent_id": chat});
    let draft = c.call("branch.create", draft).await["id"].as_i64().unwrap();
    let (branch, of_branch) = c.turn_with(draft, "two", json!({})).await;
    let cleared = c.new_chat(pid).await;
    let before_clear = c.turn(cleared, "three").await;
    c.parked().await;
    let all = listed(&mut c, pid).await;
    assert_eq!(all.as_array().unwrap().len(), 5, "{all}");

    let db = env.db();
    for (table, row, id) in [
        ("nodes", chat, FIRST),
        ("asides", aside, SECOND),
        ("nodes", of_branch, THIRD),
        ("nodes", before_clear, FOURTH),
    ] {
        let set = format!("UPDATE {table} SET claude_session_id = ?1 WHERE id = ?2");
        assert_eq!(db.change(&set, (id, row)), 1);
    }
    c.call("node.delete", json!({"node_id": branch})).await;
    c.call("chat.clear", json!({"node_id": cleared})).await;
    assert_eq!(
        listed(&mut c, pid).await,
        json!([session(FIFTH, 1, 4, "Hello")])
    );
}

#[tokio::test]
async fn each_claude_account_adds_the_sessions_of_its_own_folder() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let (second, codex) = (env.dir.path().join("second"), env.dir.path().join("codex"));
    let account = json!({"driver": "claude", "name": "Second", "config_dir": second});
    let account = c.call("account.add", account).await["id"].as_i64().unwrap();
    env.db().insert(
        "INSERT INTO accounts (driver, name, config_dir) VALUES ('codex', 'Codex', ?1)",
        [codex.to_str().unwrap()],
    );
    let default = env.dir.path().join("transcripts");
    let (second, codex) = (second.join("projects"), codex.join("projects"));
    for (projects, id, minute) in [
        (&default, FIRST, 1),
        (&second, SECOND, 2),
        (&default, THIRD, 3),
        (&codex, FOURTH, 4),
    ] {
        write_session(projects, &env.proj(), id, &typed("cli", minute, "Hello"));
    }
    assert_eq!(
        listed(&mut c, pid).await,
        json!([
            session(THIRD, 1, 3, "Hello"),
            session(SECOND, account, 2, "Hello"),
            session(FIRST, 1, 1, "Hello"),
        ])
    );
}

#[tokio::test]
async fn a_broken_file_and_a_refused_login_folder_hide_no_other_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let default = env.dir.path().join("transcripts");
    let second = env.dir.path().join("second");
    let account = json!({"driver": "claude", "name": "Second", "config_dir": second});
    c.call("account.add", account).await;
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(second.join("projects"), "no folder").unwrap();
    write_session(&default, &env.proj(), FIRST, "{\"type\": \"user\", \u{0}");
    write_session(&default, &env.proj(), SECOND, &typed("cli", 1, "Hello"));
    assert_eq!(
        listed(&mut c, pid).await,
        json!([session(SECOND, 1, 1, "Hello")])
    );

    std::fs::remove_dir_all(&default).unwrap();
    let why = not_listed(&mut c, pid).await;
    assert!(why.contains("not a regular directory"), "{why}");

    std::fs::write(&default, "no folder").unwrap();
    let why = not_listed(&mut c, pid).await;
    assert!(why.contains("not a regular directory"), "{why}");
}

#[tokio::test]
async fn accounts_that_share_one_projects_folder_list_its_sessions_once() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let default = env.dir.path().join("transcripts");
    let second = env.dir.path().join("second");
    login_in(&mut c, &second).await;
    std::fs::create_dir_all(&second).unwrap();
    write_session(&default, &env.proj(), FIRST, &typed("cli", 1, "Hello"));
    std::os::unix::fs::symlink(&default, second.join("projects")).unwrap();
    assert_eq!(
        listed(&mut c, pid).await,
        json!([session(FIRST, 1, 1, "Hello")])
    );
}

async fn not_listed(c: &mut Client, pid: i64) -> String {
    let none = c.try_ask("session.list", json!({"project_id": pid})).await;
    let (code, why) = none.expect_err("no list");
    assert_eq!(code, wire_code(ErrorCode::Internal));
    why
}

#[tokio::test]
async fn an_empty_list_means_that_every_login_folder_was_read() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let default = env.dir.path().join("transcripts");
    let second = env.dir.path().join("second");
    login_in(&mut c, &second).await;
    let second = second.join("projects");
    let shut = |projects: &Path, mode| {
        std::fs::set_permissions(projects, std::fs::Permissions::from_mode(mode)).unwrap();
    };

    for (missing, other) in [(&default, &second), (&second, &default)] {
        std::fs::create_dir_all(other).unwrap();
        assert_eq!(listed(&mut c, pid).await, json!([]), "missing and empty");
        shut(other, 0o000);
        let why = not_listed(&mut c, pid).await;
        shut(other, 0o755);
        let named = other.canonicalize().unwrap();
        assert!(why.contains("Permission denied"), "{why}");
        assert!(why.contains(named.to_str().unwrap()), "{why}");
        std::fs::remove_dir(other).unwrap();
        assert!(!missing.exists());
    }

    std::fs::create_dir_all(&second).unwrap();
    shut(&second, 0o000);
    write_session(&default, &env.proj(), FIRST, &typed("cli", 1, "Hello"));
    let beside = listed(&mut c, pid).await;
    assert_eq!(beside, json!([session(FIRST, 1, 1, "Hello")]));

    let of_a_script = typed("sdk-cli", 1, "Hello");
    write_session(&default, &env.proj(), FIRST, &of_a_script);
    let why = not_listed(&mut c, pid).await;
    assert!(why.contains("Permission denied"), "only a script's: {why}");

    let chat = c.turn(root, "one").await;
    c.parked().await;
    write_session(&default, &env.proj(), FIRST, &typed("cli", 2, "Hello"));
    let set = "UPDATE nodes SET claude_session_id = ?1 WHERE id = ?2";
    assert_eq!(env.db().change(set, (FIRST, chat)), 1);
    let why = not_listed(&mut c, pid).await;
    assert!(why.contains("Permission denied"), "only a chat's: {why}");
    shut(&second, 0o755);
}

#[tokio::test]
async fn sessions_are_listed_for_a_known_workspace_on_an_open_connection() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    assert_eq!(listed(&mut c, pid).await, json!([]), "no Claude folder");
    std::fs::create_dir(env.dir.path().join("transcripts")).unwrap();
    assert_eq!(listed(&mut c, pid).await, json!([]), "none of this folder");
    let unknown = json!({"project_id": pid + 1});
    let answer = c.try_ask("session.list", unknown).await;
    assert_eq!(answer.unwrap_err().0, wire_code(ErrorCode::NotFound));
    let mut stranger = env.stranger().await;
    let ask = json!({"project_id": pid});
    let answer = stranger.try_ask("session.list", ask).await;
    assert_eq!(answer.unwrap_err().0, wire_code(ErrorCode::NotAllowed));
}

async fn line_of(c: &mut Client, node: i64) -> String {
    let answer = c.ask("session.line", json!({"node_id": node})).await;
    let line = answer["line"].as_str().unwrap().to_owned();
    assert_eq!(answer, json!({"line": line}));
    line
}

pub(crate) async fn login_in(c: &mut Client, folder: &Path) -> i64 {
    let account = json!({"driver": "claude", "name": "Second", "config_dir": folder});
    c.call("account.add", account).await["id"].as_i64().unwrap()
}

pub(crate) async fn draft_below(c: &mut Client, pid: i64, reply: i64) -> i64 {
    let draft = json!({"project_id": pid, "parent_id": reply});
    c.call("branch.create", draft).await["id"].as_i64().unwrap()
}

#[tokio::test]
async fn the_line_opens_the_session_of_the_last_reply_in_its_folder_with_its_login() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let folder = env.proj().canonicalize().unwrap();
    let folder = folder.display();
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let picked = json!({"model": "opus", "effort": "low"});
    let (_, first) = c.turn_with(root, "one", picked).await;
    let session = sid_of(&c.nodes(pid).await, first);
    let line = format!("cd '{folder}' && env -u CLAUDE_CONFIG_DIR claude --resume '{session}'");
    assert_eq!(line_of(&mut c, root).await, line);

    let login = env.dir.path().join("second");
    let second = login_in(&mut c, &login).await;
    let (_, other) = c
        .turn_with(first, "two", json!({"account_id": second}))
        .await;
    let session = sid_of(&c.nodes(pid).await, other);
    let login = login.display();
    let line = format!("cd '{folder}' && CLAUDE_CONFIG_DIR='{login}' claude --resume '{session}'");
    assert_eq!(line_of(&mut c, root).await, line);

    let own = json!({"account_id": second, "bin": "/it's/claude"});
    c.call("account.update", own).await;
    let line = line.replace(" claude ", r" '/it'\''s/claude' ");
    assert_eq!(line_of(&mut c, root).await, line);
}

fn what_sh_runs(env: &Env, line: &str) -> Vec<String> {
    let bin = env.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    let told = r#"printf '%s\0' "$(pwd)" "${CLAUDE_CONFIG_DIR-none}" "$@" > "$0.ran""#;
    std::fs::write(&claude, format!("#!/bin/sh\n{told}\n")).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let ran = std::process::Command::new("sh")
        .args(["-c", line])
        .env("PATH", path)
        .env("CLAUDE_CONFIG_DIR", "/of/the/terminal")
        .status();
    assert!(ran.unwrap().success(), "{line}");
    let said = std::fs::read_to_string(bin.join("claude.ran")).unwrap();
    let said = said.strip_suffix('\0').unwrap().split('\0');
    said.map(str::to_owned).collect()
}

#[tokio::test]
async fn sh_runs_the_line_right_whatever_the_folders_are_called() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let dir = env.dir.path().canonicalize().unwrap();
    for name in [
        "my project",
        "it's",
        "$HOME `id` $(id)",
        r"back\slash\",
        "new\nline",
        "größe \"q\" *;&!#",
    ] {
        let folder = dir.join("folders").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let (pid, root) = c.setup(&folder).await;
        let first = c.turn(root, "one").await;
        let login = dir.join("logins").join(name.replace('\n', "$"));
        let second = login_in(&mut c, &login).await;
        let of_second = json!({"account_id": second});
        let chat = c.new_chat(pid).await;
        let (_, other) = c.turn_with(chat, "two", of_second).await;
        let nodes = c.nodes(pid).await;
        for (reply, login) in [(first, "none"), (other, login.to_str().unwrap())] {
            let ran = what_sh_runs(&env, &line_of(&mut c, reply).await);
            let session = sid_of(&nodes, reply);
            let want = [folder.to_str().unwrap(), login, "--resume", &session];
            assert_eq!(ran, want);
        }
    }
}

#[tokio::test]
async fn a_branch_gets_the_line_of_its_own_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let last = c.turn(first, "two").await;
    let draft = draft_below(&mut c, pid, first).await;
    let (branch, of_branch) = c.turn_with(draft, "another way", json!({})).await;
    let nodes = c.nodes(pid).await;
    let (chats, branchs) = (sid_of(&nodes, last), sid_of(&nodes, of_branch));
    assert_ne!(chats, branchs);
    for (head, session) in [(root, chats), (branch, branchs)] {
        let line = line_of(&mut c, head).await;
        let end = format!(" claude --resume '{session}'");
        assert!(line.ends_with(&end), "{line}");
    }
}

#[tokio::test]
async fn a_session_that_went_on_in_a_branch_is_the_branchs_alone() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let draft = draft_below(&mut c, pid, first).await;
    let (branch, of_branch) = c.turn_with(draft, "two", json!({})).await;
    let nodes = c.nodes(pid).await;
    let session = sid_of(&nodes, of_branch);
    assert_eq!(sid_of(&nodes, first), session, "it took the process over");
    let terminal = Terminal::start();
    let entry = terminal.has_open(&session).to_string();
    write_open(env.dir.path(), 7, &entry);
    let line = line_of(&mut c, branch).await;
    assert!(line.contains(&session), "{line}");
    assert!(is_open(&mut c, branch).await);
    let refused = c.try_ask("session.line", json!({"node_id": root})).await;
    let (code, said) = refused.unwrap_err();
    assert_eq!(code, wire_code(ErrorCode::BadRequest));
    assert!(said.contains("went on in another"), "{said}");
    assert!(!is_open(&mut c, root).await);

    let next = c.turn(first, "three").await;
    let own = sid_of(&c.nodes(pid).await, next);
    assert_ne!(own, session);
    let line = line_of(&mut c, root).await;
    assert!(line.contains(&own), "{line}");
}

async fn went_on(c: &mut Client, node: i64) {
    let refused = c.try_ask("session.line", json!({"node_id": node})).await;
    let why = "The Claude session of this chat is also a side question's, or it went on in \
               another chat or branch, or with messages that are deleted. Send a message here \
               first: then it has its own";
    let (code, said) = refused.unwrap_err();
    assert_eq!(code, wire_code(ErrorCode::BadRequest));
    assert_eq!(said, why);
    assert!(!is_open(c, node).await);
}

#[tokio::test]
async fn a_session_that_went_on_in_a_deleted_message_has_no_line() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let (second, answer) = c.turn_with(first, "two", json!({})).await;
    let nodes = c.nodes(pid).await;
    let session = sid_of(&nodes, first);
    assert_eq!(sid_of(&nodes, answer), session);
    let terminal = Terminal::start();
    write_open(env.dir.path(), 7, &terminal.has_open(&session).to_string());
    assert!(is_open(&mut c, root).await);
    c.parked().await;
    c.call("node.delete", json!({"node_id": second})).await;
    went_on(&mut c, root).await;

    let next = c.turn(first, "three").await;
    let own = sid_of(&c.nodes(pid).await, next);
    assert_ne!(own, session);
    let line = line_of(&mut c, root).await;
    let end = format!(" claude --resume '{own}'");
    assert!(line.ends_with(&end), "{line}");
}

#[tokio::test]
async fn a_session_that_went_on_in_a_branch_is_not_the_chats_again_when_that_is_gone() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let terminal = Terminal::start();
    for end_of_branch in ["node.delete", "chat.clear"] {
        let chat = c.new_chat(pid).await;
        let first = c.turn(chat, "one").await;
        let draft = draft_below(&mut c, pid, first).await;
        let (branch, of_branch) = c.turn_with(draft, "two", json!({})).await;
        let nodes = c.nodes(pid).await;
        let session = sid_of(&nodes, of_branch);
        assert_eq!(sid_of(&nodes, first), session, "it took the process over");
        write_open(env.dir.path(), 7, &terminal.has_open(&session).to_string());
        assert!(is_open(&mut c, branch).await);
        c.parked().await;
        c.call(end_of_branch, json!({"node_id": branch})).await;
        went_on(&mut c, chat).await;
    }
}

#[tokio::test]
async fn a_branch_of_a_side_question_has_a_line_from_its_first_own_message_on() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let ask = json!({"node_id": first, "prompt": "Why?"});
    let aside = c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    let made = c.call("aside.branch", json!({"aside_id": aside})).await;
    let branch = made["branch_node_id"].as_i64().unwrap();
    let nodes = c.nodes(pid).await;
    let answer = nodes.iter().find(|n| n.parent_id == Some(branch)).unwrap();
    let terminal = Terminal::start();
    for (name, reply) in [(7, first), (8, answer.id)] {
        let entry = terminal.has_open(&sid_of(&nodes, reply)).to_string();
        write_open(env.dir.path(), name, &entry);
    }
    assert!(is_open(&mut c, root).await, "the chat keeps its own");
    went_on(&mut c, branch).await;

    let next = c.turn(answer.id, "go on").await;
    let own = sid_of(&c.nodes(pid).await, next);
    assert_ne!(own, sid_of(&nodes, answer.id));
    let line = line_of(&mut c, branch).await;
    let end = format!(" claude --resume '{own}'");
    assert!(line.ends_with(&end), "{line}");
}

#[tokio::test]
async fn a_running_reply_has_its_line() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let sent = c.start(root, "write").await.unwrap();
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();
    c.control_request().await;
    let nodes = c.nodes(pid).await;
    let running = nodes.iter().find(|n| n.id == reply).unwrap();
    assert_eq!(running.status, NodeStatus::Streaming);
    let end = format!(" claude --resume '{}'", sid_of(&nodes, reply));
    let line = line_of(&mut c, root).await;
    assert!(line.ends_with(&end), "{line}");
}

pub(crate) struct Terminal(std::process::Child);

impl Terminal {
    pub(crate) fn start() -> Self {
        let mut sleep = std::process::Command::new("sleep");
        Self(sleep.arg("600").spawn().unwrap())
    }

    pub(crate) fn has_open(&self, session: &str) -> Value {
        process_with_open(self.0.id(), session)
    }

    fn end(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.end();
    }
}

pub(crate) fn process_with_open(pid: u32, session: &str) -> Value {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let (_, after_name) = stat.rsplit_once(')').unwrap();
    let namespace = std::fs::read_link("/proc/self/ns/pid").unwrap();
    json!({"pid": pid, "sessionId": session, "entrypoint": "cli",
        "procStart": after_name.split_whitespace().nth(19).unwrap(),
        "pidDomain": format!("linux:0123456789abcdef:{}", namespace.display())})
}

pub(crate) fn write_open(login: &Path, name: u32, entry: &str) {
    let dir = login.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.json")), entry).unwrap();
}

async fn is_open(c: &mut Client, node: i64) -> bool {
    let answer = c.ask("session.elsewhere", json!({"node_id": node})).await;
    let open = answer["open"].as_bool().unwrap();
    assert_eq!(answer, json!({"open": open}));
    open
}

#[tokio::test]
async fn a_chat_is_open_elsewhere_while_another_program_has_its_session_open() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let session = sid_of(&c.nodes(pid).await, first);
    let default = env.dir.path();
    assert!(!is_open(&mut c, root).await, "no program was ever there");

    let mut terminal = Terminal::start();
    write_open(default, 7, &terminal.has_open(FIRST).to_string());
    assert!(!is_open(&mut c, root).await, "it has another session");
    write_open(default, 7, &terminal.has_open(&session).to_string());
    assert!(is_open(&mut c, root).await);

    let login = default.join("second");
    let second = login_in(&mut c, &login).await;
    let (_, other) = c
        .turn_with(first, "two", json!({"account_id": second}))
        .await;
    let session = sid_of(&c.nodes(pid).await, other);
    let entry = terminal.has_open(&session).to_string();
    write_open(default, 7, &entry);
    assert!(!is_open(&mut c, root).await, "that is another login");
    write_open(&login, 7, &entry);
    assert!(is_open(&mut c, root).await);
    terminal.end();
    assert!(!is_open(&mut c, root).await, "it ended");
}

#[tokio::test]
async fn a_claude_of_clerse_is_no_terminal() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "one").await;
    let session = sid_of(&c.nodes(pid).await, reply);
    let ours = fake_pids(&env)[0];
    write_open(
        env.dir.path(),
        ours,
        &process_with_open(ours, &session).to_string(),
    );
    assert!(!is_open(&mut c, root).await, "it is ours by its number");

    let left_over = Terminal::start();
    let mut entry = left_over.has_open(&session);
    for (program, open) in [
        (json!("clerse"), false),
        (json!("cli"), true),
        (json!("claude-vscode"), true),
        (json!(7), true),
    ] {
        entry["entrypoint"] = program;
        write_open(env.dir.path(), left_over.0.id(), &entry.to_string());
        assert_eq!(is_open(&mut c, root).await, open, "{entry}");
    }
    entry.as_object_mut().unwrap().remove("entrypoint");
    write_open(env.dir.path(), left_over.0.id(), &entry.to_string());
    assert!(is_open(&mut c, root).await, "an entry that names none");
}

#[tokio::test]
async fn a_file_that_cannot_be_read_says_nothing_of_a_terminal() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "one").await;
    let session = sid_of(&c.nodes(pid).await, reply);
    let (half, whole) = (Terminal::start(), Terminal::start());
    write_open(env.dir.path(), half.0.id(), "{\"pid\": 7, \"sess");
    assert!(!is_open(&mut c, root).await);
    let entry = whole.has_open(&session).to_string();
    write_open(env.dir.path(), whole.0.id(), &entry);
    assert!(is_open(&mut c, root).await, "the other one is seen");
}

#[tokio::test]
async fn a_branch_is_open_elsewhere_by_its_own_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let last = c.turn(first, "two").await;
    let draft = draft_below(&mut c, pid, first).await;
    let (branch, of_branch) = c.turn_with(draft, "another way", json!({})).await;
    let nodes = c.nodes(pid).await;
    let terminal = Terminal::start();
    for (reply, open) in [(last, [true, false]), (of_branch, [false, true])] {
        let entry = terminal.has_open(&sid_of(&nodes, reply)).to_string();
        write_open(env.dir.path(), 7, &entry);
        let is = [is_open(&mut c, root).await, is_open(&mut c, branch).await];
        assert_eq!(is, open);
    }
}

#[tokio::test]
async fn a_branch_of_a_chat_open_in_a_terminal_begins_in_a_copy() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let session = sid_of(&c.nodes(pid).await, first);
    let terminal = Terminal::start();
    write_open(env.dir.path(), 7, &terminal.has_open(&session).to_string());
    assert!(is_open(&mut c, root).await);

    let draft = draft_below(&mut c, pid, first).await;
    let (branch, of_branch) = c.turn_with(draft, "another way", json!({})).await;
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
    let argv = env.argv(1);
    assert!(argv.contains(&format!("--resume {session} ")), "{argv}");
    assert!(argv.contains("--fork-session"), "{argv}");
    let own = sid_of(&c.nodes(pid).await, of_branch);
    assert_ne!(own, session);
    assert!(!is_open(&mut c, branch).await, "no terminal has the copy");
    assert!(is_open(&mut c, root).await);

    let next = c.turn(of_branch, "and on").await;
    let anyway = c.turn(first, "send anyway").await;
    let nodes = c.nodes(pid).await;
    assert_eq!(sid_of(&nodes, next), own);
    assert_eq!(sid_of(&nodes, anyway), session);
    assert_eq!(spawns(&env), 2, "each goes on in its own process");
}

#[tokio::test]
async fn a_branch_takes_the_chats_process_over_only_when_no_terminal_can_have_its_session() {
    for (what, processes) in [("a file that cannot be read", 2), ("another session", 1)] {
        let env = Env::new("allow").await;
        let mut c = env.client().await;
        let (pid, root) = c.setup(&env.proj()).await;
        let first = c.turn(root, "one").await;
        let terminal = Terminal::start();
        let entry = match what {
            "another session" => terminal.has_open(FIRST).to_string(),
            _ => "{\"pid\": 7, \"sess".to_owned(),
        };
        write_open(env.dir.path(), terminal.0.id(), &entry);
        let draft = draft_below(&mut c, pid, first).await;
        let of_branch = c.turn(draft, "another way").await;
        assert_eq!(spawns(&env), processes, "{what}: {}", env.log());
        let nodes = c.nodes(pid).await;
        let shares = sid_of(&nodes, of_branch) == sid_of(&nodes, first);
        assert_eq!(shares, processes == 1, "{what}");
    }
}

#[tokio::test]
async fn a_branch_begins_in_a_copy_after_a_closed_terminal_and_the_chat_gets_its_messages() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    file.terminal("two", "second");

    let draft = draft_below(&mut c, pid, a1).await;
    let of_branch = c.turn(draft, "another way").await;
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
    let argv = env.argv(1);
    assert!(
        argv.contains(&format!("--resume {} ", file.session)),
        "{argv}"
    );
    assert!(argv.contains("--fork-session"), "{argv}");
    assert_ne!(sid_of(&c.nodes(pid).await, of_branch), file.session);

    let a3 = c.turn(a1, "three").await;
    assert_eq!(said(&mut c, pid, a3).await, WITH_THE_TERMINAL);
    assert_eq!(sid_of(&c.nodes(pid).await, a3), file.session);
    goes_on_in(&env.argv(2), &file.session);
}

#[tokio::test]
async fn a_branch_begins_in_a_copy_when_the_session_file_leaves_a_doubt() {
    for doubt in [
        "a damaged line",
        "our reply is off the newest line",
        "the file cannot be read",
        "a late result of the terminal's tool",
    ] {
        let env = with_uuids("allow", "").await;
        let mut c = env.client().await;
        let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
        let mut tip = a1;
        match doubt {
            "a damaged line" => file.add("{\"type\":\"user\",\"message\":{\"content\":\"Ty\n"),
            "our reply is off the newest line" => {
                file.last = None;
                file.asks("cli", "start over");
            }
            "the file cannot be read" => {
                std::fs::remove_file(&file.path).unwrap();
                std::fs::create_dir(&file.path).unwrap();
            }
            _ => {
                let call = json!({"type": "tool_use", "id": "t1", "name": "Bash", "input": {}});
                file.asks("cli", "two");
                let calls = json!({"role": "assistant", "id": "m2", "content": [call]});
                file.row("cli", "a2", calls);
                tip = c.turn(a1, "three").await;
                file.ours(&env, "three", tip);
                let result = json!({"type": "tool_result", "tool_use_id": "t1", "content": "ok"});
                let message = json!({"role": "user", "content": [result]});
                let row = json!({"type": "user", "uuid": "r2", "parentUuid": "a2",
                    "sessionId": file.session, "timestamp": "2026-12-25T10:30:00.000Z",
                    "entrypoint": "cli", "message": message});
                file.add(&format!("{row}\n"));
            }
        }
        let before = spawns(&env);
        let draft = draft_below(&mut c, pid, tip).await;
        let of_branch = c.turn(draft, "another way").await;
        assert_eq!(spawns(&env), before + 1, "{doubt}: {}", env.log());
        let argv = env.argv(before);
        assert!(argv.contains("--fork-session"), "{doubt}: {argv}");
        let own = sid_of(&c.nodes(pid).await, of_branch);
        assert_ne!(own, file.session, "{doubt}");
    }
}

#[tokio::test]
async fn a_branch_takes_the_process_over_when_the_file_holds_nothing_from_elsewhere() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    file.asks("clerse", "a turn of our own process");
    let draft = draft_below(&mut c, pid, a1).await;
    let of_branch = c.turn(draft, "another way").await;
    assert_eq!(spawns(&env), 1, "log:\n{}", env.log());
    assert_eq!(sid_of(&c.nodes(pid).await, of_branch), file.session);
}

#[tokio::test]
async fn a_window_without_a_claude_session_has_no_line_and_is_not_open_elsewhere() {
    let mut env = Env::new("allow").await;
    let codex = codex_chats::script(&[codex_chats::START, codex_chats::SAYS_PINEAPPLE]);
    env.codex_bin = Some(codex_chats::codex_bin(&env, &codex, ""));
    let mut agy = agy_chats::start();
    agy.extend(agy_chats::turn(agy_chats::ONE, 6, "hi"));
    env.agy_bin = Some(agy_chats::agy_bin(&env, &agy, ""));
    env.restart().await;
    let mut c = env.client().await;
    let (pid, empty) = c.setup(&env.proj()).await;
    let accounts = c.call("account.list", json!({})).await;
    let account = |driver: &str| {
        let mut all = accounts.as_array().unwrap().iter();
        all.find(|a| a["driver"] == driver).unwrap()["id"].clone()
    };

    let chat = c.new_chat(pid).await;
    let claudes = c.turn(chat, "one").await;
    let on = json!({"account_id": account("codex")});
    let (_, codexs) = c.turn_with(claudes, "two", on).await;
    let chat = c.new_chat(pid).await;
    let on = json!({"account_id": account("antigravity")});
    let (_, agys) = c.turn_with(chat, "hi", on).await;
    let cleared = c.new_chat(pid).await;
    let before_clear = c.turn(cleared, "one").await;
    c.parked().await;
    c.call("chat.clear", json!({"node_id": cleared})).await;
    let chat = c.new_chat(pid).await;
    let above = c.turn(chat, "one").await;
    let draft = draft_below(&mut c, pid, above).await;
    let chat = c.new_chat(pid).await;
    let without = c.turn(chat, "one").await;
    c.parked().await;

    let nodes = c.nodes(pid).await;
    let terminal = Terminal::start();
    let replies = [claudes, codexs, agys, before_clear, above, without];
    for (name, reply) in (1..).zip(replies) {
        let entry = terminal.has_open(&sid_of(&nodes, reply)).to_string();
        write_open(env.dir.path(), name, &entry);
    }
    assert!(is_open(&mut c, above).await, "the terminal is seen");
    let forget = "UPDATE nodes SET claude_session_id = NULL WHERE id = ?1";
    assert_eq!(env.db().change(forget, [without]), 1);

    let nothing = "Nothing was said here yet, or nothing since /clear";
    for (node, why) in [
        (codexs, "The last reply came from Codex, not from Claude"),
        (
            agys,
            "The last reply came from Antigravity, not from Claude",
        ),
        (empty, nothing),
        (cleared, nothing),
        (draft, nothing),
        (without, "The last reply has no Claude session yet"),
    ] {
        let line = c.try_ask("session.line", json!({"node_id": node})).await;
        let (code, said) = line.unwrap_err();
        assert_eq!(code, wire_code(ErrorCode::BadRequest));
        assert!(said.starts_with(why), "{said}");
        assert!(!is_open(&mut c, node).await, "{why}");
    }
}

#[tokio::test]
async fn an_agents_chat_has_no_line() {
    let input = json!({"name": "Count", "task": "How many files?", "account": 2});
    let lines = [init_line(), spawned::spawn_line("t1", input.clone())];
    let env = spawned::chat(&lines, spawned::HOLD).await;
    let mut c = env.client().await;
    let child = [init_line(), result_line("Three.")];
    spawned::second_account(&env, &mut c, &child, "").await;
    let (_, root) = c.setup(&env.proj()).await;
    spawned::calls(&mut c, root, "go", 1).await;
    let mut tools = spawned::Mcp::start(&env.argv(0)).await;
    let agent = tools.spawn(&input).await.unwrap();
    spawned::ended(&mut c, agent).await;
    let [task, reply] = spawned::chat_of(&mut c, agent).await;
    assert!(reply.claude_session_id.is_some(), "only the rule is left");
    for node in [task.id, reply.id] {
        let line = c.try_ask("session.line", json!({"node_id": node})).await;
        let (code, said) = line.unwrap_err();
        assert_eq!(code, wire_code(ErrorCode::BadRequest));
        assert!(said.contains("belongs to an agent"), "{said}");
    }
}

#[tokio::test]
async fn a_session_is_asked_for_by_a_known_chat_on_an_open_connection() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    c.turn(first, "two").await;
    let draft = draft_below(&mut c, pid, first).await;
    let (branch, deleted) = c.turn_with(draft, "another way", json!({})).await;
    c.parked().await;
    c.call("node.delete", json!({"node_id": branch})).await;
    let mut stranger = env.stranger().await;
    for method in ["session.line", "session.elsewhere"] {
        for node in [deleted, branch, 999] {
            let answer = c.try_ask(method, json!({"node_id": node})).await;
            let (code, said) = answer.unwrap_err();
            assert_eq!(code, wire_code(ErrorCode::NotFound), "{said}");
        }
        let ask = json!({"node_id": root});
        c.ask(method, ask.clone()).await;
        let answer = stranger.try_ask(method, ask).await;
        assert_eq!(answer.unwrap_err().0, wire_code(ErrorCode::NotAllowed));
    }
}

fn name_of(env: &Env, start: usize) -> Option<String> {
    let argv = env.argv(start);
    let (_, name) = argv.split_once(" --name=")?;
    Some(name.split(" --").next().unwrap().to_owned())
}

fn last_name(env: &Env) -> Option<String> {
    name_of(env, spawns(env) - 1)
}

async fn rename(c: &mut Client, head: i64, title: &str) {
    let to = json!({"node_id": head, "title": title, "by": "owner"});
    c.call("chat.update", to).await;
}

#[tokio::test]
async fn a_session_is_named_after_its_chat_and_a_rename_waits_for_the_next_process() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "Fix the parser").await;
    assert_eq!(name_of(&env, 0).as_deref(), Some("Fix the parser"));

    rename(&mut c, root, "Parser").await;
    let a2 = c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 1, "a rename ends no process: {}", env.log());

    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": 1})).await;
    c.turn(a2, "three").await;
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
    assert_eq!(name_of(&env, 1).as_deref(), Some("Parser"));
}

#[tokio::test]
async fn a_branchs_session_is_named_as_one_after_its_window_or_else_its_chat() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    rename(&mut c, root, "Main").await;
    let a2 = c.turn(a1, "two").await;
    assert_eq!(last_name(&env).as_deref(), Some("Main"));
    let (branch, b1) = c.turn_with(a1, "Another way", json!({})).await;
    assert_eq!(last_name(&env).as_deref(), Some("br-Another way"));
    let session = sid_of(&c.nodes(pid).await, b1);

    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    rename(&mut c, branch, "Side road").await;
    let b2 = c.turn(b1, "and on").await;
    goes_on_in(&env.argv(spawns(&env) - 1), &session);
    assert_eq!(last_name(&env).as_deref(), Some("br-Side road"));
    rename(&mut c, branch, "").await;
    c.turn(b2, "and on").await;
    assert_eq!(last_name(&env).as_deref(), Some("br-Main"));
    c.turn(a2, "three").await;
    assert_eq!(last_name(&env).as_deref(), Some("Main"));

    let beside = json!({"project_id": pid, "message_id": root});
    let beside = c.call("branch.create", beside).await["id"]
        .as_i64()
        .unwrap();
    c.turn(beside, "From the start").await;
    assert_eq!(last_name(&env).as_deref(), Some("br-From the start"));
}

#[tokio::test]
async fn a_side_questions_session_is_named_as_one_after_the_window_it_is_asked_in() {
    let mut env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    c.turn(a1, "two").await;
    rename(&mut c, root, "Main").await;
    let (branch, b1) = c.turn_with(a1, "Another way", json!({})).await;
    rename(&mut c, branch, "Side road").await;

    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let mut last = 0;
    for (node, name) in [(a1, "side-Main"), (b1, "side-Side road")] {
        let why = json!({"node_id": node, "prompt": "Why?"});
        last = c.call("aside.ask", why).await["id"].as_i64().unwrap();
        c.aside_done(last).await;
        assert_eq!(last_name(&env).as_deref(), Some(name));
    }

    let made = c.call("aside.branch", json!({"aside_id": last})).await;
    let made = made["branch_node_id"].as_i64();
    let nodes = c.nodes(pid).await;
    let answer = nodes.iter().find(|n| n.parent_id == made).unwrap().id;
    c.turn(answer, "go on").await;
    assert_eq!(last_name(&env).as_deref(), Some("br-Why?"));
}

#[tokio::test]
async fn the_copy_of_an_edit_is_named_as_one_until_the_edit_is_undone() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    rename(&mut c, root, "Main").await;
    let (u2, a2) = c.turn_with(a1, "two", json!({})).await;
    c.resent(json!({"node_id": u2})).await;
    assert_eq!(last_name(&env).as_deref(), Some("edit-Main"), "sent again");
    let edit = json!({"node_id": u2, "prompt": "two, better"});
    let (_, edited) = c.resent(edit).await;
    assert_eq!(last_name(&env).as_deref(), Some("edit-Main"), "changed");
    let session = sid_of(&c.nodes(pid).await, edited);

    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    c.turn(edited, "three").await;
    goes_on_in(&env.argv(spawns(&env) - 1), &session);
    assert_eq!(last_name(&env).as_deref(), Some("edit-Main"), "it goes on");

    let (b, of_branch) = c.turn_with(edited, "Another way", json!({})).await;
    assert_eq!(last_name(&env).as_deref(), Some("br-Another way"));
    c.turn(of_branch, "and on").await;
    assert_eq!(last_name(&env).as_deref(), Some("br-Another way"));
    c.resent(json!({"node_id": b})).await;
    assert_eq!(last_name(&env).as_deref(), Some("edit-Another way"));

    c.call("turn.restore", json!({"node_id": u2})).await;
    c.turn(a2, "three").await;
    assert_eq!(last_name(&env).as_deref(), Some("Main"), "undone");

    let (_, first) = c.resent(json!({"node_id": root})).await;
    assert_eq!(
        last_name(&env).as_deref(),
        Some("edit-Main"),
        "the first message"
    );
    c.turn(first, "and on").await;
    assert_eq!(last_name(&env).as_deref(), Some("edit-Main"), "it goes on");
}

#[tokio::test]
async fn after_a_clear_a_branch_keeps_its_kind_and_a_new_session_has_none() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    let (u2, _) = c.turn_with(a1, "two", json!({})).await;
    let (_, edited) = c.resent(json!({"node_id": u2})).await;
    let (branch, b1) = c.turn_with(a1, "Another way", json!({})).await;
    let session = sid_of(&c.nodes(pid).await, b1);

    let (cleared, o1) = c.turn_with(a1, "A third way", json!({})).await;
    c.call("chat.clear", json!({"node_id": cleared})).await;
    c.turn(o1, "Begin anew").await;
    assert_eq!(last_name(&env).as_deref(), Some("br-Begin anew"));

    c.call("chat.clear", json!({"node_id": root})).await;
    c.turn(edited, "Fresh start").await;
    assert_eq!(last_name(&env).as_deref(), Some("Fresh start"));
    let b2 = c.turn(b1, "and on").await;
    goes_on_in(&env.argv(spawns(&env) - 1), &session);
    assert_eq!(last_name(&env).as_deref(), Some("br-Another way"));

    c.call("chat.clear", json!({"node_id": branch})).await;
    c.turn(b2, "All new").await;
    assert_eq!(last_name(&env).as_deref(), Some("All new"));
}

#[tokio::test]
async fn a_name_is_one_argument_on_one_line_and_never_empty() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "one").await;
    let mut main = c.turn(a1, "two").await;
    let (branch, mut side) = c.turn_with(a1, "Another way", json!({})).await;
    for (title, name) in [
        ("-rf is a flag", Some("-rf is a flag")),
        ("one\r\ntwo\tthree\0", Some("one  two three")),
        ("Größe\u{85}é\u{2028}ü\u{2029}x", Some("Größe é ü x")),
        ("\u{1}\u{1b}", None),
        ("", None),
    ] {
        rename(&mut c, root, title).await;
        main = c.turn(main, "go on").await;
        assert_eq!(last_name(&env).as_deref(), name, "{title:?}");
        rename(&mut c, root, title).await;
        rename(&mut c, branch, title).await;
        side = c.turn(side, "go on").await;
        let as_branch = name.map(|name| format!("br-{name}"));
        assert_eq!(last_name(&env), as_branch, "{title:?}");
    }
}

struct SessionFile {
    path: PathBuf,
    session: String,
    last: Option<String>,
    rows: usize,
}

impl SessionFile {
    async fn of(c: &mut Client, pid: i64, reply: i64, projects: &Path, folder: &Path) -> Self {
        let session = sid_of(&c.nodes(pid).await, reply);
        Self {
            path: session_path(projects, folder, &session),
            session,
            last: None,
            rows: 0,
        }
    }

    fn add(&mut self, text: &str) {
        let mut options = std::fs::OpenOptions::new();
        let mut file = options.create(true).append(true).open(&self.path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn row(&mut self, program: &str, uuid: &str, message: Value) {
        self.rows += 1;
        let at = format!("2026-12-25T10:{:02}:00.000Z", self.rows);
        let row = json!({"type": message["role"], "uuid": uuid, "parentUuid": self.last,
            "sessionId": self.session, "timestamp": at, "entrypoint": program, "message": message});
        self.add(&format!("{row}\n"));
        self.last = Some(uuid.to_owned());
    }

    fn asks(&mut self, program: &str, text: &str) {
        let uuid = format!("asked-{}", self.rows);
        self.row(program, &uuid, json!({"role": "user", "content": text}));
    }

    fn says(&mut self, program: &str, uuid: &str, text: &str) {
        let block = json!({"type": "text", "text": text});
        let message = json!({"role": "assistant", "id": format!("msg-{uuid}"),
            "model": "claude-opus-5-6", "content": [block]});
        self.row(program, uuid, message);
    }

    fn ours(&mut self, env: &Env, question: &str, reply: i64) {
        self.asks("clerse", question);
        self.says("clerse", &cut_of(env, reply), "clerse-ok");
    }

    fn terminal(&mut self, question: &str, answer: &str) {
        self.asks("cli", question);
        let uuid = format!("said-{}", self.rows);
        self.says("cli", &uuid, answer);
    }

    fn terminal_stops(&mut self, question: &str, answer: &str) {
        self.terminal(question, answer);
        self.asks("cli", "[Request interrupted by user]");
    }
}

fn cut_of(env: &Env, reply: i64) -> String {
    let cut = "SELECT last_message_uuid FROM nodes WHERE id = ?1";
    env.db().value(cut, [reply])
}

async fn with_uuids(fixture: &str, extra: &str) -> Env {
    let fixture = format!(
        "{}/../../dev/fixtures/claude/{fixture}.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    let dir = tempfile::tempdir().unwrap();
    Env::build(dir, &fixture, &format!("FAKE_CLAUDE_UUIDS=1 {extra}")).await
}

async fn chat_with_a_file(env: &Env, c: &mut Client) -> (i64, i64, i64, SessionFile) {
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let projects = env.dir.path().join("transcripts");
    let mut file = SessionFile::of(c, pid, a1, &projects, &env.proj()).await;
    file.ours(env, "one", a1);
    (pid, root, a1, file)
}

async fn said(c: &mut Client, pid: i64, tip: i64) -> Vec<String> {
    let nodes = c.nodes(pid).await;
    let node = |id: i64| nodes.iter().find(|n| n.id == id).unwrap();
    let line = std::iter::successors(Some(node(tip)), |n| n.parent_id.map(node));
    let mut line: Vec<_> = line.map(|n| n.content.text.clone()).collect();
    line.reverse();
    line
}

async fn content(c: &mut Client, pid: i64, id: i64) -> Value {
    let nodes = c.ask("node.list", json!({"project_id": pid})).await;
    let mut nodes = nodes.as_array().unwrap().iter();
    nodes.find(|n| n["id"] == id).unwrap()["content"].clone()
}

async fn why_not_the_same_session(c: &mut Client, pid: i64, reply: i64) -> (Value, bool) {
    let content = content(c, pid, reply).await;
    let was_lost = content["resume_fallback"] == true;
    (content["session_note"].clone(), was_lost)
}

const WITH_THE_TERMINAL: [&str; 6] = ["one", "clerse-ok", "two", "second", "three", "clerse-ok"];

#[tokio::test]
async fn what_was_said_in_the_terminal_stands_before_the_next_message_once_and_in_order() {
    let mut env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, root, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let title = content(&mut c, pid, root).await["title"].clone();
    file.terminal("two", "second");
    file.terminal("three", "third");
    let a4 = c.turn(a1, "four").await;
    file.ours(&env, "four", a4);

    env.restart().await;
    let mut c = env.client().await;
    let everything = json!({"project_id": pid});
    c.call("events.subscribe", everything).await;
    let a5 = c.turn(a4, "five").await;
    let whole = "one, clerse-ok, two, second, three, third, four, clerse-ok, five, clerse-ok";
    assert_eq!(said(&mut c, pid, a5).await.join(", "), whole);
    assert_eq!(c.nodes(pid).await.len(), 10, "and nothing beside the line");
    assert_eq!(spawns(&env), 3, "{}", env.log());
    for n in [1, 2] {
        goes_on_in(&env.argv(n), &file.session);
    }
    let nodes = c.nodes(pid).await;
    for reply in [a4, a5] {
        assert_eq!(sid_of(&nodes, reply), file.session);
        let why = why_not_the_same_session(&mut c, pid, reply).await;
        assert_eq!(why, (Value::Null, false));
    }
    assert_eq!(content(&mut c, pid, root).await["title"], title);
}

#[tokio::test]
async fn a_chat_that_no_terminal_touched_keeps_its_process() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let a2 = c.turn(a1, "two").await;
    let unwritten = c.turn(a2, "three").await;
    file.ours(&env, "two", a2);
    file.ours(&env, "three", unwritten);
    let a4 = c.turn(unwritten, "four").await;
    assert_eq!(spawns(&env), 1, "{}", env.log());
    assert_eq!(c.nodes(pid).await.len(), 8);
    for reply in [unwritten, a4] {
        let why = why_not_the_same_session(&mut c, pid, reply).await;
        assert_eq!(why, (Value::Null, false));
    }
}

#[tokio::test]
async fn after_the_terminal_the_old_process_ends_and_a_new_one_has_the_session() {
    for context in ["", "FAKE_CLAUDE_CONTEXT=silent"] {
        let env = with_uuids("allow", context).await;
        let mut c = env.client().await;
        let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
        file.terminal("two", "second");
        let a3 = c.turn(a1, "three").await;
        c.parked().await;
        let [old, new] = fake_pids(&env)[..] else {
            panic!("log:\n{}", env.log())
        };
        assert!(is_dead(old) && !is_dead(new), "{}", env.log());
        goes_on_in(&env.argv(1), &file.session);
        assert_eq!(said(&mut c, pid, a3).await, WITH_THE_TERMINAL);
    }
}

#[tokio::test]
async fn another_window_gets_the_terminals_messages_before_the_new_one() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let mut other = env.client().await;
    let everything = json!({"project_id": pid});
    other.call("events.subscribe", everything).await;
    file.terminal("two", "second");
    let a3 = c.turn(a1, "three").await;
    let mut created = vec![];
    loop {
        let is_wanted = |e: &Event| matches!(e, Event::NodeCreated { .. } | Event::Result { .. });
        match other.wait_event(is_wanted).await {
            Event::NodeCreated { node } => created.push(node),
            _ => break,
        }
    }
    let texts: Vec<_> = created.iter().map(|n| &*n.content.text).collect();
    assert_eq!(texts, ["two", "second", "three", ""]);
    assert_eq!(created[3].id, a3);
    let parents: Vec<_> = created.iter().map(|n| n.parent_id.unwrap()).collect();
    let above = [a1, created[0].id, created[1].id, created[2].id];
    assert_eq!(parents, above);
}

#[tokio::test]
async fn a_message_from_the_inbox_goes_below_what_the_terminal_said_even_after_a_stop_there() {
    for stops in [false, true] {
        let env = with_uuids("allow", "").await;
        let mut c = env.client().await;
        let (pid, root, _, mut file) = chat_with_a_file(&env, &mut c).await;
        match stops {
            true => file.terminal_stops("two", "second"),
            false => file.terminal("two", "second"),
        }
        let post = json!({"node_id": root, "text": "three"});
        c.ask("message.post", post).await;
        let message = sent_as(&mut c, "three").await;
        let a3 = reply_to(&mut c, message.id).await;
        assert_eq!(said(&mut c, pid, a3).await, WITH_THE_TERMINAL);
        goes_on_in(&env.argv(1), &file.session);
        let sent = last_stdin(&env);
        assert!(
            sent.contains("three") && !sent.contains("cut off"),
            "{sent}"
        );
        let inbox = inbox(&mut c, root).await;
        assert_eq!((inbox.paused, inbox.waiting), (None, vec![]));
    }
}

#[tokio::test]
async fn a_saved_prompt_goes_below_what_the_terminal_said() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, root, _, mut file) = chat_with_a_file(&env, &mut c).await;
    let save = json!({"node_id": root, "text": "three"});
    let prompt = c.ask("inbox.save", save).await;
    file.terminal("two", "second");
    let send = json!({"saved_prompt_id": prompt["id"]});
    let sent = c.ask("inbox.send", send).await;
    let a3 = sent["assistant_node"]["id"].as_i64().unwrap();
    c.finished(a3).await;
    assert_eq!(said(&mut c, pid, a3).await, WITH_THE_TERMINAL);
    goes_on_in(&env.argv(1), &file.session);
}

#[tokio::test]
async fn a_branch_with_its_own_session_gets_what_the_terminal_said_there() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, _) = chat_with_a_file(&env, &mut c).await;
    let a2 = c.turn(a1, "the chat goes on").await;
    let b1 = c.turn(a1, "another way").await;
    let projects = env.dir.path().join("transcripts");
    let mut file = SessionFile::of(&mut c, pid, b1, &projects, &env.proj()).await;
    file.ours(&env, "one", a1);
    file.ours(&env, "another way", b1);
    file.terminal("two", "second");
    let b2 = c.turn(b1, "three").await;
    let line = said(&mut c, pid, b2).await;
    assert_eq!(line[..3], ["one", "clerse-ok", "another way"]);
    assert_eq!(line[4..], WITH_THE_TERMINAL[2..]);
    goes_on_in(&env.argv(2), &file.session);
    assert_eq!(
        said(&mut c, pid, a2).await.len(),
        4,
        "the chat has none of it"
    );
}

#[tokio::test]
async fn the_terminals_messages_are_found_in_the_chats_repo_and_its_login() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, chat) = c.setup(&env.proj()).await;
    let dir = env.dir.path().canonicalize().unwrap();
    let repo = dir.join("repo");
    std::fs::create_dir(&repo).unwrap();
    let in_repo = json!({"project_id": pid, "repos": [repo]});
    let in_repo = c.ask("branch.create", in_repo).await["id"]
        .as_i64()
        .unwrap();
    let login = dir.join("second");
    let second = login_in(&mut c, &login).await;
    let cases = [
        (in_repo, 1, repo, dir.join("transcripts")),
        (chat, second, env.proj(), login.join("projects")),
    ];
    for (chat, account, folder, projects) in cases {
        let by = json!({"account_id": account});
        let (_, a1) = c.turn_with(chat, "one", by.clone()).await;
        let mut file = SessionFile::of(&mut c, pid, a1, &projects, &folder).await;
        file.ours(&env, "one", a1);
        file.terminal("two", "second");
        let (_, a3) = c.turn_with(a1, "three", by).await;
        assert_eq!(said(&mut c, pid, a3).await, WITH_THE_TERMINAL);
        goes_on_in(&env.argv(spawns(&env) - 1), &file.session);
    }
}

#[tokio::test]
async fn another_login_that_goes_on_is_told_what_the_terminal_said() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let second = login_in(&mut c, &env.dir.path().join("second")).await;
    file.terminal("two", "the plum");
    let (_, a3) = c
        .turn_with(a1, "three", json!({"account_id": second}))
        .await;
    assert_eq!(said(&mut c, pid, a3).await[3], "the plum");
    assert!(
        last_stdin(&env).contains("the plum"),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn with_a_command_in_the_background_the_message_goes_into_a_copy_that_says_why() {
    for stops in [false, true] {
        let env = shells::env(&["b1"], "resume", "FAKE_CLAUDE_UUIDS=1").await;
        let mut c = env.client().await;
        let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
        match stops {
            true => file.terminal_stops("two", "second"),
            false => file.terminal("two", "second"),
        }
        let a3 = c.turn(a1, "three").await;
        assert_eq!(
            said(&mut c, pid, a3).await[2..5],
            ["two", "second", "three"]
        );
        let (session, end) = (&file.session, file.last.as_ref().unwrap());
        let cut = format!("--resume {session} --resume-session-at {end} --fork-session");
        let argv = env.argv(1);
        assert_eq!(argv.contains(&cut), !stops, "{argv}");
        assert_eq!(argv.contains("--resume"), !stops, "{argv}");
        assert_eq!(last_stdin(&env).contains("second"), stops, "else as text");
        assert_ne!(sid_of(&c.nodes(pid).await, a3), file.session);
        let why = why_not_the_same_session(&mut c, pid, a3).await;
        assert_eq!(why, (json!("still_works"), false));
        assert!(!is_dead(fake_pids(&env)[0]), "{}", env.log());
    }
}

fn costs(total: f64) -> String {
    let mut result: Value = serde_json::from_str(&result_line("ok")).unwrap();
    result["total_cost_usd"] = json!(total);
    [
        init_line(),
        assistant_text_line("clerse-ok"),
        result.to_string(),
    ]
    .join("\n")
}

async fn with_totals(totals: [f64; 3]) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().display().to_string();
    std::fs::write(dir.path().join("fake.log"), "").unwrap();
    for (n, total) in totals.into_iter().enumerate() {
        std::fs::write(dir.path().join(format!("total_{n}")), costs(total)).unwrap();
    }
    let nth =
        format!("FAKE_CLAUDE_RESUMED_FIXTURE=\"{at}/total_$(grep -c '^argv' '{at}/fake.log')\"");
    let extra = format!("FAKE_CLAUDE_UUIDS=1 {nth}");
    Env::build(dir, &format!("{at}/total_0"), &extra).await
}

#[tokio::test]
async fn the_first_reply_after_the_terminal_does_not_carry_its_cost_and_the_next_is_right() {
    for stops in [false, true] {
        let env = with_totals([0.01, 0.05, 0.06]).await;
        let mut c = env.client().await;
        setting(&mut c, "live_memory_mb", json!(0)).await;
        let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
        match stops {
            true => file.terminal_stops("two", "second"),
            false => file.terminal("two", "second"),
        }
        let a3 = c.turn(a1, "three").await;
        file.ours(&env, "three", a3);
        let a4 = c.turn(a3, "four").await;
        assert_eq!(content(&mut c, pid, a1).await["cost_usd"], 0.01);
        assert_eq!(content(&mut c, pid, a3).await["cost_usd"], Value::Null);
        let own = content(&mut c, pid, a4).await["cost_usd"].as_f64().unwrap();
        assert!((own - 0.01).abs() < 1e-9, "{own}");
    }
}

#[tokio::test]
async fn after_a_rewind_in_the_terminal_the_message_goes_into_a_copy_cut_at_our_last_one() {
    let env = with_totals([0.01, 0.05, 0.06]).await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let a2 = c.turn(a1, "two").await;
    file.ours(&env, "two", a2);
    file.last = Some(cut_of(&env, a1));
    file.terminal("not two", "another");
    let a3 = c.turn(a2, "three").await;
    let ours = ["one", "clerse-ok", "two", "clerse-ok", "three", "clerse-ok"];
    assert_eq!(said(&mut c, pid, a3).await, ours);
    assert_eq!(c.nodes(pid).await.len(), 6);
    let (session, cut) = (&file.session, cut_of(&env, a2));
    let cut = format!("--resume {session} --resume-session-at {cut} --fork-session");
    assert!(env.argv(1).contains(&cut), "{}", env.argv(1));
    let why = why_not_the_same_session(&mut c, pid, a3).await;
    assert_eq!(why, (json!("rewound"), false));
    assert_eq!(content(&mut c, pid, a3).await["cost_usd"], Value::Null);
}

#[tokio::test]
async fn a_rewind_is_no_reason_where_the_chat_leaves_the_session_anyway() {
    for clears in [false, true] {
        let env = with_uuids("allow", "").await;
        let mut c = env.client().await;
        let (pid, root, a1, mut file) = chat_with_a_file(&env, &mut c).await;
        file.last = None;
        file.terminal("not one", "another");
        let mut with = json!({});
        if clears {
            c.call("chat.clear", json!({"node_id": root})).await;
        } else {
            with["account_id"] = login_in(&mut c, &env.dir.path().join("second"))
                .await
                .into();
        }
        let (_, a2) = c.turn_with(a1, "two", with).await;
        let line = ["one", "clerse-ok", "two", "clerse-ok"];
        assert_eq!(said(&mut c, pid, a2).await, line);
        let why = why_not_the_same_session(&mut c, pid, a2).await;
        assert_eq!(why, (Value::Null, false), "clears: {clears}");
    }
}

#[tokio::test]
async fn when_no_copy_of_a_rewound_session_can_be_cut_the_chat_goes_as_text() {
    let gone = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/claude/gone_uuid.ndjson"
    );
    let env = with_uuids("allow", &format!("FAKE_CLAUDE_RESUMED_FIXTURE='{gone}'")).await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let a2 = c.turn(a1, "the plum").await;
    file.ours(&env, "the plum", a2);
    file.last = Some(cut_of(&env, a1));
    file.terminal("not two", "another");
    let a3 = c.turn(a2, "three").await;
    assert!(!env.argv(2).contains("--resume"), "{}", env.argv(2));
    let sent = last_stdin(&env);
    assert!(
        sent.contains("the plum") && !sent.contains("not two"),
        "{sent}"
    );
    let why = why_not_the_same_session(&mut c, pid, a3).await;
    assert_eq!(why, (json!("rewound"), false));
}

#[tokio::test]
async fn a_broken_line_costs_no_message_and_the_reply_says_so() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    file.add("{\"type\":\"user\",\"entrypoint\":\"cli\",\"message\":{\"content\":\"Ty\n");
    file.terminal("two", "second");
    let a3 = c.turn(a1, "three").await;
    assert_eq!(said(&mut c, pid, a3).await, WITH_THE_TERMINAL);
    goes_on_in(&env.argv(1), &file.session);
    let why = why_not_the_same_session(&mut c, pid, a3).await;
    assert_eq!(why, (json!("unread"), false));
}

#[tokio::test]
async fn a_session_file_that_cannot_be_read_holds_no_message_back_and_the_reply_says_so() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, file) = chat_with_a_file(&env, &mut c).await;
    std::fs::remove_file(&file.path).unwrap();
    std::fs::create_dir(&file.path).unwrap();
    let a2 = c.turn(a1, "two").await;
    let line = ["one", "clerse-ok", "two", "clerse-ok"];
    assert_eq!(said(&mut c, pid, a2).await, line);
    assert_eq!(sid_of(&c.nodes(pid).await, a2), file.session);
    let why = why_not_the_same_session(&mut c, pid, a2).await;
    assert_eq!(why, (json!("unread"), false));
}

#[tokio::test]
async fn without_its_session_file_the_chat_goes_as_text_once() {
    let gone = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/claude/gone.ndjson"
    );
    let env = with_uuids("allow", &format!("FAKE_CLAUDE_RESUMED_FIXTURE='{gone}'")).await;
    let mut c = env.client().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let (pid, _, a1, file) = chat_with_a_file(&env, &mut c).await;
    std::fs::remove_file(&file.path).unwrap();
    let a2 = c.turn(a1, "two").await;
    let line = ["one", "clerse-ok", "two", "clerse-ok"];
    assert_eq!(said(&mut c, pid, a2).await, line);
    let why = why_not_the_same_session(&mut c, pid, a2).await;
    assert_eq!(why, (Value::Null, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_session_is_read_a_clear_and_a_second_message_are_refused() {
    let asks = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/claude/deny.ndjson"
    );
    let env = with_uuids("allow", &format!("FAKE_CLAUDE_RESUMED_FIXTURE='{asks}'")).await;
    let mut c = env.client().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let (pid, root, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    file.terminal("two", &"second ".repeat(1_500_000));
    let send = json!({"node_id": a1, "prompt": "three", "goes_on": true});
    let mut other = env.client().await;
    let first = json!({"id": 900, "method": "turn.send", "params": send});
    c.wr.write_all(format!("{first}\n").as_bytes())
        .await
        .unwrap();
    let begun = async {
        while other.call("daemon.version", json!({})).await["turns"] == 0 {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), begun)
        .await
        .expect("the first message has begun");
    let clear = other.try_call("chat.clear", json!({"node_id": root})).await;
    assert_eq!(clear.unwrap_err().0, wire_code(ErrorCode::Busy));
    let second = other.try_call("turn.send", send).await.unwrap_err().0;
    let refused = [ErrorCode::Busy, ErrorCode::WentOn].map(wire_code);
    assert!(refused.contains(&second), "{second}");

    let ask = c.control_request().await;
    let deny = json!({"request_id": ask.request_id, "decision": "deny"});
    c.call("permission.respond", deny).await;
    c.finished(ask.node_id).await;
    let line = said(&mut c, pid, ask.node_id).await;
    assert_eq!((line.len(), &*line[2], &*line[4]), (6, "two", "three"));
    assert_eq!(c.nodes(pid).await.len(), 6, "nothing twice");
}

async fn cut_off(env: &Env, c: &mut Client, after: i64, text: &str) -> i64 {
    let reply = c.turn(after, text).await;
    let stop = "UPDATE nodes SET status = 'error', last_message_uuid = NULL,
        content_json = json_set(content_json, '$.end', 'cancelled') WHERE id = ?1";
    assert_eq!(env.db().change(stop, [reply]), 1);
    reply
}

async fn a_start_labelled(env: &mut Env, label: &str) {
    env.daemon.take().unwrap().shutdown().await;
    let d = env.dir.path().to_owned();
    let (here, there) = (d.join("data/clerse.db"), d.join("data/canvas.db"));
    std::fs::rename(&here, &there).unwrap();
    let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
        .env("CLERSE_CLAUDE_ENTRYPOINT", label)
        .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
        .env("CLERSE_DATA_DIR", d.join("data"))
        .env_remove("CLERSE_HOME")
        .env("CLERSE_TRANSCRIPTS_DIR", d.join("transcripts"))
        .env("CLERSE_TASKS_DIR", d.join("tasks"))
        .env("CLERSE_CLAUDE_BIN", d.join("claude.sh"))
        .env("CLERSE_CODEX_BIN", "none")
        .env("CLERSE_AGY_BIN", "none")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let up = async {
        while tokio::net::UnixStream::connect(d.join("run/clerse.sock"))
            .await
            .is_err()
        {
            tokio::task::yield_now().await;
        }
        let mut c = env.client().await;
        c.call("daemon.stop", json!({})).await;
        daemon.wait().await.unwrap()
    };
    let ended = tokio::time::timeout(Duration::from_secs(30), up).await;
    assert!(ended.expect("it starts and stops").success());
    std::fs::rename(&there, &here).unwrap();
}

#[tokio::test]
async fn the_sweep_keeps_what_a_script_wrote_under_the_label_that_clerse_uses_too() {
    let mut env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (_, root, _, mut file) = chat_with_a_file(&env, &mut c).await;
    file.asks("sdk-cli", "from a script");
    c.call("chat.clear", json!({"node_id": root})).await;
    let long_ago = "UPDATE replaced_sessions SET replaced_at = 1";
    assert_eq!(env.db().change(long_ago, []), 1);
    a_start_labelled(&mut env, "sdk-cli").await;
    assert!(file.path.exists());
}

#[tokio::test]
async fn what_clerse_wrote_under_a_label_of_before_is_not_added_again() {
    let mut env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let a2 = cut_off(&env, &mut c, a1, "two").await;
    file.asks("mine", "two");
    file.says("mine", "half", "clerse-ok");
    a_start_labelled(&mut env, "mine").await;
    env.start().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    file.terminal("three", "third");
    let a4 = c.turn(a2, "four").await;
    let line = "one, clerse-ok, two, clerse-ok, three, third, four, clerse-ok";
    assert_eq!(said(&mut c, pid, a4).await.join(", "), line);
}

#[tokio::test]
async fn a_rewind_past_a_stopped_reply_of_ours_is_one() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let a2 = cut_off(&env, &mut c, a1, "two").await;
    file.asks("clerse", "two");
    file.last = Some(cut_of(&env, a1));
    file.terminal("not two", "another");
    let a3 = c.turn(a2, "three").await;
    let ours = ["one", "clerse-ok", "two", "clerse-ok", "three", "clerse-ok"];
    assert_eq!(said(&mut c, pid, a3).await, ours);
    assert!(!env.argv(2).contains("--resume"), "{}", env.argv(2));
    let why = why_not_the_same_session(&mut c, pid, a3).await;
    assert_eq!(why, (json!("rewound"), false));
    let sent = last_stdin(&env);
    assert!(sent.contains("two") && !sent.contains("another"), "{sent}");
}

#[tokio::test]
async fn after_an_error_of_the_api_in_the_terminal_the_chat_goes_on_in_the_session() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    file.asks("cli", "two");
    let at = "2026-12-25T11:00:00.000Z";
    let failed = json!({"type": "assistant", "uuid": "failed", "parentUuid": file.last,
        "sessionId": file.session, "timestamp": at, "entrypoint": "cli",
        "isApiErrorMessage": true, "apiErrorStatus": 429, "error": "rate_limit",
        "message": {"role": "assistant", "id": "m", "model": "<synthetic>",
            "content": [{"type": "text", "text": "API Error: 429"}]}});
    file.add(&format!("{failed}\n"));
    let a3 = c.turn(a1, "three").await;
    c.parked().await;
    let line = ["one", "clerse-ok", "two", "", "three", "clerse-ok"];
    assert_eq!(said(&mut c, pid, a3).await, line);
    goes_on_in(&env.argv(1), &file.session);
    let [old, new] = fake_pids(&env)[..] else {
        panic!("log:\n{}", env.log())
    };
    assert!(is_dead(old) && !is_dead(new), "{}", env.log());
    assert!(!last_stdin(&env).contains("Earlier conversation"));
    let why = why_not_the_same_session(&mut c, pid, a3).await;
    assert_eq!(why, (Value::Null, false));
}

#[tokio::test]
async fn without_its_session_file_a_resting_process_is_not_written_to() {
    let gone = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/claude/gone.ndjson"
    );
    let env = with_uuids("allow", &format!("FAKE_CLAUDE_RESUMED_FIXTURE='{gone}'")).await;
    let mut c = env.client().await;
    let (pid, _, a1, file) = chat_with_a_file(&env, &mut c).await;
    c.parked().await;
    std::fs::remove_file(&file.path).unwrap();
    let a2 = c.turn(a1, "two").await;
    let line = ["one", "clerse-ok", "two", "clerse-ok"];
    assert_eq!(said(&mut c, pid, a2).await, line);
    assert!(last_stdin(&env).contains("Earlier conversation"));
    let why = why_not_the_same_session(&mut c, pid, a2).await;
    assert_eq!(why, (Value::Null, true));
}

#[tokio::test]
async fn when_the_row_of_our_last_reply_is_damaged_the_reply_says_unread() {
    for goes_on in [false, true] {
        let env = with_uuids("allow", "").await;
        let mut c = env.client().await;
        let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
        std::fs::remove_file(&file.path).unwrap();
        file.last = None;
        file.asks("clerse", "one");
        let cut = cut_of(&env, a1);
        file.add(&format!(
            "{{\"type\":\"assistant\",\"uuid\":\"{cut}\",\"entrypoint\":\"clerse\",\"message\":{{\"ro\n"
        ));
        if goes_on {
            file.last = Some(cut);
            file.terminal("two", "second");
        }
        let a2 = c.turn(a1, "three").await;
        assert_eq!(sid_of(&c.nodes(pid).await, a2), file.session);
        let why = why_not_the_same_session(&mut c, pid, a2).await;
        assert_eq!(why, (json!("unread"), false), "goes on: {goes_on}");
    }
}

#[tokio::test]
async fn what_the_terminal_said_after_a_stopped_reply_of_ours_is_added_below_it() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let (pid, _, a1, mut file) = chat_with_a_file(&env, &mut c).await;
    let a2 = cut_off(&env, &mut c, a1, "two").await;
    file.asks("clerse", "two");
    file.terminal("not this", "gone back from");
    file.last = Some("asked-2".into());
    file.terminal("three", "third");
    let a4 = c.turn(a2, "four").await;
    let line = "one, clerse-ok, two, clerse-ok, three, third, four, clerse-ok";
    assert_eq!(said(&mut c, pid, a4).await.join(", "), line);
    goes_on_in(&env.argv(2), &file.session);
}

#[tokio::test]
async fn a_session_that_can_be_resumed_without_its_file_keeps_its_cost() {
    let env = with_totals([0.01, 0.05, 0.06]).await;
    let mut c = env.client().await;
    let (pid, _, a1, file) = chat_with_a_file(&env, &mut c).await;
    std::fs::remove_file(&file.path).unwrap();
    let a2 = c.turn(a1, "two").await;
    goes_on_in(&env.argv(1), &file.session);
    let cost = content(&mut c, pid, a2).await["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.04).abs() < 1e-9, "{cost}");
}

fn session_file(env: &Env, id: &str) -> SessionFile {
    let projects = env.dir.path().join("transcripts");
    SessionFile {
        path: session_path(&projects, &env.proj(), id),
        session: id.to_owned(),
        last: None,
        rows: 0,
    }
}

async fn open(c: &mut Client, pid: i64, id: &str) -> Result<Value, (String, String)> {
    let ask = json!({"project_id": pid, "account_id": 1, "session_id": id});
    c.try_ask("session.open", ask).await
}

async fn opened(c: &mut Client, pid: i64, id: &str) -> i64 {
    let answer = open(c, pid, id).await.unwrap();
    let chat = answer["chat_id"].as_i64().unwrap();
    assert_eq!(answer, json!({"chat_id": chat}));
    chat
}

async fn messages(c: &mut Client, node: i64) -> Vec<Node> {
    let chat = c.ask("chat.nodes", json!({"node_id": node})).await;
    assert_eq!(chat["chat_id"], node);
    serde_json::from_value(chat["nodes"].clone()).unwrap()
}

async fn on_canvas(c: &mut Client, pid: i64) -> Vec<i64> {
    let canvas = c.ask("canvas.chats", json!({"project_id": pid})).await;
    let chats = canvas["chats"].as_array().unwrap().iter();
    chats.map(|c| c["chat_id"].as_i64().unwrap()).collect()
}

const WRITES_SEEN: &str = "PRAGMA data_version";

#[tokio::test]
async fn an_opened_session_is_a_chat_with_all_that_its_file_holds_and_starts_no_reply() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let mut file = session_file(&env, FIRST);
    let source = json!({"type": "base64", "media_type": "image/png", "data": PNG_B64});
    let look = json!([{"type": "text", "text": "look"}, {"type": "image", "source": source}]);
    file.row("cli", "look", json!({"role": "user", "content": look}));
    let call = json!({"type": "tool_use", "id": "call", "name": "Bash",
        "input": {"command": "ls"}});
    let calls = json!({"role": "assistant", "id": "m", "model": "m", "content": [call]});
    file.row("cli", "calls", calls);
    let output = "all of it\n".repeat(10_000);
    let result = json!([{"type": "tool_result", "tool_use_id": "call", "content": output}]);
    file.row("cli", "result", json!({"role": "user", "content": result}));
    file.says("cli", "seen", "seen");
    file.terminal("two", "second");
    let written = std::fs::read(&file.path).unwrap();
    assert_eq!(listed(&mut c, pid).await[0]["session_id"], FIRST);

    let chat = opened(&mut c, pid, FIRST).await;
    let nodes = messages(&mut c, chat).await;
    let said: Vec<_> = (nodes.iter())
        .map(|n| (&*n.content.text, (n.created_at - TEN_O_CLOCK) / 60_000))
        .collect();
    assert_eq!(said, [("look", 1), ("seen", 2), ("two", 5), ("second", 6)]);
    let of_call = json!({"node_id": nodes[1].id, "tool_use_id": "call"});
    let whole = c.ask("tool.output", of_call).await;
    assert_eq!(whole["text"], output);
    let picture = json!({"id": nodes[0].content.attachments[0].id});
    assert_eq!(c.ask("attachment.get", picture).await["data"], PNG_B64);

    assert_eq!(listed(&mut c, pid).await, json!([]), "it is a chat now");
    assert!(on_canvas(&mut c, pid).await.contains(&chat));
    assert_eq!(env.log(), "", "no CLI was started");
    assert_eq!(std::fs::read(&file.path).unwrap(), written);
}

#[tokio::test]
async fn a_message_of_only_a_picture_is_asked_again_with_just_its_picture() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let mut file = session_file(&env, FIRST);
    let source = json!({"type": "base64", "media_type": "image/png", "data": PNG_B64});
    let look = json!([{"type": "image", "source": source}]);
    file.row("cli", "look", json!({"role": "user", "content": look}));
    file.says("cli", "seen", "seen");
    let chat = opened(&mut c, pid, FIRST).await;

    let blank = json!({"node_id": chat, "prompt": " "});
    let refused = c.try_call("turn.resend", blank).await.unwrap_err();
    assert_eq!(refused.0, "bad_request", "an edit has words");
    c.resent(json!({"node_id": chat})).await;
    let sent = last_stdin(&env);
    let sent: Value = serde_json::from_str(sent.strip_prefix("stdin ").unwrap()).unwrap();
    assert_eq!(sent["message"]["content"], look);
    let nodes = messages(&mut c, chat).await;
    let of_mine = |n: &&Node| n.content.resend_of == Some(chat);
    let mine = nodes.iter().find(of_mine).unwrap();
    assert_eq!(mine.content.text, "");
    assert_eq!(mine.content.attachments, nodes[0].content.attachments);
}

#[tokio::test]
async fn another_window_hears_of_the_opened_chat_without_a_word_of_it_and_reads_it() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let mut other = env.client().await;
    let to = json!({"project_id": pid});
    other.call("events.subscribe", to).await;
    session_file(&env, FIRST).terminal("zanzibar", "zanzibar too");

    let chat = opened(&mut c, pid, FIRST).await;
    let mut heard = vec![];
    loop {
        heard.push(other.wait_event(|_| true).await);
        if let Some(Event::CanvasChatsUpdated { canvas }) = heard.last()
            && canvas.chats.iter().any(|one| one.chat_id == chat)
        {
            break;
        }
    }
    let theirs = messages(&mut other, chat).await;
    let texts: Vec<_> = theirs.iter().map(|n| &*n.content.text).collect();
    assert_eq!(texts, ["zanzibar", "zanzibar too"]);
    assert_eq!(theirs, messages(&mut c, chat).await);

    heard.extend(other.events.drain(..));
    let heard = serde_json::to_string(&heard).unwrap();
    assert!(!heard.contains("zanzibar"), "{heard}");
    let logged = "SELECT count(*) FROM events WHERE payload_json LIKE '%zanzibar%'";
    assert_eq!(env.db().value::<i64>(logged, []), 0);
}

#[tokio::test]
async fn a_session_opened_by_two_windows_at_once_is_one_chat_for_which_one_leaves() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    setting(&mut c, "max_canvas_chats", json!(3)).await;
    let before = [first, c.new_chat(pid).await, c.new_chat(pid).await];
    session_file(&env, FIRST).terminal("one", "first");

    let mut other = env.client().await;
    let (one, two) = tokio::join!(opened(&mut c, pid, FIRST), opened(&mut other, pid, FIRST));
    assert_eq!(one, two);
    let canvas = on_canvas(&mut c, pid).await;
    let stayed = before.iter().filter(|chat| canvas.contains(chat));
    assert_eq!((canvas.len(), stayed.count()), (3, 2), "{canvas:?}");
    assert!(canvas.contains(&one));

    assert_eq!(opened(&mut other, pid, FIRST).await, one);
    assert_eq!(on_canvas(&mut c, pid).await, canvas);
    assert_eq!(messages(&mut c, one).await.len(), 2);
}

#[tokio::test]
async fn an_opened_session_counts_as_used_now_so_the_next_new_chat_leaves_it() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    setting(&mut c, "max_canvas_chats", json!(2)).await;
    let mut file = session_file(&env, FIRST);
    file.terminal("one", "first");
    let long_ago = std::fs::read_to_string(&file.path).unwrap();
    std::fs::write(&file.path, long_ago.replace("2026-", "2001-")).unwrap();
    let chat = opened(&mut c, pid, FIRST).await;
    assert_eq!(on_canvas(&mut c, pid).await, [chat, first]);
    let next = c.new_chat(pid).await;
    assert_eq!(on_canvas(&mut c, pid).await, [next, chat]);
}

#[tokio::test]
async fn on_a_full_canvas_only_a_session_that_is_a_chat_already_gives_its_number() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    setting(&mut c, "max_canvas_chats", json!(2)).await;
    session_file(&env, FIRST).terminal("one", "first");
    let chat = opened(&mut c, pid, FIRST).await;
    let reply = messages(&mut c, chat).await[1].id;
    let draft = draft_below(&mut c, pid, reply).await;
    let (_, of_branch) = c.turn_with(draft, "another way", json!({})).await;
    c.parked().await;
    let db = env.db();
    let set = "UPDATE nodes SET claude_session_id = ?1 WHERE id = ?2";
    assert_eq!(db.change(set, (SECOND, of_branch)), 1);
    session_file(&env, THIRD).terminal("three", "third");
    for pinned in [first, chat] {
        let pin = json!({"node_id": pinned, "pinned": true});
        c.call("canvas.pin", pin).await;
    }

    std::fs::remove_file(session_file(&env, FIRST).path).unwrap();
    let before = (db.value::<i64>(WRITES_SEEN, []), c.nodes(pid).await);
    let (code, why) = open(&mut c, pid, THIRD).await.unwrap_err();
    assert_eq!(code, wire_code(ErrorCode::CanvasFull), "{why}");
    assert_eq!(opened(&mut c, pid, FIRST).await, chat);
    assert_eq!(opened(&mut c, pid, SECOND).await, chat, "a branch has it");
    let after = (db.value::<i64>(WRITES_SEEN, []), c.nodes(pid).await);
    assert_eq!(after, before);
}

#[tokio::test]
async fn a_session_that_is_wiped_cleared_or_empty_is_refused_and_nobody_leaves_for_it() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    for (id, puts_away) in [(FIRST, "chat.wipe"), (SECOND, "chat.clear")] {
        session_file(&env, id).terminal("one", "first");
        let chat = opened(&mut c, pid, id).await;
        c.call(puts_away, json!({"node_id": chat})).await;
    }
    let named = json!({"type": "custom-title", "customTitle": "No message"});
    session_file(&env, THIRD).add(&format!("{named}\n"));
    let canvas = on_canvas(&mut c, pid).await;
    setting(&mut c, "max_canvas_chats", json!(canvas.len())).await;

    let db = env.db();
    let before = db.value::<i64>(WRITES_SEEN, []);
    for (id, because) in [
        (FIRST, "deleted, replaced, cleared or wiped"),
        (SECOND, "deleted, replaced, cleared or wiped"),
        (THIRD, "no message"),
    ] {
        let (code, why) = open(&mut c, pid, id).await.unwrap_err();
        assert_eq!(code, wire_code(ErrorCode::BadRequest), "{why}");
        assert!(why.contains(because), "{why}");
    }
    assert_eq!(on_canvas(&mut c, pid).await, canvas);
    assert_eq!(db.value::<i64>(WRITES_SEEN, []), before);
}

#[tokio::test]
async fn a_session_is_opened_by_its_id_from_a_known_folder_and_claude_login_only() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let login = env.dir.path().join("second");
    let second = login_in(&mut c, &login).await;
    let codex = "INSERT INTO accounts (driver, name) VALUES ('codex', 'Codex')";
    let codex = env.db().insert(codex, []);
    session_file(&env, FIRST).terminal("one", "first");
    let there = typed("cli", 1, "There");
    let there = there.replacen('{', "{\"uuid\":\"there\",", 1);
    write_session(&login.join("projects"), &env.proj(), FOURTH, &there);
    let real = env.dir.path().join("elsewhere.jsonl");
    std::fs::write(&real, typed("cli", 1, "Elsewhere")).unwrap();
    std::os::unix::fs::symlink(&real, session_file(&env, SECOND).path).unwrap();
    let nodes = c.nodes(pid).await;

    let up = format!("../{FIRST}");
    for (project, account, id, refused) in [
        (pid + 1, 1, FIRST, ErrorCode::NotFound),
        (pid, codex + 1, FIRST, ErrorCode::NotFound),
        (pid, codex, FIRST, ErrorCode::BadRequest),
        (pid, 1, &*up, ErrorCode::BadRequest),
        (pid, 1, "", ErrorCode::BadRequest),
        (pid, 1, THIRD, ErrorCode::NotFound),
        (pid, 1, SECOND, ErrorCode::Internal),
        (pid, 1, FOURTH, ErrorCode::NotFound),
    ] {
        let ask = json!({"project_id": project, "account_id": account, "session_id": id});
        let (code, why) = c.try_ask("session.open", ask).await.unwrap_err();
        assert_eq!(
            code,
            wire_code(refused),
            "{project} {account} {id:?}: {why}"
        );
    }
    let mut stranger = env.stranger().await;
    let (code, _) = open(&mut stranger, pid, FIRST).await.unwrap_err();
    assert_eq!(code, wire_code(ErrorCode::NotAllowed));
    assert_eq!(c.nodes(pid).await, nodes);

    let ask = json!({"project_id": pid, "account_id": second, "session_id": FOURTH});
    let chat = c.ask("session.open", ask).await["chat_id"]
        .as_i64()
        .unwrap();
    let there = messages(&mut c, chat).await;
    assert_eq!(
        (&*there[0].content.text, there[0].account_id),
        ("There", second)
    );
}

#[tokio::test]
async fn only_a_name_that_the_user_or_claude_gave_the_session_is_the_chats_title() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let by_claude = json!({"type": "ai-title", "aiTitle": "By Claude"});
    let by_user = json!({"type": "custom-title", "customTitle": "By the user"});
    for (id, names, title) in [
        (FIRST, vec![], None),
        (SECOND, vec![&by_claude], Some("By Claude")),
        (THIRD, vec![&by_user, &by_claude], Some("By the user")),
    ] {
        let mut file = session_file(&env, id);
        file.terminal("Fix the parser", "Done.");
        for name in names {
            file.add(&format!("{name}\n"));
        }
        let chat = opened(&mut c, pid, id).await;
        let first = messages(&mut c, chat).await[0].content.clone();
        assert_eq!(first.title.as_deref(), title);
        assert_eq!(first.title_by, title.map(|_| Author::Owner));
        if title.is_none() {
            let reply = messages(&mut c, chat).await[1].id;
            c.turn(reply, "Go on").await;
            let first = messages(&mut c, chat).await[0].content.clone();
            assert_eq!(first.title.as_deref(), Some("Fix the parser"));
            assert_eq!(first.title_by, Some(Author::Agent));
        }
    }
}

#[tokio::test]
async fn the_next_message_goes_on_in_the_opened_session_as_it_was_typed() {
    type Ends = fn(&mut SessionFile);
    let with_a_reply: Ends = |file| file.terminal("one", "first");
    let with_a_command: Ends = |file| {
        file.terminal("one", "first");
        let model = "<command-name>/model</command-name>\n<command-args></command-args>";
        file.asks("cli", model);
        file.asks("cli", "<local-command-stdout>Set</local-command-stdout>");
    };
    let with_a_stop: Ends = |file| file.terminal_stops("one", "half of it");
    for (end, prompt) in [
        (with_a_reply, "ordinary words"),
        (with_a_command, "ordinary words"),
        (with_a_stop, "ordinary words"),
        (with_a_stop, "/compact"),
    ] {
        let env = with_totals([0.01, 0.05, 0.06]).await;
        let mut c = env.client().await;
        let (pid, _) = c.setup(&env.proj()).await;
        end(&mut session_file(&env, FIRST));
        let chat = opened(&mut c, pid, FIRST).await;
        let read = messages(&mut c, chat).await;
        let reply = c.turn(read.last().unwrap().id, prompt).await;

        goes_on_in(&env.argv(0), FIRST);
        let sent = last_stdin(&env);
        let sent: Value = serde_json::from_str(sent.strip_prefix("stdin ").unwrap()).unwrap();
        assert_eq!(sent["message"]["content"], prompt);
        let nodes = messages(&mut c, chat).await;
        assert_eq!(nodes[1..read.len()], read[1..], "only the first got a name");
        assert_eq!(nodes.len(), read.len() + 2);
        assert_eq!(sid_of(&nodes, reply), FIRST);
        let own = content(&mut c, pid, reply).await;
        assert_eq!(own["cost_usd"], Value::Null, "not what the terminal spent");
        assert_eq!(own["session_note"], Value::Null);
    }
}

fn words_and_notes(nodes: &[Node]) -> Vec<(&str, Option<SessionNote>)> {
    (nodes.iter())
        .map(|n| (&*n.content.text, n.content.session_note))
        .collect()
}

#[tokio::test]
async fn the_last_reply_of_an_opened_session_says_that_a_line_was_unreadable() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let mut file = session_file(&env, FIRST);
    file.terminal("one", "first");
    file.add("{no json\n");
    file.terminal("two", "second");
    let mut whole = session_file(&env, SECOND);
    whole.terminal("three", "third");

    let chat = opened(&mut c, pid, FIRST).await;
    let nodes = messages(&mut c, chat).await;
    let unread = Some(SessionNote::Unread);
    let read = [
        ("one", None),
        ("first", None),
        ("two", None),
        ("second", unread),
    ];
    assert_eq!(words_and_notes(&nodes), read);
    let chat = opened(&mut c, pid, SECOND).await;
    let nodes = messages(&mut c, chat).await;
    assert_eq!(words_and_notes(&nodes), [("three", None), ("third", None)]);
}

#[tokio::test]
async fn a_late_answer_fills_the_empty_reply_that_says_that_a_line_was_unreadable() {
    let env = with_uuids("allow", "").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let mut file = session_file(&env, FIRST);
    file.terminal("one", "first");
    file.add("{no json\n");
    file.asks("cli", "two");
    let chat = opened(&mut c, pid, FIRST).await;
    let nodes = messages(&mut c, chat).await;
    let unread = Some(SessionNote::Unread);
    let read = [("one", None), ("first", None), ("two", None), ("", unread)];
    assert_eq!(words_and_notes(&nodes), read);

    file.says("cli", "late", "second");
    let empty = nodes[3].id;
    c.turn(empty, "three").await;
    let nodes = messages(&mut c, chat).await;
    let filled = [
        ("two", None),
        ("second", unread),
        ("three", None),
        ("clerse-ok", None),
    ];
    assert_eq!(words_and_notes(&nodes)[2..], filled);
    assert_eq!((nodes[3].id, nodes[3].status), (empty, NodeStatus::Done));
}

fn session_in(env: &Env, folder: &Path, id: &str) -> SessionFile {
    let projects = env.dir.path().join("transcripts");
    SessionFile {
        path: session_path(&projects, folder, id),
        ..session_file(env, id)
    }
}

async fn ran_with(c: &mut Client, pid: i64, chat: i64) -> (Value, Value) {
    let sent = messages(c, chat).await[0].content.repos.clone();
    let lists = c.ask("repo.list", json!({"project_id": pid})).await;
    let mut lists = lists.as_array().unwrap().iter();
    let its = lists.find(|of| of["chat_id"] == chat).unwrap();
    let its = its["repos"].as_array().unwrap().iter();
    let now: Vec<_> = its.map(|repo| repo["path"].clone()).collect();
    (json!(sent), json!(now))
}

#[tokio::test]
async fn a_session_opens_in_its_own_repo() {
    let env = Env::new("allow").await;
    let [api] = folders(&env, ["api"]);
    let proj = env.proj().canonicalize().unwrap();
    let mut c = env.client().await;
    let (pid, chat) = c.setup(&proj).await;
    c.ask("repo.add", named(chat, &api)).await;
    for (folder, id, says) in [
        (&api, FIRST, "in api"),
        (&api, SECOND, "a copy"),
        (&proj, SECOND, "in proj"),
    ] {
        session_in(&env, folder, id).terminal(says, "Done.");
    }
    let all = listed(&mut c, pid).await;
    let mut all: Vec<_> = (all.as_array().unwrap().iter())
        .map(|s| (s["session_id"].as_str(), s["title"].as_str()))
        .collect();
    all.sort_unstable();
    let once = [(FIRST, "in api"), (SECOND, "in proj")];
    assert_eq!(all, once.map(|(id, title)| (Some(id), Some(title))));

    let of_proj = opened(&mut c, pid, SECOND).await;
    let from_before = (Value::Null, json!([proj]));
    assert_eq!(ran_with(&mut c, pid, of_proj).await, from_before);
    let of_api = opened(&mut c, pid, FIRST).await;
    let in_api = (json!([api]), json!([api]));
    assert_eq!(ran_with(&mut c, pid, of_api).await, in_api);
    let last = messages(&mut c, of_api).await[1].id;
    c.turn(last, "and on").await;
    goes_on_in(&env.argv(0), FIRST);
}

#[tokio::test]
async fn a_session_of_the_clerse_folder_opens_without_a_repo() {
    let env = Env::new("allow").await;
    let proj = env.proj().canonicalize().unwrap();
    let mut c = env.client().await;
    let (pid, chat) = c.setup(&proj).await;
    c.ask("repo.remove", named(chat, &proj)).await;
    c.turn(chat, "hi").await;
    let project = "SELECT home FROM projects WHERE id = ?1";
    let home = PathBuf::from(env.db().value::<String>(project, [pid]));
    assert_ne!(home, proj);
    session_in(&env, &home, FIRST).terminal("one", "first");
    assert_eq!(listed(&mut c, pid).await[0]["session_id"], FIRST);
    let chat = opened(&mut c, pid, FIRST).await;
    let nowhere = (json!([]), json!([]));
    assert_eq!(ran_with(&mut c, pid, chat).await, nowhere);
}

async fn project_with_api(env: &Env, c: &mut Client) -> (i64, PathBuf) {
    let [api] = folders(env, ["api"]);
    let (pid, chat) = c.setup(&env.proj()).await;
    c.ask("repo.add", named(chat, &api)).await;
    (pid, api)
}

async fn is_listed_and_opens_in(c: &mut Client, pid: i64, id: &str, repo: &Path) {
    let all = listed(c, pid).await;
    let all: Vec<_> = (all.as_array().unwrap().iter())
        .map(|s| &s["session_id"])
        .collect();
    assert_eq!(all, [id]);
    let chat = opened(c, pid, id).await;
    let in_repo = (json!([repo]), json!([repo]));
    assert_eq!(ran_with(c, pid, chat).await, in_repo);
    let said: Vec<_> = (messages(c, chat).await.into_iter())
        .map(|n| n.content.text)
        .collect();
    assert_eq!(said, ["one", "first"]);
}

#[tokio::test]
async fn a_refused_folder_hides_no_session_of_another_repo() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, api) = project_with_api(&env, &mut c).await;
    session_in(&env, &api, FIRST).terminal("one", "first");
    let named = json!({"type": "custom-title", "customTitle": "No message"});
    session_in(&env, &api, SECOND).add(&format!("{named}\n"));
    let refused = session_file(&env, FIRST).path;
    let refused = refused.parent().unwrap();
    std::fs::remove_dir(refused).unwrap();
    std::fs::write(refused, "no folder").unwrap();

    is_listed_and_opens_in(&mut c, pid, FIRST, &api).await;
    for id in [SECOND, THIRD] {
        let (code, why) = open(&mut c, pid, id).await.unwrap_err();
        assert_eq!(code, wire_code(ErrorCode::Internal), "{why}");
        assert!(why.contains("refused non-directory parent"), "{why}");
    }
}

#[tokio::test]
async fn a_file_without_a_message_hides_no_session_of_another_repo() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, api) = project_with_api(&env, &mut c).await;
    let named = json!({"type": "custom-title", "customTitle": "No message"});
    session_file(&env, FIRST).add(&format!("{named}\n"));
    session_in(&env, &api, FIRST).terminal("one", "first");
    is_listed_and_opens_in(&mut c, pid, FIRST, &api).await;
}

#[tokio::test]
async fn an_opened_session_goes_on_in_its_repo() {
    let env = with_uuids("allow", "").await;
    note_folders(&env);
    let [gone, api] = folders(&env, ["gone", "api"]);
    let mut c = env.client().await;
    let pid = blank(&mut c).await;
    made(&mut c, pid, json!([gone, api])).await;
    std::fs::remove_dir(&gone).unwrap();
    let mut file = session_in(&env, &api, FIRST);
    file.terminal("one", "first");

    let chat = opened(&mut c, pid, FIRST).await;
    let in_api = (json!([api]), json!([api]));
    assert_eq!(ran_with(&mut c, pid, chat).await, in_api);
    let line = format!(
        "cd '{}' && env -u CLAUDE_CONFIG_DIR claude --resume '{FIRST}'",
        api.display()
    );
    assert_eq!(line_of(&mut c, chat).await, line);

    file.terminal("two", "second");
    let last = messages(&mut c, chat).await[1].id;
    let reply = c.turn(last, "three").await;
    assert_eq!(said(&mut c, pid, reply).await[..2], ["one", "first"]);
    assert_eq!(said(&mut c, pid, reply).await[2..], WITH_THE_TERMINAL[2..]);
    let (folder, argv) = last_start(&env);
    assert_eq!(folder, api);
    goes_on_in(&argv, FIRST);
    assert_eq!(line_of(&mut c, chat).await, line);
}

#[tokio::test]
async fn a_session_is_opened_once_also_when_its_connection_is_gone() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    session_file(&env, FIRST).terminal("one", "first");
    let gone = env.client().await;
    let open = json!({"project_id": pid, "account_id": 1, "session_id": FIRST});
    let open = Asked::new(&gone, ID, "session.open", open);
    let before = on_canvas(&mut c, pid).await;
    open.and_hangs_up(gone).await;
    let new = |e: &Event| match e {
        Event::CanvasChatsUpdated { canvas } => {
            let mut all = canvas.chats.iter().map(|one| one.chat_id);
            all.find(|id| !before.contains(id))
        }
        _ => None,
    };
    let told = c.wait_event(|e| new(e).is_some()).await;
    let chat = new(&told).unwrap();
    let again = open.by(&mut c).await;
    assert_eq!(is_again(&again), &json!({"chat_id": chat}));
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.iter().filter(|n| n.content.text == "one").count(), 1);
}
