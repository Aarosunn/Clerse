use crate::harness::{Env, WAIT, wire_code};
use clerse_protocol::{ErrorCode, Event};
use serde_json::json;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

#[tokio::test]
async fn a_turn_end_does_not_auto_describe_the_chat() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let nodes = c.nodes(pid).await;
    let r = &nodes[0].content;
    assert_eq!(r.description, None);
    assert_eq!(r.described_by, None);
    assert_eq!(r.title.as_deref(), Some("Hi"));
    assert_eq!(r.title_by, Some(clerse_protocol::Author::Agent));
    c.turn(a1, "more").await;
    let r = &c.nodes(pid).await[0].content;
    assert_eq!(r.description, None);
    assert_eq!(r.described_by, None);
}

#[tokio::test]
async fn chat_describe_runs_no_tools_aside_stores_agent_description_and_records_cost() {
    // `aside_A` cost 0.00034604 itself: its total, 0.0031064, includes the source session's.
    let env = Env::with_aside("model_haiku", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut other = env.client().await;
    other
        .call("events.subscribe", json!({"project_id": pid}))
        .await;

    let unknown = c.try_call("chat.describe", json!({"node_id": 999})).await;
    assert_eq!(unknown.unwrap_err().0, wire_code(ErrorCode::NotFound));
    let no_session = c.try_call("chat.describe", json!({"node_id": root})).await;
    let (code, msg) = no_session.unwrap_err();
    assert_eq!(code, wire_code(ErrorCode::BadRequest));
    assert!(msg.contains("nothing to describe yet"), "{msg}");

    let started = c
        .call(
            "turn.send",
            json!({"node_id": root, "prompt": "hi", "model": "haiku"}),
        )
        .await;
    let a1 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a1))
        .await;

    let expected = "Your first message was: \"Use your task list tool to write a 3-step plan \
for adding a README, then mark step 1 done and update the list. Do not run anything else.\"";

    let resp = c.call("chat.describe", json!({"node_id": a1})).await;
    assert_eq!(resp, json!({"description": expected}));

    other
        .wait_event(|e| {
            matches!(
                e,
                Event::NodeUpdated { node }
                    if node.id == root
                        && node.content.description.as_deref() == Some(expected)
                        && node.content.described_by == Some(clerse_protocol::Author::Agent)
            )
        })
        .await;

    let nodes = c.nodes(pid).await;
    assert_eq!(nodes[0].content.description.as_deref(), Some(expected));
    assert_eq!(
        nodes[0].content.described_by,
        Some(clerse_protocol::Author::Agent)
    );
    let asides = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(asides, json!([]));

    let log = env.log();
    let argvs: Vec<&str> = log
        .lines()
        .filter_map(|l| l.strip_prefix("argv "))
        .collect();
    assert_eq!(argvs.len(), 2, "{log}");
    let desc_argv = argvs[1];
    assert!(desc_argv.contains("--tools  "), "{desc_argv}");
    assert!(desc_argv.contains("--model haiku"), "{desc_argv}");
    assert!(!desc_argv.contains("--mcp-config"), "{desc_argv}");
    assert!(
        desc_argv.contains("--permission-mode manual"),
        "{desc_argv}"
    );
    assert!(
        desc_argv.contains("--permission-prompts none"),
        "{desc_argv}"
    );
    assert!(
        desc_argv.contains("--no-session-persistence"),
        "{desc_argv}"
    );
    assert!(desc_argv.contains("--resume "), "{desc_argv}");
    assert!(desc_argv.contains("--fork-session"), "{desc_argv}");
    assert!(
        !desc_argv.contains("--permission-prompt-tool"),
        "{desc_argv}"
    );
    let stdins: Vec<&str> = log
        .lines()
        .filter_map(|l| l.strip_prefix("stdin "))
        .collect();
    let desc_stdin = stdins
        .iter()
        .rev()
        .find(|l| l.contains("describing what this chat is about"))
        .unwrap_or_else(|| panic!("describe prompt missing from stdin log:\n{log}"));
    assert!(desc_stdin.contains("200 characters"), "{desc_stdin}");

    let cost: clerse_protocol::CostReport = serde_json::from_value(
        c.call("usage.cost", json!({"days": 7, "tz_offset_min": 0}))
            .await,
    )
    .unwrap();
    assert!((cost.total_usd - 0.000_346_04).abs() < 1e-9, "{cost:?}");
    assert_eq!(cost.by_chat.len(), 1);
    assert_eq!(cost.by_chat[0].root_node, root);
    assert!((cost.by_chat[0].usd - 0.000_346_04).abs() < 1e-9);

    c.call(
        "chat.update",
        json!({"node_id": root, "by": "owner", "description": "Owner text"}),
    )
    .await;
    let resp2 = c.call("chat.describe", json!({"node_id": root})).await;
    assert_eq!(resp2, json!({"description": expected}));
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes[0].content.description.as_deref(), Some(expected));
    assert_eq!(
        nodes[0].content.described_by,
        Some(clerse_protocol::Author::Agent)
    );
}

