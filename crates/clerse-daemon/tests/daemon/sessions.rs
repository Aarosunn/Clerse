use crate::harness::{
    Client, Env, command_gone, give_command, init_line, last_stdin, result_line, setting, sid_of,
    spawns, tool_use_line, wire_code,
};
use clerse_protocol::{EndReason, ErrorCode, Event, Node, NodeStatus, PermissionOutcome};
use serde_json::{Value, json};
use std::path::Path;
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
        ("max_agents", json!(4)),
        ("max_agents", json!(-1)),
        ("figures", json!("no")),
        ("agents_may_start", json!("no")),
        ("agents_may_write", json!(1)),
        ("agents_may_open", json!("yes")),
        ("agents_may_branch", json!([])),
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

fn write_session(projects: &Path, folder: &Path, id: &str, text: &str) {
    let folder = folder.canonicalize().unwrap();
    let is_other = |c: char| !c.is_ascii_alphanumeric();
    let dir = projects.join(folder.to_str().unwrap().replace(is_other, "-"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.jsonl")), text).unwrap();
}

fn typed(program: &str, minute: u32, text: &str) -> String {
    let at = format!("2026-12-25T10:{minute:02}:00.000Z");
    let message = json!({"role": "user", "content": text});
    let row = json!({"type": "user", "entrypoint": program, "timestamp": at, "message": message});
    format!("{row}\n")
}

fn session(id: &str, account: i64, minute: i64, title: &str) -> Value {
    json!({"session_id": id, "account_id": account, "title": title,
        "last_used": TEN_O_CLOCK + minute * 60_000, "messages": 1})
}

async fn listed(c: &mut Client, pid: i64) -> Value {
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
    assert_eq!(listed(&mut c, pid).await, json!([]), "one is only missing");

    std::fs::write(&default, "no folder").unwrap();
    let none = c.try_ask("session.list", json!({"project_id": pid})).await;
    let (code, why) = none.unwrap_err();
    assert_eq!(code, wire_code(ErrorCode::Internal));
    assert!(why.contains("not a regular directory"), "{why}");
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
