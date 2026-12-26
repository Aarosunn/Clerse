use crate::harness::*;
use clerse_protocol::{Event, PROTOCOL};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

async fn asks_to_write(env: &Env) -> (Client, String) {
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.start(root, "write").await.unwrap();
    let asked = c.control_request().await;
    (c, asked.request_id)
}

fn yes(request: &str) -> Value {
    json!({"request_id": request, "decision": "allow"})
}

async fn pending(c: &mut Client) -> usize {
    let inbox = c.call("inbox.list", json!({})).await;
    inbox["pending"].as_array().unwrap().len()
}

async fn from_a_shell(socket: &Path, nested: bool, lines: &[Value]) -> Vec<Value> {
    let relay = env!("CARGO_BIN_EXE_clerse-daemon");
    let run = if nested {
        "\"$0\" agent-tools; :"
    } else {
        "exec \"$0\" agent-tools"
    };
    let mut child = Command::new("sh")
        .args(["-c", run, relay])
        .env("CLERSE_AGENT_SOCKET", socket)
        .env("CLERSE_AGENT_KEY", lines[0].to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut to = child.stdin.take().unwrap();
    let mut answers = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut heard = vec![];
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            to.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        }
        let answer = answers.next_line().await.unwrap().expect("an answer");
        heard.push(serde_json::from_str(&answer).unwrap());
    }
    heard
}

#[tokio::test]
async fn an_agents_shell_with_the_right_key_cannot_answer_its_own_card() {
    let env = Env::new("deny").await;
    let (mut c, request) = asks_to_write(&env).await;
    let socket = env.dir.path().join("run/clerse.sock");
    let lines = [
        json!({"id": 1, "method": "daemon.version", "params": {"key": env.key()}}),
        json!({"id": 2, "method": "permission.respond", "params": yes(&request)}),
    ];
    if !cfg!(target_os = "linux") {
        let answers = from_a_shell(&socket, false, &lines[..1]).await;
        assert!(answers[0]["result"].is_object(), "the key alone counts");
        return;
    }
    for nested in [false, true] {
        for answer in from_a_shell(&socket, nested, &lines).await {
            assert_eq!(answer["error"]["code"], "not_allowed", "{answer}");
            let why = answer["error"]["message"].as_str().unwrap();
            assert!(why.contains("started by an agent"), "{why}");
        }
    }
    assert_eq!(pending(&mut c).await, 1);
}

#[tokio::test]
async fn a_program_without_the_key_cannot_answer_a_card_and_hears_nothing() {
    let env = Env::new("deny").await;
    let (mut c, request) = asks_to_write(&env).await;
    let mut stranger = env.stranger().await;
    let refused = |answer: Result<Value, (String, String)>| answer.unwrap_err().0;
    let answer = stranger.try_ask("permission.respond", yes(&request)).await;
    assert_eq!(refused(answer), "not_allowed");
    let guess = json!({"key": "0".repeat(64)});
    let answer = stranger.try_ask("daemon.version", guess).await;
    assert_eq!(refused(answer), "not_allowed");
    let answer = stranger.try_ask("permission.respond", yes(&request)).await;
    assert_eq!(refused(answer), "not_allowed");
    assert_eq!(pending(&mut c).await, 1);
    c.call(
        "permission.respond",
        json!({"request_id": request, "decision": "deny"}),
    )
    .await;
    c.resolved().await;
    let is_over = |e: &Event| {
        let over = |running: &Option<i64>| running.is_none();
        matches!(e, Event::ProjectActivity { running_since, .. } if over(running_since))
    };
    c.wait_event(is_over).await;
    stranger
        .try_ask("project.list", json!({}))
        .await
        .unwrap_err();
    let open = json!({"key": env.key()});
    stranger.ask("daemon.version", open).await;
    stranger.ask("project.list", json!({})).await;
    assert!(
        stranger.events.is_empty(),
        "nor what was before it had the key"
    );
}

#[tokio::test]
async fn an_older_window_hears_that_the_daemon_is_newer_and_cannot_stop_it() {
    let env = Env::new("deny").await;
    let mut old = env.stranger().await;
    let v = old.ask("daemon.version", json!({})).await;
    assert_eq!(v["protocol"], PROTOCOL);
    const { assert!(PROTOCOL > 3) };
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    let stop = old.try_ask("daemon.stop", json!({"force": true})).await;
    assert_eq!(stop.unwrap_err().0, "not_allowed");
    env.client().await.call("project.list", json!({})).await;
}

#[tokio::test]
async fn each_start_has_a_key_of_its_own_which_ends_with_it() {
    let mut env = Env::new("deny").await;
    let first = env.key();
    env.restart().await;
    assert_ne!(env.key(), first);
    let mut c = env.stranger().await;
    let old = c.try_ask("daemon.version", json!({"key": first})).await;
    assert_eq!(old.unwrap_err().0, "not_allowed");
    let new = c.ask("daemon.version", json!({"key": env.key()})).await;
    assert_eq!(new["locked"], Value::Null);
    env.daemon.take().unwrap().shutdown().await;
    assert!(!env.dir.path().join("run/clerse.sock.key").exists());
}

#[tokio::test]
async fn a_file_in_the_place_of_the_key_stays_and_the_data_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let there = dir.path().join("clerse.sock.key");
    std::fs::write(&there, "somebody's own").unwrap();
    let config = || crate::startup::config(dir.path(), "clerse.sock", "clerse.db");
    let why = clerse_daemon::start(config()).await.err();
    let why = why.expect("must refuse").to_string();
    assert!(
        why.contains("clerse.sock.key") && why.contains("move it away"),
        "{why}"
    );
    assert_eq!(std::fs::read_to_string(&there).unwrap(), "somebody's own");
    assert!(!dir.path().join("clerse.db").exists());
    std::fs::remove_file(&there).unwrap();
    clerse_daemon::start(config())
        .await
        .unwrap()
        .shutdown()
        .await;
}