#[tokio::test]
async fn chat_describe_discards_a_reply_from_before_clear() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude");
    let pipe = dir.path().join("description.ndjson");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .await
            .unwrap()
            .success()
    );
    let extra = format!("FAKE_CLAUDE_ASIDE_FIXTURE='{}'", pipe.display());
    let env = Env::build(dir, &format!("{fixtures}/model_haiku.ndjson"), &extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "Plan the README").await;

    let mut answer = Command::new("sh")
        .args([
            "-c",
            "exec 3>\"$1\"; echo ready; read -r release; exec cat \"$2\" >&3",
            "sh",
        ])
        .arg(&pipe)
        .arg(format!("{fixtures}/aside_A.ndjson"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut ready = BufReader::new(answer.stdout.take().unwrap()).lines();
    let mut describing = env.client().await;
    let (result, ()) = tokio::join!(
        describing.try_call("chat.describe", json!({"node_id": reply})),
        async {
            let line = tokio::time::timeout(WAIT, ready.next_line()).await.unwrap();
            assert_eq!(line.unwrap().as_deref(), Some("ready"));
            let cleared = c.call("chat.clear", json!({"node_id": reply})).await;
            assert_eq!(cleared, json!({"node_id": root, "session_epoch": 1}));
            answer.stdin.take().unwrap().write_all(b"\n").await.unwrap();
            assert!(
                tokio::time::timeout(WAIT, answer.wait())
                    .await
                    .unwrap()
                    .unwrap()
                    .success()
            );
        }
    );

    let nodes = c.nodes(pid).await;
    let head = &nodes.iter().find(|node| node.id == root).unwrap().content;
    assert_eq!(
        (head.description.as_deref(), head.described_by),
        (None, None)
    );
    assert_eq!(result.unwrap_err().0, wire_code(ErrorCode::Busy));
}

#[tokio::test]
async fn chat_describe_failed_answer_leaves_description_unchanged() {
    let env = Env::with_aside("model_haiku", "api_error", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    c.call(
        "chat.update",
        json!({"node_id": root, "by": "owner", "description": "Keep me"}),
    )
    .await;

    let err = c.try_call("chat.describe", json!({"node_id": root})).await;
    assert_eq!(err.unwrap_err().0, wire_code(ErrorCode::Internal));

    let nodes = c.nodes(pid).await;
    assert_eq!(nodes[0].content.description.as_deref(), Some("Keep me"));
    assert_eq!(
        nodes[0].content.described_by,
        Some(clerse_protocol::Author::Owner)
    );
    assert_eq!(
        c.call("aside.list", json!({"project_id": pid})).await,
        json!([])
    );
}

#[tokio::test]
async fn an_automatic_title_given_back_is_bettered_again() {
    let env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "Please help me fix the timeout?").await;
    for (title, by) in [("Mine", "owner"), ("", "owner"), ("Please help", "agent")] {
        let named = json!({"node_id": root, "title": title, "by": by});
        c.call("chat.update", named).await;
    }
    c.turn(a1, "more").await;
    let nodes = c.nodes(pid).await;
    let head = &nodes.iter().find(|n| n.id == root).unwrap().content;
    assert_eq!(head.title_by, Some(clerse_protocol::Author::Agent));
    let title = head.title.as_deref().unwrap();
    assert!(title.starts_with("Fix the timeout"), "{title}");
}

#[tokio::test]
async fn auto_names_for_chat_and_branch_and_owner_rename_always_wins() {
    let env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    let a1 = c
        .turn(
            root,
            "Please help me fix the timeout handling in permissions.rs? Also check tests.",
        )
        .await;
    let nodes = c.nodes(pid).await;
    let r = nodes.iter().find(|n| n.id == root).unwrap();
    let title = r
        .content
        .title
        .as_deref()
        .expect("chat must get auto-title");
    assert!(title.chars().count() <= 46, "auto-title over 46: {title}");
    assert!(
        title.starts_with("Fix the timeout"),
        "polite prefix must be stripped and capitalized: {title}"
    );
    assert_eq!(r.content.title_by, Some(clerse_protocol::Author::Agent));

    assert_eq!(
        c.try_call(
            "chat.update",
            json!({"node_id": root, "title": "a".repeat(81), "by": "owner"})
        )
        .await
        .unwrap_err()
        .0,
        "bad_request"
    );
    c.call(
        "chat.update",
        json!({"node_id": root, "title": "My hand-picked title", "by": "owner"}),
    )
    .await;
    let a2 = c.turn(a1, "another turn after rename").await;
    let r = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == root)
        .unwrap();
    assert_eq!(r.content.title.as_deref(), Some("My hand-picked title"));
    assert_eq!(r.content.title_by, Some(clerse_protocol::Author::Owner));

    let b1 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a2}))
        .await["id"]
        .as_i64()
        .unwrap();
    let _b1_a = c
        .turn(
            b1,
            "Explore a separate timeout strategy for Bash versus Edit tools",
        )
        .await;
    let b1_node = c.nodes(pid).await.into_iter().find(|n| n.id == b1).unwrap();
    let btitle = b1_node
        .content
        .title
        .as_deref()
        .expect("branch must get auto-title");
    assert!(
        btitle.chars().count() <= 32,
        "branch auto-title over 32: {btitle}"
    );
    assert_eq!(
        b1_node.content.title_by,
        Some(clerse_protocol::Author::Agent)
    );

    c.call(
        "chat.update",
        json!({"node_id": b1, "title": "Bash timeout experiment", "by": "owner"}),
    )
    .await;
    let b1_node = c.nodes(pid).await.into_iter().find(|n| n.id == b1).unwrap();
    assert_eq!(
        b1_node.content.title.as_deref(),
        Some("Bash timeout experiment")
    );
    assert_eq!(
        b1_node.content.title_by,
        Some(clerse_protocol::Author::Owner)
    );
}

#[tokio::test]
async fn new_branch_gets_auto_description_from_first_message_while_chat_stays_undescribed() {
    let env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "Main chat question about timeouts").await;

    let r = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == root)
        .unwrap();
    assert_eq!(r.content.description, None);
    assert_eq!(r.content.described_by, None);

    assert_eq!(
        c.try_call(
            "chat.update",
            json!({"node_id": root, "description": "d".repeat(201), "by": "owner"})
        )
        .await
        .unwrap_err()
        .0,
        "bad_request"
    );

    let b1 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let _b1_a = c
        .turn(b1, "Try per-tool timeout overrides for shell commands")
        .await;
    let b1_node = c.nodes(pid).await.into_iter().find(|n| n.id == b1).unwrap();
    assert_eq!(
        b1_node.content.description.as_deref(),
        Some("Try per-tool timeout overrides for shell commands")
    );
    assert_eq!(
        b1_node.content.described_by,
        Some(clerse_protocol::Author::Agent)
    );
}
