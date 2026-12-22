//! Codex chats end to end: real socket, real SQLite, `clerse-fake-codex` replaying what the real one
//! said.

use crate::harness::*;
use clerse_protocol::{
    Account, Allow, EndReason, Event, Node, NodeStatus, PermissionOutcome, ToolKind,
};
use serde_json::{Value, json};
use std::ops::RangeInclusive;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Lines of a recording (from 0).
fn recorded(name: &str, lines: RangeInclusive<usize>) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../dev/fixtures/codex/{name}.jsonl"));
    let text = std::fs::read_to_string(path).unwrap();
    let all: Vec<Value> = (text.lines())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    all[lines].to_vec()
}

/// Of `approvals-edit`: the start of the process and of a thread, and four of its turns.
const START: RangeInclusive<usize> = 0..=4;
const SAYS_PINEAPPLE: RangeInclusive<usize> = 5..=20;
const LISTS_FILES: RangeInclusive<usize> = 21..=38;
const ASKS_AND_IS_DENIED: RangeInclusive<usize> = 61..=84;
const EDITS_A_FILE: RangeInclusive<usize> = 85..=103;

fn script(parts: &[RangeInclusive<usize>]) -> Vec<Value> {
    (parts.iter())
        .flat_map(|lines| recorded("approvals-edit", lines.clone()))
        .collect()
}

/// A daemon with a Codex account whose CLI plays a script.
struct Chat {
    env: Env,
    c: Client,
    account: i64,
    project: i64,
    /// The draft of an empty chat.
    root: i64,
}

/// A `codex` in the folder of `env` that plays `script`.
fn codex_bin(env: &Env, script: &[Value]) -> PathBuf {
    let dir = env.dir.path();
    let lines: String = script.iter().map(|e| format!("{e}\n")).collect();
    std::fs::write(dir.join("codex.jsonl"), lines).unwrap();
    let bin = dir.join("codex.sh");
    let text = format!(
        "#!/bin/sh\nFAKE_CODEX_LOG='{0}/codex.log' FAKE_CODEX_FIXTURE='{0}/codex.jsonl' exec '{1}' \"$@\"\n",
        dir.display(),
        env!("CARGO_BIN_EXE_clerse-fake-codex"),
    );
    std::fs::write(&bin, text).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

async fn chat(script: &[Value]) -> Chat {
    let env = Env::new("allow").await;
    let bin = codex_bin(&env, script);
    let mut c = env.client().await;
    let account = json!({ "driver": "codex", "name": "Codex", "bin": bin });
    let account = c.call("account.add", account).await["id"].as_i64().unwrap();
    let (project, root) = c.setup(&env.proj()).await;
    Chat {
        env,
        c,
        account,
        project,
        root,
    }
}

impl Chat {
    fn log(&self) -> String {
        std::fs::read_to_string(self.env.dir.path().join("codex.log")).unwrap_or_default()
    }

    /// The params of every request with this method that Codex got.
    fn sent(&self, method: &str) -> Vec<Value> {
        (self.log().lines())
            .filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("stdin ")?).ok())
            .filter(|m| m["method"] == method)
            .map(|mut m| m["params"].take())
            .collect()
    }

    /// Sends the first message on the Codex account; returns the reply's id.
    async fn start(&mut self) -> i64 {
        let send = json!({ "node_id": self.root, "prompt": "hi", "account_id": self.account });
        let started = self.c.call("turn.send", send).await;
        started["assistant_node"]["id"].as_i64().unwrap()
    }

    async fn node(&mut self, id: i64) -> Node {
        let nodes = self.c.nodes(self.project).await;
        nodes.into_iter().find(|n| n.id == id).unwrap()
    }
}

