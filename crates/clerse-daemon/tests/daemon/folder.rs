//! A folder's own Claude settings: what `folder.*` answers and keeps (ADR 0032).

use crate::harness::*;
use clerse_protocol::*;
use serde_json::{Value, json};
use std::path::Path;

/// Gives `folder` one hook of its own.
fn add_hook(folder: &Path) {
    std::fs::create_dir_all(folder.join(".claude")).unwrap();
    let hook = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "make x"}]}]}});
    std::fs::write(folder.join(".claude/settings.json"), hook.to_string()).unwrap();
}

#[tokio::test]
async fn an_answer_is_kept_per_folder_told_to_every_client_and_can_be_changed() {
    let mut env = Env::new("allow").await;
    add_hook(&env.proj());
    let other = env.dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let p2 = c.call("project.add", json!({"path": other})).await["id"].clone();
    let mut watcher = env.client().await;

    let r = c.call("folder.get", json!({"project_id": pid})).await;
    assert_eq!(r.get("claude"), None);
    assert_eq!(r["found"][0]["text"], "make x");
    assert_eq!(c.call("folder.list", json!({})).await, json!([]));

    for answer in ["yes", "no"] {
        let r = c
            .call(
                "folder.answer",
                json!({"project_id": pid, "claude": answer}),
            )
            .await;
        assert_eq!(r["claude"], answer);
        let told = watcher
            .wait_event(|e| matches!(e, Event::FolderAnswered(_)))
            .await;
        let told = serde_json::to_value(told).unwrap();
        assert_eq!(
            (&told["project_id"], &told["claude"]),
            (&json!(pid), &json!(answer))
        );
    }

    env.restart().await;
    let mut c = env.client().await;
    let kept = json!([{"project_id": pid, "claude": "no"}]);
    assert_eq!(c.call("folder.list", json!({})).await, kept);
    let r = c.call("folder.get", json!({"project_id": p2})).await;
    assert_eq!((r.get("claude"), &r["files"]), (None, &json!([])));
}

#[tokio::test]
async fn an_answer_cannot_be_forged_or_given_for_no_folder() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let raw = json!({"scope": format!("project:{pid}"), "key": "folder_claude", "value": "yes"});
    let refused = [
        ("settings.set", raw, "bad_request"),
        ("folder.get", json!({"project_id": 99}), "not_found"),
        (
            "folder.answer",
            json!({"project_id": 99, "claude": "yes"}),
            "not_found",
        ),
    ];
    for (method, params, code) in refused {
        let e = c.try_call(method, params).await.unwrap_err();
        assert_eq!(e.0, code, "{method}: {}", e.1);
    }
    let list: Value = c.call("folder.list", json!({})).await;
    assert_eq!(list, json!([]));
}

const NO_FLAGS: &str = "--setting-sources user";

/// The command lines of every process so far.
fn processes(env: &Env) -> Vec<String> {
    let log = env.log();
    let argv = log.lines().filter(|l| l.starts_with("argv "));
    argv.map(str::to_owned).collect()
}

async fn answer(c: &mut Client, pid: i64, claude: &str) {
    let params = json!({"project_id": pid, "claude": claude});
    c.call("folder.answer", params).await;
}

#[tokio::test]
async fn a_send_waits_for_the_answer_and_leaves_no_trace() {
    let env = Env::new("allow").await;
    add_hook(&env.proj());
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let before = c.nodes(pid).await;

    // Twice: the first refusal must not leave the chat busy.
    for _ in 0..2 {
        let send = json!({"node_id": root, "prompt": "go"});
        let e = c.try_call("turn.send", send).await.unwrap_err();
        assert_eq!(e.0, "folder_question", "{}", e.1);
    }
    assert_eq!(c.nodes(pid).await, before);
    assert_eq!(processes(&env), [""; 0]);

    // Without --add-dir, "yes" is the command line of a folder with nothing to ask.
    answer(&mut c, pid, "yes").await;
    let reply = c.turn(root, "go").await;
    let all = processes(&env);
    assert_eq!(all.len(), 1);
    assert!(!all[0].contains("--setting-sources") && !all[0].contains("--add-dir"));

    // The other answer needs another process, for a message and for a retry.
    answer(&mut c, pid, "no").await;
    c.turn(reply, "again").await;
    let all = processes(&env);
    assert_eq!(all.len(), 2, "the parked process has the old answer");
    let folder = format!("--add-dir {} {NO_FLAGS}", env.proj().display());
    assert!(all[1].contains(&folder), "{}", all[1]);
}

#[tokio::test]
async fn a_retry_asks_too_when_the_files_come_later() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "go").await;
    std::fs::write(env.proj().join(".mcp.json"), "{}").unwrap();
    let retry = c.try_call("turn.resend", json!({"node_id": root})).await;
    assert_eq!(retry.unwrap_err().0, "folder_question");
}

#[tokio::test]
async fn a_side_question_never_asks_and_runs_as_no() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    add_hook(&env.proj());

    for (claude, left_out) in [(None, true), (Some("yes"), false), (Some("no"), true)] {
        if let Some(claude) = claude {
            answer(&mut c, pid, claude).await;
        }
        let before = processes(&env).len();
        c.call("aside.ask", json!({"node_id": reply, "prompt": "why?"}))
            .await;
        c.wait_event(
            |e| matches!(e, Event::AsideUpdated { aside } if aside.status != NodeStatus::Streaming),
        )
        .await;
        let all = processes(&env);
        assert!(all.len() > before);
        for argv in &all[before..] {
            assert_eq!(argv.contains(NO_FLAGS), left_out, "{claude:?}: {argv}");
        }
    }
}
