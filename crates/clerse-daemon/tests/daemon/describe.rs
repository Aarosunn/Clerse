//! The names and descriptions a chat gets by itself.

use crate::harness::{Env, wire_code};
use clerse_protocol::{ErrorCode, Event};
use serde_json::json;

#[tokio::test]
async fn a_turn_end_does_not_auto_describe_the_chat() {
    // Owner ruling (2026-12-08, ADR 0014): only the user writes a description unless they ask
    // Claude via `chat.describe`; turn end never auto-writes a description or title.
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let nodes = c.nodes(pid).await;
    let r = &nodes[0].content;
    assert_eq!(r.description, None);
    assert_eq!(r.described_by, None);
    // P12: turn end sets the chat's short auto-title, while P13 keeps description unset.
    assert_eq!(r.title.as_deref(), Some("Hi"));
    assert_eq!(r.title_by, Some(clerse_protocol::Author::Agent));
    // A second reply still leaves description unset.
    c.turn(a1, "more").await;
    let r = &c.nodes(pid).await[0].content;
    assert_eq!(r.description, None);
    assert_eq!(r.described_by, None);
}

#[tokio::test]
async fn chat_describe_runs_no_tools_aside_stores_agent_description_and_records_cost() {
    // Replays recorded `model_haiku` (cost 0) for the turn and recorded `aside_A` for the one-shot
    // describe aside turn: its own cost is 0.00034604 (its total, 0.0031064, includes the source
    // session's).
    let env = Env::with_aside("model_haiku", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut other = env.client().await;
    other
        .call("events.subscribe", json!({"project_id": pid}))
        .await;

    // Unknown node and a chat with no turns/session yet return typed errors.
    let unknown = c.try_call("chat.describe", json!({"node_id": 999})).await;
    assert_eq!(unknown.unwrap_err().0, wire_code(ErrorCode::NotFound));
    let no_session = c.try_call("chat.describe", json!({"node_id": root})).await;
    let (code, msg) = no_session.unwrap_err();
    assert_eq!(code, wire_code(ErrorCode::BadRequest));
    assert!(msg.contains("nothing to describe yet"), "{msg}");

    // Run one turn with an explicit model so we verify the chat's model reaches the aside command.
    let started = c
        .call(
            "turn.send",
            json!({"node_id": root, "prompt": "hi", "model": "haiku"}),
        )
        .await;
    let a1 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a1))
        .await;

    // `aside_A.ndjson` returns this 163-char sentence (within MAX = 200).
    let expected = "Your first message was: \"Use your task list tool to write a 3-step plan \
for adding a README, then mark step 1 done and update the list. Do not run anything else.\"";

    // Any node in the chat (here the assistant reply `a1`) resolves to the chat's root.
    let resp = c.call("chat.describe", json!({"node_id": a1})).await;
    assert_eq!(resp, json!({"description": expected}));

    // Other subscribed clients receive the existing `node_updated` event with `described_by: agent`.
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

    // Stored on the root node, NOT shown in btw history (`aside.list`).
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes[0].content.description.as_deref(), Some(expected));
    assert_eq!(
        nodes[0].content.described_by,
        Some(clerse_protocol::Author::Agent)
    );
    let asides = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(asides, json!([]));

    // Inspect fake-claude's log: second spawn is the describe aside (no tools, chat's model,
    // no permission bridge, no session persistence, forked resume, fixed prompt on stdin).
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

    // Costs are recorded like an aside's and rolled up into `usage.cost`.
    let cost: clerse_protocol::CostReport = serde_json::from_value(
        c.call("usage.cost", json!({"days": 7, "tz_offset_min": 0}))
            .await,
    )
    .unwrap();
    assert!((cost.total_usd - 0.000_346_04).abs() < 1e-9, "{cost:?}");
    assert_eq!(cost.by_chat.len(), 1);
    assert_eq!(cost.by_chat[0].root_node, root);
    assert!((cost.by_chat[0].usd - 0.000_346_04).abs() < 1e-9);

    // Explicit `chat.describe` ("Let Claude write it") replaces a prior owner description.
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

/// What the app sends to undo a rename: the title is the daemon's again, to better at a turn's end.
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

    // 1. Chat with a polite prefix + long prompt gets refined short auto-title (<= 46 chars).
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

    // 2. Owner rename (limit 80) always wins over subsequent turns.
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

    // 3. Branch gets auto-named from its first message (<= 32 chars), and owner can rename it.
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

    // Owner rename on branch head works and sticks.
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

    // Root chat stays undescribed unless owner writes it or asks chat.describe.
    let r = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == root)
        .unwrap();
    assert_eq!(r.content.description, None);
    assert_eq!(r.content.described_by, None);

    // Description limit is 200 characters.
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

    // New branch automatically gets a description (<= 200 chars) from its first message.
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