#[tokio::test]
async fn a_codex_turn_is_stored() {
    let mut script = script(&[START, LISTS_FILES, EDITS_A_FILE]);
    script.extend(recorded("models-limits", 3..=4));
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    chat.c.finished(first).await;
    let second = chat.c.turn(first, "now edit it").await;

    let node = chat.node(first).await;
    assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
    let content = &node.content;
    assert_eq!(content.text, "notes.txt");
    assert_eq!(content.model.as_deref(), Some("gpt-6-luna"));
    let list = &content.tools[0];
    assert_eq!((list.kind, &list.name[..]), (ToolKind::Search, "shell"));
    assert_eq!(list.result.as_deref(), Some("notes.txt\n"));
    assert!(content.usage.as_ref().unwrap().total() > 0);
    assert_eq!(content.cost_usd, None, "Codex names no price");
    let full = chat
        .c
        .call("context.usage", json!({ "node_id": first }))
        .await;
    assert!(full["total_tokens"].as_u64().unwrap() > 0, "{full}");
    assert_eq!(full["max_tokens"], 258_400);

    let node = chat.node(second).await;
    assert_eq!(node.content.text, "done");
    let edit = &node.content.tools[0];
    assert_eq!(edit.kind, ToolKind::Edit);
    let lines = &edit.files[0].hunks[0].lines;
    assert_eq!(lines, &[" alpha", "-beta", "+BETA", " gamma"]);

    // One thread for both, in the project's folder, with no more rights than the mode has.
    let threads = chat.sent("thread/start");
    assert_eq!((threads.len(), chat.sent("thread/fork").len()), (1, 0));
    assert_eq!(threads[0]["cwd"], json!(chat.env.proj()));
    assert_eq!(
        threads[0]["sandbox"], "read-only",
        "or the folder is marked"
    );
    let rights = &chat.sent("thread/settings/update")[0]["sandboxPolicy"];
    assert_eq!(rights["type"], "workspaceWrite");
    assert_eq!(rights["networkAccess"], false);
    let turns = chat.sent("turn/start");
    assert_eq!(
        turns[1]["input"],
        json!([{ "type": "text", "text": "now edit it" }])
    );
    assert!(turns.iter().all(|t| t.get("sandboxPolicy").is_none()));

    // The account knows its CLI and its models now.
    let accounts = chat.c.call("account.list", json!({})).await;
    let accounts: Vec<Account> = serde_json::from_value(accounts).unwrap();
    let codex = accounts.last().unwrap();
    assert!(codex.cli_version.is_some());
    assert_eq!(codex.models.len(), 9);
    assert_eq!(codex.models[0].name, "GPT-6.3-Astra");
    assert_eq!(codex.models[0].efforts[0], "low");
}

#[tokio::test]
async fn other_rights_than_asked_send_nothing() {
    let mut script = script(&[START]);
    let thread = script[4]["msg"]["result"]["thread"]["id"].clone();
    let settings = json!({
        "cwd": "/p",
        "environments": [{ "cwd": "/p", "runtimeWorkspaceRoots": ["/p"] }],
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "sandboxPolicy": { "type": "dangerFullAccess" },
    });
    let updated = json!({ "threadId": thread, "threadSettings": settings });
    for (dir, msg) in [
        (
            "send",
            json!({ "id": 90, "method": "thread/settings/update" }),
        ),
        ("recv", json!({ "id": 90, "result": {} })),
        (
            "recv",
            json!({ "method": "thread/settings/updated", "params": updated }),
        ),
    ] {
        script.push(json!({ "dir": dir, "msg": msg }));
    }
    let mut chat = chat(&script).await;
    let reply = chat.start().await;
    chat.c.finished(reply).await;
    let content = chat.node(reply).await.content;
    assert_eq!(content.end, Some(EndReason::CliError));
    let why = content.error.unwrap();
    assert!(
        why.contains("other rights") && why.contains("nothing was sent"),
        "{why}"
    );
    assert_eq!(chat.sent("thread/start").len(), 1);
    assert!(chat.sent("turn/start").is_empty());
}

/// The thread of the old mode ends when the mode changes (ADR 0013), and its process goes on for the
/// other chats of the login.
#[tokio::test]
async fn a_mode_change_opens_a_new_thread_in_the_same_process() {
    let other = Value::Array(script(&[START, SAYS_PINEAPPLE])).to_string();
    let other = other
        .replace("000000000001", "0000000000a1")
        .replace("000000000002", "0000000000a2");
    let mut all: Vec<Value> = serde_json::from_str(&other).unwrap();
    all.extend(script(&[3..=4, SAYS_PINEAPPLE]));
    let mut fork = recorded("fork", 3..=33);
    let rights = &mut fork[1]["msg"]["result"];
    rights["sandbox"] = json!({ "type": "dangerFullAccess" });
    rights["approvalPolicy"] = json!("never");
    all.extend(fork);
    let mut chat = chat(&all).await;
    let folder = chat.env.dir.path().join("other");
    std::fs::create_dir(&folder).unwrap();
    let (_, root) = chat.c.setup(&folder).await;
    let account = json!({ "account_id": chat.account });
    chat.c.turn_with(root, "hi", account).await;
    // `setup` follows the events of its project only.
    let project = json!({ "project_id": chat.project });
    chat.c.call("events.subscribe", project).await;

    let first = chat.start().await;
    chat.c.finished(first).await;
    let bypass = json!({ "node_id": first, "mode": "bypass" });
    chat.c.call("chat.set_mode", bypass).await;
    let second = chat.c.turn(first, "again").await;
    let (first, second) = (chat.node(first).await, chat.node(second).await);
    assert!(second.content.text.starts_with("PINEAPPLE"));
    assert_ne!(second.claude_session_id, first.claude_session_id);

    assert_eq!(chat.log().matches("argv app-server").count(), 1);
    assert_eq!(chat.sent("thread/start").len(), 2);
    let forks = chat.sent("thread/fork");
    assert_eq!(forks.len(), 1);
    assert_eq!(json!(first.claude_session_id), forks[0]["threadId"]);
    assert_eq!(
        forks[0]["lastTurnId"],
        "00000000-0000-0000-0000-000000000002"
    );
    assert_eq!(forks[0]["sandbox"], "danger-full-access");
    assert_eq!(forks[0]["approvalPolicy"], "never");
    // The widening of the chats in Auto is no part of it.
    for update in chat.sent("thread/settings/update") {
        assert_ne!(update["threadId"], json!(second.claude_session_id));
    }
}

#[tokio::test]
async fn a_codex_ask_cannot_be_allowed_yet() {
    let mut chat = chat(&script(&[START, ASKS_AND_IS_DENIED])).await;
    let reply = chat.start().await;
    let asked = chat.c.control_request().await;
    assert_eq!((asked.allow, asked.kind), (Allow::No, ToolKind::Command));
    let command = "/usr/bin/zsh -lc 'touch ../outside/b'";
    assert_eq!(asked.input["command"], command, "as Codex wrote it");
    for decision in ["allow", "allow_always"] {
        let answer = json!({ "request_id": asked.request_id, "decision": decision });
        let refused = chat.c.try_call("permission.respond", answer).await;
        assert_eq!(refused.unwrap_err().0, "bad_request");
    }
    assert!(!chat.log().contains("\"decision\""), "Codex still waits");
    let answer = json!({ "request_id": asked.request_id, "decision": "deny" });
    chat.c.call("permission.respond", answer).await;
    chat.c.finished(reply).await;
    let node = chat.node(reply).await;
    assert_eq!(node.content.text, "Refused.");
    let tool = &node.content.tools[0];
    let permission = tool.permission.as_ref().unwrap();
    assert_eq!(permission.outcome, PermissionOutcome::Denied);
    assert_eq!(
        (tool.result.as_deref(), tool.is_error),
        (Some("declined"), true)
    );
    let log = chat.log();
    assert!(log.contains("\"decision\":\"decline\"") && !log.contains("\"accept"));
}

#[tokio::test]
async fn a_side_question_does_not_reach_codex_yet() {
    let mut chat = chat(&script(&[START, SAYS_PINEAPPLE])).await;
    let reply = chat.start().await;
    chat.c.finished(reply).await;
    let ask = json!({ "node_id": reply, "prompt": "why?" });
    let id = chat.c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    let aside = chat.c.aside_done(id).await;
    assert_eq!(aside["status"], "error");
    let why = aside["content"]["error"].as_str().unwrap();
    assert!(why.contains("do not work with Codex yet"), "{why}");
    assert_eq!(chat.sent("turn/start").len(), 1);
}

/// Runs itself again with keys in the environment, which a test cannot set for itself.
#[tokio::test]
async fn keys_in_the_daemons_environment_do_not_reach_a_codex_chat() {
    let keys = [
        "OPENAI_API_KEY",
        "OPENAI_BASE_URL",
        "CODEX_ACCESS_TOKEN",
        "CLERSE_SOCKET",
    ];
    if std::env::var_os(keys[0]).is_none_or(|v| v != "from-the-test") {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args([
            "--exact",
            "codex_chats::keys_in_the_daemons_environment_do_not_reach_a_codex_chat",
        ]);
        let output = again.envs(keys.map(|k| (k, "from-the-test"))).output();
        let output = output.unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    let mut chat = chat(&script(&[START, SAYS_PINEAPPLE])).await;
    let reply = chat.start().await;
    chat.c.finished(reply).await;
    assert_eq!(chat.node(reply).await.content.text, "PINEAPPLE");
    let log = chat.log();
    let env = log.lines().find(|l| l.starts_with("env")).unwrap();
    assert_eq!(env.trim(), "env");
}

#[tokio::test]
async fn a_codex_on_this_computer_gets_one_account_by_itself() {
    let mut env = Env::new("allow").await;
    let bin = codex_bin(&env, &script(&[START, SAYS_PINEAPPLE]));
    env.codex_bin = Some(bin);
    for _ in 0..2 {
        env.restart().await;
        let mut c = env.client().await;
        let accounts = c.call("account.list", json!({})).await;
        let accounts: Vec<Account> = serde_json::from_value(accounts).unwrap();
        let names: Vec<_> = accounts.iter().map(|a| &a.name[..]).collect();
        assert_eq!(names, ["Claude", "Codex"]);
        assert_eq!(accounts[1].bin, None, "it follows an update of Codex");
    }
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let (_, reply) = c.turn_with(root, "hi", json!({ "account_id": 2 })).await;
    let nodes = c.nodes(pid).await;
    let text = &nodes.iter().find(|n| n.id == reply).unwrap().content.text;
    assert_eq!(text, "PINEAPPLE");
    let old = env.dir.path().join("data/tmp/codex-image-1-1.png");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "left by a daemon that was killed").unwrap();
    drop(c);
    env.restart().await;
    assert!(!old.exists());
}

#[tokio::test]
async fn an_image_is_there_while_its_turn_runs() {
    let mut chat = chat(&script(&[START, ASKS_AND_IS_DENIED])).await;
    let image =
        json!({ "kind": "image", "name": "a.png", "media_type": "image/png", "data": PNG_B64 });
    let send = json!({ "node_id": chat.root, "prompt": "hi", "account_id": chat.account,
        "attachments": [image] });
    let started = chat.c.call("turn.send", send).await;
    let asked = chat.c.control_request().await;
    let input = &chat.sent("turn/start")[0]["input"];
    assert_eq!(input[0]["type"], "localImage");
    assert_eq!(input[1], json!({ "type": "text", "text": "hi" }));
    let path = PathBuf::from(input[0]["path"].as_str().unwrap());
    assert!(path.starts_with(chat.env.dir.path().join("data/tmp")) && path.exists());
    let answer = json!({ "request_id": asked.request_id, "decision": "deny" });
    chat.c.call("permission.respond", answer).await;
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    let ended = chat.c.finished(reply).await;
    assert!(matches!(ended, Event::Result { .. }), "{ended:?}");
    assert!(!path.exists());
}
