//! Chat and workspace metadata: names, descriptions, archive, collections, what a reply shows,
//! canvas layout, closing and deleting.

use crate::harness::{Client, Env, two_turns, wire_code};
use clerse_protocol::{EndReason, ErrorCode, Event, Node};
use serde_json::{Value, json};

fn chat(node_id: i64, extra: Value) -> Value {
    let mut p = json!({"node_id": node_id, "by": "owner"});
    p.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    p
}

#[tokio::test]
async fn owner_text_beats_the_agent_and_the_agent_never_fails() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    // Agent writes first; the owner replaces it; a later agent write changes nothing.
    let n = c
        .call(
            "chat.update",
            chat(
                root,
                json!({"by": "agent", "title": "Agent title", "description": "Agent text"}),
            ),
        )
        .await;
    assert_eq!(n["content"]["title"], "Agent title");
    assert_eq!(n["content"]["title_by"], "agent");
    c.call(
        "chat.update",
        chat(root, json!({"title": " Mine ", "description": "My text"})),
    )
    .await;
    let n = c
        .call(
            "chat.update",
            chat(
                root,
                json!({"by": "agent", "title": "Again", "description": "Again"}),
            ),
        )
        .await;
    assert_eq!(n["content"]["title"], "Mine");
    assert_eq!(n["content"]["description"], "My text");
    assert_eq!(n["content"]["described_by"], "owner");
    // The owner clearing the title hands it back: the agent may write again.
    c.call("chat.update", chat(root, json!({"title": ""})))
        .await;
    let n = c
        .call(
            "chat.update",
            chat(root, json!({"by": "agent", "title": "Later"})),
        )
        .await;
    assert_eq!(
        (
            n["content"]["title"].as_str(),
            n["content"]["title_by"].as_str()
        ),
        (Some("Later"), Some("agent"))
    );
    // It is stored on the root node: node.list shows it.
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes[0].content.description.as_deref(), Some("My text"));
}

#[tokio::test]
async fn chat_update_checks_its_input_and_announces_changes() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let unknown = c
        .try_call("chat.update", chat(999, json!({"title": "x"})))
        .await;
    assert_eq!(unknown.unwrap_err().0, "not_found");
    let not_root = c
        .try_call("chat.update", chat(a1, json!({"title": "x"})))
        .await;
    assert_eq!(not_root.unwrap_err().0, "bad_request");
    let long = "x".repeat(121);
    let too_long = c
        .try_call("chat.update", chat(root, json!({"title": long})))
        .await;
    assert_eq!(too_long.unwrap_err().0, "bad_request");
    let agent_collection = c
        .try_call(
            "chat.update",
            chat(root, json!({"by": "agent", "collection": "Work"})),
        )
        .await;
    assert_eq!(agent_collection.unwrap_err().0, "bad_request");
    // A change emits node_updated; the same change again emits nothing.
    c.call("chat.update", chat(root, json!({"collection": " Work "})))
        .await;
    let e = c
        .wait_event(|e| {
            matches!(e, Event::NodeUpdated { node }
                if node.id == root && node.content.collection.is_some())
        })
        .await;
    let Event::NodeUpdated { node } = e else {
        unreachable!()
    };
    assert_eq!(node.content.collection.as_deref(), Some("Work"));
    c.events.clear();
    c.call("chat.update", chat(root, json!({"collection": "Work"})))
        .await;
    c.call("settings.get", json!({"scope": "global", "key": "x"}))
        .await;
    assert!(
        !c.events
            .iter()
            .any(|e| matches!(e, Event::NodeUpdated { node } if node.id == root)),
        "no change, no event"
    );
}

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

#[tokio::test]
async fn reply_hidden_flag_persists_emits_and_keeps_claude_history_unchanged() {
    let mut env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first question").await;
    let orig_text = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == a1)
        .unwrap()
        .content
        .text;
    assert!(!orig_text.is_empty());

    // User node is refused.
    assert_eq!(
        c.try_call("reply.update", json!({"node_id": root, "hidden": true}))
            .await
            .unwrap_err()
            .0,
        "bad_request"
    );

    // Hide the reply: returns updated node, emits node_updated, appears in node.list.
    let updated = c
        .call("reply.update", json!({"node_id": a1, "hidden": true}))
        .await;
    assert_eq!(updated["content"]["hidden"], true);
    assert_eq!(updated["content"]["text"], orig_text);
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == a1 && node.content.hidden),
    )
    .await;

    // Persists across daemon restart.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let a1_node = c.nodes(pid).await.into_iter().find(|n| n.id == a1).unwrap();
    assert!(a1_node.content.hidden);
    assert_eq!(a1_node.content.text, orig_text);

    // Unhide clears the flag and omits it on the wire.
    let unhidden = c
        .call("reply.update", json!({"node_id": a1, "hidden": false}))
        .await;
    assert!(unhidden["content"].get("hidden").is_none(), "{unhidden}");
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == a1 && !node.content.hidden),
    )
    .await;
}

#[tokio::test]
async fn reply_display_edit_sets_and_clears_without_changing_original_text() {
    let mut env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "question").await;
    let orig_text = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == a1)
        .unwrap()
        .content
        .text;

    // Set display_text: original text stays untouched.
    let edited = c
        .call(
            "reply.update",
            json!({"node_id": a1, "display_text": "  owner summary  "}),
        )
        .await;
    assert_eq!(edited["content"]["display_text"], "owner summary");
    assert_eq!(edited["content"]["text"], orig_text);
    c.wait_event(|e| {
        matches!(e, Event::NodeUpdated { node } if node.id == a1 && node.content.display_text.as_deref() == Some("owner summary"))
    })
    .await;

    // Persists across restart.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let a1_node = c.nodes(pid).await.into_iter().find(|n| n.id == a1).unwrap();
    assert_eq!(
        a1_node.content.display_text.as_deref(),
        Some("owner summary")
    );
    assert_eq!(a1_node.content.text, orig_text);

    // Clear display_text with empty string.
    let cleared = c
        .call("reply.update", json!({"node_id": a1, "display_text": ""}))
        .await;
    assert!(
        cleared["content"].get("display_text").is_none(),
        "{cleared}"
    );
    assert_eq!(cleared["content"]["text"], orig_text);
    c.wait_event(|e| {
        matches!(e, Event::NodeUpdated { node } if node.id == a1 && node.content.display_text.is_none())
    })
    .await;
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

// ---------- archive and collections ----------

#[tokio::test]
async fn archiving_a_chat_is_soft_and_a_stale_trashed_reads_as_archived() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    let n = c
        .call("chat.update", chat(root, json!({"state": "archived"})))
        .await;
    assert_eq!(n["content"]["state"], "archived");
    // Nothing is removed from the DAG; restoring makes it active (the field is omitted).
    assert_eq!(c.nodes(pid).await.len(), 2);
    let n = c
        .call("chat.update", chat(root, json!({"state": "active"})))
        .await;
    assert!(n["content"].get("state").is_none(), "{n}");
    // An old client's "trashed" archives.
    let n = c
        .call("chat.update", chat(root, json!({"state": "trashed"})))
        .await;
    assert_eq!(n["content"]["state"], "archived");
}

#[tokio::test]
async fn project_update_collects_and_archives_softly() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let side = c.call("collection.add", json!({"name": "Side"})).await["id"].clone();
    let p = c
        .call(
            "project.update",
            json!({"project_id": pid, "collection_id": side}),
        )
        .await;
    assert_eq!(p["collection_id"], side);
    c.wait_event(|e| {
        matches!(e, Event::ProjectUpdated { project }
            if project.id == pid && json!(project.collection_id) == side)
    })
    .await;
    let p = c
        .call(
            "project.update",
            json!({"project_id": pid, "state": "archived"}),
        )
        .await;
    assert_eq!(p["state"], "archived");
    // Still listed (the Hub's Archive shows it); the row and its chats are still there.
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["state"], "archived");
    assert_eq!(c.nodes(pid).await.len(), 1);
    // Survives a restart; restoring makes it active again.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(listed[0]["state"], "archived");
    assert_eq!(listed[0]["collection_id"], side);
    // Active and back in the Inbox: both are defaults, so both leave the wire.
    let p = c
        .call(
            "project.update",
            json!({"project_id": pid, "state": "active", "collection_id": clerse_protocol::INBOX}),
        )
        .await;
    assert!(p.get("state").is_none() && p.get("collection_id").is_none());
    assert_eq!(
        c.call("project.list", json!({}))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let unknown = c
        .try_call(
            "project.update",
            json!({"project_id": 99, "state": "archived"}),
        )
        .await;
    assert_eq!(unknown.unwrap_err().0, "not_found");
}

/// H5: a message sent in an archived canvas brings it back to Recent in its
/// collection, at the request: a send refused as busy restores it too, a malformed one does not.
#[tokio::test]
async fn sending_in_an_archived_canvas_restores_it() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let side = c.call("collection.add", json!({"name": "Side"})).await["id"].clone();
    c.call(
        "project.update",
        json!({"project_id": pid, "collection_id": side}),
    )
    .await;
    // A turn holds the chat, then the canvas is archived.
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "project.update",
        json!({"project_id": pid, "state": "archived"}),
    )
    .await;

    // Malformed (the root is a sent user message now; busy is the answer that wins, as in
    // `two_chats_stream_at_once_and_one_chat_twice_is_busy`): still archived.
    let bad = c
        .try_call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    assert_eq!(bad.unwrap_err().0, "busy");
    assert_eq!(
        c.call("project.list", json!({})).await[0]["state"],
        "archived"
    );

    // Busy, but a send: restored, collection kept.
    let busy = c
        .try_call("turn.send", json!({"node_id": req.node_id, "prompt": "hi"}))
        .await;
    assert_eq!(busy.unwrap_err().0, "busy");
    c.wait_event(|e| {
        matches!(e, Event::ProjectUpdated { project }
            if project.id == pid && project.state == clerse_protocol::ItemState::Active)
    })
    .await;
    let listed = c.call("project.list", json!({})).await;
    assert!(listed[0].get("state").is_none(), "active: {listed}");
    assert_eq!(listed[0]["collection_id"], side);
    // Stamped, so the Hub's Recent puts it on top though the refused send made no node.
    assert!(listed[0]["restored_at"].is_i64(), "{listed}");

    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;

    // Idle and accepted: a send from the reply restores it, and so does a resend of the sent
    // message; a resend of the reply (not a sent user message) does not.
    let reply = req.node_id;
    for (method, params) in [
        ("turn.send", json!({"node_id": reply, "prompt": "again"})),
        ("turn.resend", json!({"node_id": root})),
    ] {
        c.call(
            "project.update",
            json!({"project_id": pid, "state": "archived"}),
        )
        .await;
        let wrong = c.try_call("turn.resend", json!({"node_id": reply})).await;
        assert_eq!(wrong.unwrap_err().0, "bad_request");
        assert_eq!(
            c.call("project.list", json!({})).await[0]["state"],
            "archived",
            "{method}"
        );
        let started = c.call(method, params).await;
        let aid = started["assistant_node"]["id"].as_i64().unwrap();
        let listed = c.call("project.list", json!({})).await;
        assert!(listed[0].get("state").is_none(), "{method}: {listed}");
        assert_eq!(listed[0]["collection_id"], side);
        let req = c.control_request().await;
        c.call(
            "permission.respond",
            json!({"request_id": req.request_id, "decision": "deny"}),
        )
        .await;
        c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
            .await;
    }
}

/// The workspaces of each `project_updated` up to the next `collections_updated`, in order.
async fn updated_until_list_change(c: &mut Client) -> Vec<i64> {
    let mut ids = vec![];
    loop {
        let e = c
            .wait_event(|e| {
                matches!(
                    e,
                    Event::ProjectUpdated { .. } | Event::CollectionsUpdated { .. }
                )
            })
            .await;
        match e {
            Event::ProjectUpdated { project } => ids.push(project.id),
            Event::CollectionsUpdated { .. } => return ids,
            _ => unreachable!(),
        }
    }
}

/// H4a: the Hub's marked canvases move and archive in one call. Its answer and its events (one
/// per workspace that changed, in order); a refused call sends none.
#[tokio::test]
async fn project_update_many_answers_each_and_announces_only_the_changed() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (a, _) = c.setup(&env.proj()).await;
    let mut ids = vec![];
    for name in ["b", "d"] {
        let dir = env.dir.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        let p = c.call("project.add", json!({"path": dir})).await;
        ids.push(p["id"].as_i64().unwrap());
    }
    let (b, d) = (ids[0], ids[1]);
    let work = c.call("collection.add", json!({"name": "Work"})).await["id"].clone();
    // (The three new workspaces and the collection's own list change come first.)
    assert_eq!(updated_until_list_change(&mut c).await, [a, b, d]);
    let done = c
        .call(
            "project.update_many",
            json!({"updates": [
                {"project_id": a, "collection_id": work},
                {"project_id": b, "collection_id": work, "state": "archived"},
                {"project_id": d, "state": "active"},
            ]}),
        )
        .await;
    assert_eq!(
        (&done[0]["collection_id"], &done[1]["state"], &done[2]["id"]),
        (&work, &json!("archived"), &json!(d))
    );
    assert!(done[2].get("state").is_none(), "{done}");
    // d did not change: no event for it. The next list change marks the end of the burst.
    c.call("collection.add", json!({"name": "Mark 1"})).await;
    assert_eq!(updated_until_list_change(&mut c).await, [a, b]);
    // No updates: an empty answer and no event.
    assert_eq!(
        c.call("project.update_many", json!({"updates": []})).await,
        json!([])
    );
    // A refusal anywhere changes nothing and says nothing.
    let e = c
        .try_call(
            "project.update_many",
            json!({"updates": [
                {"project_id": a, "collection_id": 1},
                {"project_id": d, "collection_id": 99},
            ]}),
        )
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");
    let e = c
        .try_call(
            "project.update_many",
            json!({"updates": [
                {"project_id": a, "state": "archived"},
                {"project_id": a, "collection_id": 1},
            ]}),
        )
        .await;
    assert_eq!(e.unwrap_err().0, "bad_request");
    c.call("collection.add", json!({"name": "Mark 2"})).await;
    assert_eq!(updated_until_list_change(&mut c).await, Vec::<i64>::new());
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(listed[0]["collection_id"], work, "still in Work");
    assert!(listed[0].get("state").is_none(), "still active");
}

/// Names of a `Collection[]` answer, in order.
fn collection_names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The next `collections_updated`, as names in order.
async fn collections_event(c: &mut Client) -> Vec<String> {
    match c
        .wait_event(|e| matches!(e, Event::CollectionsUpdated { .. }))
        .await
    {
        Event::CollectionsUpdated { collections } => {
            collections.into_iter().map(|c| c.name).collect()
        }
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn collections_add_move_and_list_in_order_and_every_connection_hears_it() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    c.setup(&env.proj()).await;
    // A second window, subscribed to another workspace, hears the list change too.
    let other_dir = env.dir.path().join("other");
    std::fs::create_dir(&other_dir).unwrap();
    let mut other = env.client().await;
    other.setup(&other_dir).await;

    let list = c.call("collection.list", json!({})).await;
    assert_eq!(list, json!([{"id": 1, "name": "Inbox", "position": 0}]));
    // Added last, trimmed; an empty collection is a real one.
    let work = c.call("collection.add", json!({"name": "  Work "})).await;
    assert_eq!(work, json!({"id": 2, "name": "Work", "position": 1}));
    assert_eq!(collections_event(&mut c).await, ["Inbox", "Work"]);
    assert_eq!(collections_event(&mut other).await, ["Inbox", "Work"]);
    let school = c.call("collection.add", json!({"name": "School"})).await;
    assert_eq!(school["position"], 2);
    // Names: exact duplicates are taken (case counts), empty / long / control text is refused.
    let refused = [
        ("Work", "already_exists"),
        ("Inbox", "already_exists"),
        ("   ", "bad_request"),
        ("a\nb", "bad_request"),
    ];
    for (name, code) in refused {
        let e = c.try_call("collection.add", json!({"name": name})).await;
        assert_eq!(e.unwrap_err().0, code, "{name:?}");
    }
    let long = "x".repeat(61);
    let e = c.try_call("collection.add", json!({"name": long})).await;
    assert_eq!(e.unwrap_err().0, "bad_request");
    c.call("collection.add", json!({"name": "work"})).await;
    assert_eq!(
        collection_names(&c.call("collection.list", json!({})).await),
        ["Inbox", "Work", "School", "work"]
    );

    // Move: to an index; the ones between shift. Never into or out of index 0, never past the end.
    let moved = c
        .call(
            "collection.move",
            json!({"collection_id": school["id"], "to": 1}),
        )
        .await;
    assert_eq!(moved, json!({"id": 3, "name": "School", "position": 1}));
    assert_eq!(
        collection_names(&c.call("collection.list", json!({})).await),
        ["Inbox", "School", "Work", "work"]
    );
    let refused = [
        (json!({"collection_id": 1, "to": 2}), "inbox_locked"),
        (json!({"collection_id": 2, "to": 0}), "inbox_locked"),
        (json!({"collection_id": 2, "to": 4}), "bad_request"),
        (json!({"collection_id": 99, "to": 1}), "not_found"),
    ];
    for (params, code) in refused {
        let e = c.try_call("collection.move", params.clone()).await;
        assert_eq!(e.unwrap_err().0, code, "{params}");
    }
    // Review fix 10: a move to where it is already changes nothing and sends nothing.
    let same = c
        .call(
            "collection.move",
            json!({"collection_id": school["id"], "to": 1}),
        )
        .await;
    assert_eq!(same["position"], 1);

    // Review fix 5: a window that never subscribed to a workspace (a Hub with none open) hears
    // list changes too, its own included.
    let mut bare = env.client().await;
    bare.call("collection.add", json!({"name": "Last"})).await;
    let last = ["Inbox", "School", "Work", "work", "Last"];
    assert_eq!(
        next_list_change(&mut bare).await,
        (0, last.map(String::from).into())
    );
    // c's next list change after the move is that one: the refusals and the same-index move sent
    // nothing in between.
    let moved_list = |e: &Event| {
        matches!(e, Event::CollectionsUpdated { collections }
            if collections.len() == 4 && collections[1].name == "School")
    };
    c.wait_event(moved_list).await;
    assert_eq!(
        next_list_change(&mut c).await,
        (0, last.map(String::from).into())
    );

    // The order and the rows survive a restart.
    drop((c, other, bare));
    env.restart().await;
    let mut c = env.client().await;
    let list = c.call("collection.list", json!({})).await;
    assert_eq!(collection_names(&list), last);
    assert_eq!(list[2], json!({"id": 2, "name": "Work", "position": 2}));
}

/// Events up to the next `collections_updated`: how many `project_updated` came first, and the
/// names of that list in order.
async fn next_list_change(c: &mut Client) -> (usize, Vec<String>) {
    let mut moved = 0;
    loop {
        let e = c
            .wait_event(|e| {
                matches!(
                    e,
                    Event::ProjectUpdated { .. } | Event::CollectionsUpdated { .. }
                )
            })
            .await;
        match e {
            Event::ProjectUpdated { .. } => moved += 1,
            Event::CollectionsUpdated { collections } => {
                return (moved, collections.into_iter().map(|c| c.name).collect());
            }
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn deleting_a_collection_moves_its_workspaces_to_the_inbox_and_restore_moves_them_back() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (a, _) = c.setup(&env.proj()).await;
    let b_dir = env.dir.path().join("b");
    std::fs::create_dir(&b_dir).unwrap();
    let b = c.call("project.add", json!({"path": b_dir})).await["id"]
        .as_i64()
        .unwrap();
    let work = c.call("collection.add", json!({"name": "Work"})).await["id"]
        .as_i64()
        .unwrap();
    let school = c.call("collection.add", json!({"name": "School"})).await["id"].clone();
    // (The two new workspaces and each collection's own list change come first.)
    assert_eq!(updated_until_list_change(&mut c).await, [a, b]);
    assert!(updated_until_list_change(&mut c).await.is_empty());
    for pid in [a, b] {
        let p = c
            .call(
                "project.update",
                json!({"project_id": pid, "collection_id": work}),
            )
            .await;
        assert_eq!(p["collection_id"], work);
    }
    // An archived workspace is still in its collection, and moves with it.
    c.call(
        "project.update",
        json!({"project_id": b, "state": "archived"}),
    )
    .await;
    let e = c
        .try_call(
            "project.update",
            json!({"project_id": a, "collection_id": 99}),
        )
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");

    let moved = c
        .call("collection.delete", json!({"collection_id": work}))
        .await;
    assert_eq!(moved, json!([a, b]));
    // Each workspace that moved, then the list without it.
    for pid in [a, b] {
        c.wait_event(|e| {
            matches!(e, Event::ProjectUpdated { project }
                if project.id == pid && project.collection_id == clerse_protocol::INBOX)
        })
        .await;
    }
    assert_eq!(collections_event(&mut c).await, ["Inbox", "School"]);
    let listed = c.call("project.list", json!({})).await;
    for p in listed.as_array().unwrap() {
        assert!(p.get("collection_id").is_none(), "in the Inbox: {p}");
    }
    assert_eq!(listed[1]["state"], "archived", "still archived");
    // A deleted collection takes no workspace; the Inbox is never deleted.
    let e = c
        .try_call(
            "project.update",
            json!({"project_id": a, "collection_id": work}),
        )
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");
    let e = c
        .try_call("collection.delete", json!({"collection_id": work}))
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");
    let e = c
        .try_call("collection.delete", json!({"collection_id": 1}))
        .await;
    assert_eq!(e.unwrap_err().0, "inbox_locked");

    // Undo: same id, old place, the workspaces back in it.
    let back = c
        .call(
            "collection.restore",
            json!({"collection_id": work, "project_ids": moved}),
        )
        .await;
    assert_eq!(back, json!({"id": work, "name": "Work", "position": 1}));
    for pid in [a, b] {
        c.wait_event(|e| {
            matches!(e, Event::ProjectUpdated { project }
                if project.id == pid && project.collection_id == work)
        })
        .await;
    }
    assert_eq!(collections_event(&mut c).await, ["Inbox", "Work", "School"]);
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(
        (&listed[0]["collection_id"], &listed[1]["collection_id"]),
        (&json!(work), &json!(work))
    );
    // Restoring a collection that is not deleted changes nothing; an unknown one is not found.
    let again = c
        .call(
            "collection.restore",
            json!({"collection_id": work, "project_ids": [a]}),
        )
        .await;
    assert_eq!(again["position"], 1);
    let e = c
        .try_call("collection.restore", json!({"collection_id": 99}))
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");
    // Review fix 10: neither sent an event; the next change is the next one that happened.
    c.call("collection.add", json!({"name": "Z"})).await;
    let z = ["Inbox", "Work", "School", "Z"].map(String::from);
    assert_eq!(next_list_change(&mut c).await, (0, z.into()));

    // Review fix 1: a workspace filed elsewhere since the delete stays there on restore.
    let moved = c
        .call("collection.delete", json!({"collection_id": work}))
        .await;
    assert_eq!(moved, json!([a, b]));
    c.call(
        "project.update",
        json!({"project_id": b, "collection_id": school}),
    )
    .await;
    c.call(
        "collection.restore",
        json!({"collection_id": work, "project_ids": moved}),
    )
    .await;
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(
        (&listed[0]["collection_id"], &listed[1]["collection_id"]),
        (&json!(work), &school)
    );
}

#[tokio::test]
async fn adding_an_archived_workspace_again_restores_it() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let p = c.call("project.add", json!({"path": env.proj()})).await;
    let id = p["id"].as_i64().unwrap();
    c.call(
        "project.update",
        json!({"project_id": id, "state": "archived"}),
    )
    .await;
    assert_eq!(
        c.call("project.list", json!({})).await[0]["state"],
        "archived"
    );
    let again = c.call("project.add", json!({"path": env.proj()})).await;
    assert_eq!(again["id"], id);
    assert!(again.get("state").is_none_or(|s| s == "active"), "{again}");
    // Stamped: the Hub's Recent shows it on top.
    assert!(again["restored_at"].is_i64(), "{again}");
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert!(listed[0].get("state").is_none(), "{listed}");

    // H8a, the Hub's New with the viewed collection: a new folder is filed there; an archived
    // workspace ignores it (keeps the Inbox) and is restored with its event; an unknown
    // collection adds nothing.
    c.call("events.subscribe", json!({"project_id": id})).await;
    let work = c.call("collection.add", json!({"name": "Work"})).await["id"].clone();
    let fresh_dir = env.dir.path().join("fresh");
    std::fs::create_dir(&fresh_dir).unwrap();
    let fresh = c
        .call(
            "project.add",
            json!({"path": fresh_dir, "collection_id": work}),
        )
        .await;
    assert_eq!(fresh["collection_id"], work);
    assert!(fresh.get("restored_at").is_none(), "{fresh}");
    c.call(
        "project.update",
        json!({"project_id": id, "state": "archived"}),
    )
    .await;
    let back = c
        .call(
            "project.add",
            json!({"path": env.proj(), "collection_id": work}),
        )
        .await;
    assert_eq!(back["id"], id);
    assert!(back.get("collection_id").is_none(), "Inbox kept: {back}");
    assert!(back.get("state").is_none(), "{back}");
    c.wait_event(|e| {
        matches!(e, Event::ProjectUpdated { project }
            if project.id == id && project.state == clerse_protocol::ItemState::Active)
    })
    .await;
    let gone_dir = env.dir.path().join("gone");
    std::fs::create_dir(&gone_dir).unwrap();
    let unknown = c
        .try_call(
            "project.add",
            json!({"path": gone_dir, "collection_id": 99}),
        )
        .await;
    assert_eq!(unknown.unwrap_err().0, "not_found");
    assert_eq!(
        c.call("project.list", json!({}))
            .await
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

// ---------- canvas layout ----------

#[tokio::test]
async fn canvas_layout_is_kept_per_project_across_restarts() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _root) = c.setup(&env.proj()).await;
    let other = std::env::temp_dir().join(format!("clerse-canvas-other-{}", std::process::id()));
    std::fs::create_dir_all(&other).unwrap();
    let pid2 = c
        .call("project.add", json!({"path": other.to_str().unwrap()}))
        .await["id"]
        .as_i64()
        .unwrap();
    let empty = json!({"windows": []});
    assert_eq!(
        c.call("canvas.get", json!({"project_id": pid})).await,
        empty
    );
    let layout = json!({"camera": {"x": -5.0, "y": 3.0, "zoom": 0.5},
        "windows": [{"kind": "view", "id": 1, "x": 10.0, "y": 20.0, "w": 640.0, "h": 480.0}],
        // Every field of a section, with ids that name nothing: the client drops those.
        "sections": [{"root": 1, "x": -4.0, "y": 8.5, "w": 1800.0, "h": 900.0, "chat_w": 777.0,
            "col": {"split": {"dir": "column", "share": 0.7,
                "a": {"leaf": "chat"}, "b": {"leaf": {"shells": 1}}}},
            "tree": {"split": {"dir": "row", "share": 0.6,
                "a": {"leaf": {"branch": 5}}, "b": {"leaf": {"views": 2}}}},
            "widths": [{"tile": "chat", "w": 777.0}, {"tile": {"views": 2}, "w": 620.5}],
            "away": [{"tile": {"branch": 12}, "beside": [{"views": 2}], "side": "left",
                "share": 0.25},
                {"tile": {"agents": 1}, "beside": [], "side": "right", "share": 0.5,
                "section": {"w": 1500.0, "chat_w": 860.0}}],
            "windows": [{"id": 1, "number": 1, "name": "Notes", "empty": false,
                "minimised": true, "used": 3, "cards": [3, 6], "tree": {"leaf": 3},
                "away": [{"tile": 6, "beside": [3], "side": "bottom", "share": 0.5}]},
                {"id": 2, "number": 2, "name": "", "empty": true, "minimised": false, "used": 4}],
            "stacks": [{"tabs": [1, 2], "shown": 2}]}]});
    let r = c
        .call("canvas.set", json!({"project_id": pid, "layout": layout}))
        .await;
    assert_eq!(r, json!(null));
    // Bad layouts and unknown projects never reach the table.
    let win = |k: &str, w: f64| json!({"kind": k, "id": 1, "x": 0.0, "y": 0.0, "w": w, "h": 1.0});
    let sections = |n: usize, with: Value| {
        let mut s = json!({"root": 1, "x": 0.0, "y": 0.0, "w": 900.0, "h": 600.0, "chat_w": 400.0});
        s.as_object_mut()
            .unwrap()
            .extend(with.as_object().unwrap().clone());
        json!({"project_id": pid, "layout": {"sections": vec![s; n]}})
    };
    let split = |share: f64, b: i64| {
        json!({"tree": {"split": {"dir": "row", "share": share,
            "a": {"leaf": {"branch": 5}}, "b": {"leaf": {"branch": b}}}}})
    };
    // View 3 in the sections of two chats.
    let with_card = |root: i64, cards: Value| {
        json!({"root": root, "x": 0.0, "y": 0.0, "w": 900.0, "h": 600.0, "chat_w": 400.0,
            "windows": [{"id": 1, "cards": cards}]})
    };
    let twice = json!({"sections": [with_card(1, json!([3])), with_card(2, json!([4, 3]))]});
    for (p, code) in [
        (sections(2, json!({})), "bad_request"),
        (sections(1, json!({"w": 0.0})), "bad_request"),
        (
            sections(1, json!({"windows": [{"id": 1, "name": "n".repeat(81)}]})),
            "bad_request",
        ),
        (sections(1, split(1.0, 6)), "bad_request"),
        (sections(1, split(0.5, 5)), "bad_request"),
        // The chat is the left column's top tile, and nowhere else.
        (
            sections(1, json!({"col": {"leaf": {"branch": 5}}})),
            "bad_request",
        ),
        (
            sections(1, json!({"tree": {"leaf": "chat"}})),
            "bad_request",
        ),
        // A tile that shows has no place to come back to.
        (
            sections(
                1,
                json!({"tree": {"leaf": {"branch": 5}},
                    "away": [{"tile": {"branch": 5}, "beside": [], "side": "right", "share": 0.5}]}),
            ),
            "bad_request",
        ),
        // A window's id is 1 to 65535, wherever it is named.
        (
            sections(1, json!({"windows": [{"id": i64::MAX}]})),
            "bad_request",
        ),
        (
            sections(1, json!({"windows": [{"id": 65536}]})),
            "bad_request",
        ),
        (sections(1, json!({"windows": [{"id": 0}]})), "bad_request"),
        (
            sections(1, json!({"tree": {"leaf": {"views": -1}}})),
            "bad_request",
        ),
        (
            sections(1, json!({"stacks": [{"tabs": [1, 65536], "shown": 1}]})),
            "bad_request",
        ),
        // A window, a View and a tab are there once; a stack shows one of its tabs.
        (
            sections(1, json!({"windows": [{"id": 1}, {"id": 1}]})),
            "bad_request",
        ),
        (
            sections(
                1,
                json!({"windows": [{"id": 1, "cards": [3]}, {"id": 2, "cards": [3]}]}),
            ),
            "bad_request",
        ),
        (json!({"project_id": pid, "layout": twice}), "bad_request"),
        (
            sections(1, json!({"stacks": [{"tabs": [1, 2], "shown": 3}]})),
            "bad_request",
        ),
        (
            sections(1, json!({"widths": [{"tile": "chat", "w": 0.0}]})),
            "bad_request",
        ),
        (json!({"project_id": 999, "layout": {}}), "not_found"),
        (
            json!({"project_id": pid, "layout": {"camera": {"x": 0.0, "y": 0.0, "zoom": 0.0}}}),
            "bad_request",
        ),
        (
            json!({"project_id": pid, "layout": {"windows": [win("terminal", 1.0)]}}),
            "bad_request",
        ),
        (
            json!({"project_id": pid, "layout": {"windows": [win("view", -1.0)]}}),
            "bad_request",
        ),
    ] {
        let e = c.try_call("canvas.set", p.clone()).await.unwrap_err();
        assert_eq!(e.0, code, "{p}: {e:?}");
    }
    let e = c
        .try_call("canvas.get", json!({"project_id": 999}))
        .await
        .unwrap_err();
    assert_eq!(e.0, "not_found");
    // Each project has its own canvas.
    assert_eq!(
        c.call("canvas.get", json!({"project_id": pid2})).await,
        empty
    );
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    assert_eq!(
        c.call("canvas.get", json!({"project_id": pid})).await,
        layout
    );
    // A layout written around canvas.set (raw settings.set) is not handed out as valid.
    c.call(
        "settings.set",
        json!({"scope": format!("project:{pid2}"), "key": "canvas_layout",
            "value": {"camera": {"x": 0.0, "y": 0.0, "zoom": 0.0}, "windows": []}}),
    )
    .await;
    assert_eq!(
        c.call("canvas.get", json!({"project_id": pid2})).await,
        empty
    );
    // It is not lost when the next one is stored: it is kept beside.
    let kept: String = rusqlite::Connection::open(env.dir.path().join("data/clerse.db"))
        .unwrap()
        .query_row(
            "SELECT value_json FROM settings WHERE scope = ?1 AND key LIKE 'canvas_layout_unread:%'",
            [format!("project:{pid2}")],
            |r| r.get(0),
        )
        .unwrap();
    assert!(kept.contains(r#""zoom":0.0"#), "{kept}");
    // One stored before a View in two sections was refused is read with it in the first.
    c.call(
        "settings.set",
        json!({"scope": format!("project:{pid2}"), "key": "canvas_layout", "value": twice}),
    )
    .await;
    let got = c.call("canvas.get", json!({"project_id": pid2})).await;
    let cards = |i: usize| got["sections"][i]["windows"][0]["cards"].clone();
    assert_eq!((cards(0), cards(1)), (json!([3]), json!([4])));
    c.call("canvas.set", json!({"project_id": pid2, "layout": got}))
        .await;
}

#[tokio::test]
async fn branch_dock_persists_across_restart_and_emits_node_updated() {
    let mut env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "main turn").await;

    // Create a branch under a1 and run a turn in it.
    let b1 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let b1_a = c.turn(b1, "branch turn").await;

    // Cannot dock a root chat.
    assert_eq!(
        c.try_call("branch.dock", json!({"node_id": root, "docked": true}))
            .await
            .unwrap_err()
            .0,
        "bad_request"
    );

    // Dock using a child node inside the branch: resolves to branch head b1.
    let docked = c
        .call("branch.dock", json!({"node_id": b1_a, "docked": true}))
        .await;
    assert_eq!(docked["id"], b1);
    assert_eq!(docked["content"]["docked"], true);
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == b1 && node.content.docked),
    )
    .await;

    // Persists across daemon restart.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let b1_node = c.nodes(pid).await.into_iter().find(|n| n.id == b1).unwrap();
    assert!(b1_node.content.docked);

    // Undock clears the flag and omits it on the wire.
    let undocked = c
        .call("branch.dock", json!({"node_id": b1, "docked": false}))
        .await;
    assert_eq!(undocked["id"], b1);
    assert!(undocked["content"].get("docked").is_none(), "{undocked}");
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == b1 && !node.content.docked),
    )
    .await;
}

// ---------- closing and deleting ----------

#[tokio::test]
async fn a_deleted_branch_hides_until_restored() {
    // Deletes are "mark deleted" + restore (undo); purged later.
    let mut env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, a1, _u2) = two_turns(&env, &mut c).await;
    let a3 = c.turn(a1, "other way").await;
    let u3 = c
        .nodes(pid)
        .await
        .iter()
        .find(|n| n.id == a3)
        .unwrap()
        .parent_id
        .unwrap();
    let root = c.nodes(pid).await[0].id;
    let err = c
        .try_call("node.delete", json!({"node_id": root}))
        .await
        .unwrap_err();
    assert_eq!(
        err.0, "bad_request",
        "a chat goes to the archive (chat.update)"
    );
    c.call("node.delete", json!({"node_id": u3})).await;
    c.wait_event(|e| matches!(e, Event::NodeDeleted { node_id } if *node_id == u3))
        .await;
    let ids = |ns: Vec<Node>| ns.iter().map(|n| n.id).collect::<Vec<_>>();
    assert!(!ids(c.nodes(pid).await).contains(&a3));
    assert_eq!(c.nodes(pid).await.len(), 4);
    // Nothing grows on a hidden branch.
    for (m, p) in [
        ("turn.send", json!({"node_id": a3, "prompt": "x"})),
        ("branch.create", json!({"project_id": pid, "parent_id": a3})),
        ("aside.ask", json!({"node_id": a3, "prompt": "x"})),
    ] {
        assert_eq!(c.try_call(m, p).await.unwrap_err().0, "not_found", "{m}");
    }
    let again = c.try_call("node.delete", json!({"node_id": u3})).await;
    assert_eq!(again.unwrap_err().0, "not_found");
    // Hidden across a restart; restore brings the whole branch back as node_created.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    assert_eq!(c.nodes(pid).await.len(), 4);
    let back = c.call("node.restore", json!({"node_id": u3})).await;
    assert_eq!(back.as_array().unwrap().len(), 2);
    c.wait_event(|e| matches!(e, Event::NodeCreated { node } if node.id == a3))
        .await;
    assert_eq!(c.nodes(pid).await.len(), 6);
    let none = c.call("node.restore", json!({"node_id": u3})).await;
    assert_eq!(none, json!([]), "not deleted: nothing to restore");
}

/// The message sent in the place of a deleted one is a branch once that is back. Its turn still runs:
/// a Stop finds it there, and the chat it was in is free.
#[tokio::test]
async fn an_undo_leaves_the_running_turn_in_reach_of_a_stop() {
    // Every turn waits for an answer to its permission request.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let send = async |c: &mut Client, from: i64| {
        let sent = json!({"node_id": from, "prompt": "go on"});
        let started = c.call("turn.send", sent).await;
        let asked = c.control_request().await;
        let id = |node: &str| started[node]["id"].as_i64().unwrap();
        (id("user_node"), id("assistant_node"), asked.request_id)
    };
    let mut ids = vec![];
    for from in [None, Some(0)] {
        let from = from.map_or(root, |i: usize| ids[i]);
        let (message, reply, request) = send(&mut c, from).await;
        let no = json!({"request_id": request, "decision": "deny"});
        c.call("permission.respond", no).await;
        c.finished(reply).await;
        ids.extend([reply, message]);
    }
    let [first, _, old_reply, old] = ids[..] else {
        unreachable!()
    };
    c.call("node.delete", json!({"node_id": old})).await;
    let (_, runs, _) = send(&mut c, first).await;
    c.call("node.restore", json!({"node_id": old})).await;

    // The chat goes on where it was.
    let (_, other, _) = send(&mut c, old_reply).await;
    c.call("turn.cancel", json!({"node_id": runs})).await;
    let ended = c.finished(runs).await;
    let stopped = Some(EndReason::Cancelled);
    assert!(matches!(ended, Event::Error { reason, .. } if reason == stopped));
    c.call("turn.cancel", json!({"node_id": other})).await;
    let ended = c.finished(other).await;
    assert!(matches!(ended, Event::Error { reason, .. } if reason == stopped));
}

/// Its turn is stopped first, whether the branch is a window of its own or a message in one.
#[tokio::test]
async fn deleting_a_working_branch_stops_it() {
    // Every turn waits for an answer to its permission request.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c.start(root, "hi").await.unwrap();
    let a1 = started["assistant_node"]["id"].as_i64().unwrap();
    c.call("turn.cancel", json!({"node_id": a1})).await;
    c.finished(a1).await;
    let branch = c
        .call(
            "branch.create",
            json!({"project_id": pid, "message_id": root}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    for from in [branch, a1] {
        let turn = c.start(from, "go").await.unwrap();
        let user = turn["user_node"]["id"].as_i64().unwrap();
        let reply = turn["assistant_node"]["id"].as_i64().unwrap();
        c.control_request().await;
        c.call("node.delete", json!({"node_id": user})).await;
        // The turn's last word came before its nodes went.
        c.finished(reply).await;
        c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if node.id == reply))
            .await;
        c.wait_event(|e| matches!(e, Event::NodeDeleted { node_id } if *node_id == user))
            .await;
        let left = c.nodes(pid).await;
        assert_eq!(left.iter().map(|n| n.id).collect::<Vec<_>>(), [root, a1]);
        let back = c.call("node.restore", json!({"node_id": user})).await;
        assert_eq!(back[1]["id"], reply, "{back}");
        assert_eq!(back[1]["content"]["end"], "cancelled", "{back}");
        c.call("node.delete", json!({"node_id": user})).await;
    }
}

#[tokio::test]
async fn closing_a_chat_takes_it_off_canvas_and_its_running_turn_keeps_running() {
    // Close = off canvas (no confirm), reopen restores; the turn is untouched.
    let mut env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='100'").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    let n = c
        .call("chat.canvas", json!({"node_id": root, "off_canvas": true}))
        .await;
    assert_eq!(n["content"]["off_canvas"], true);
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == root && node.content.off_canvas),
    )
    .await;
    c.wait_event(
        |e| matches!(e, Event::Result { node_id, is_error: false, .. } if *node_id == aid),
    )
    .await;
    let err = c
        .try_call("chat.canvas", json!({"node_id": aid, "off_canvas": true}))
        .await
        .unwrap_err();
    assert_eq!(err.0, "bad_request", "takes the chat's root");
    // Kept across a restart; reopening clears it.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    assert!(c.nodes(pid).await[0].content.off_canvas);
    let n = c
        .call("chat.canvas", json!({"node_id": root, "off_canvas": false}))
        .await;
    assert!(n["content"].get("off_canvas").is_none(), "{n}");
}

#[tokio::test]
async fn closing_a_chat_persists_across_daemon_restart_and_restores() {
    let mut env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root1) = c.setup(&env.proj()).await;
    let _a1 = c.turn(root1, "chat one").await;
    let root2 = c.call("branch.create", json!({"project_id": pid})).await["id"]
        .as_i64()
        .unwrap();

    // Close chat 1.
    let closed = c
        .call("chat.canvas", json!({"node_id": root1, "off_canvas": true}))
        .await;
    assert_eq!(closed["content"]["off_canvas"], true);

    // Restart daemon: chat 1 stays closed, chat 2 stays open.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let nodes = c.nodes(pid).await;
    assert!(
        nodes
            .iter()
            .find(|n| n.id == root1)
            .unwrap()
            .content
            .off_canvas
    );
    assert!(
        !nodes
            .iter()
            .find(|n| n.id == root2)
            .unwrap()
            .content
            .off_canvas
    );

    // Restore chat 1 and confirm across another restart.
    let reopened = c
        .call(
            "chat.canvas",
            json!({"node_id": root1, "off_canvas": false}),
        )
        .await;
    assert!(
        reopened["content"].get("off_canvas").is_none(),
        "{reopened}"
    );
    c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if node.id == root1 && !node.content.off_canvas))
        .await;

    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let nodes = c.nodes(pid).await;
    assert!(
        !nodes
            .iter()
            .find(|n| n.id == root1)
            .unwrap()
            .content
            .off_canvas
    );
}

// ---------- branches as chats of their own right (ADR 0024) ----------

/// Nothing stands above a chat's first message, so a branch made there is a root node. It is
/// still a branch like any other: named like one, docked, deleted, and part of its chat.
#[tokio::test]
async fn a_branch_at_the_first_message_docks_and_deletes() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "first").await;
    let b = c
        .call(
            "branch.create",
            json!({"project_id": pid, "message_id": root}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    c.turn(
        b,
        "Explore a separate timeout strategy for Bash versus Edit",
    )
    .await;
    // One chat, one task list (ADR 0010).
    assert_eq!(env.task_list(1), env.task_list(0));
    let node = c.nodes(pid).await.into_iter().find(|n| n.id == b).unwrap();
    assert!(node.is_branch() && node.parent_id.is_none(), "{node:?}");
    let title = node.content.title.unwrap();
    assert!(title.chars().count() <= 32, "a branch's title: {title}");
    assert!(node.content.description.is_some());

    // What only a chat has is refused.
    for extra in [json!({"state": "archived"}), json!({"collection": "Work"})] {
        let err = c.try_call("chat.update", chat(b, extra)).await;
        assert_eq!(err.unwrap_err().0, "bad_request");
    }
    c.call("chat.update", chat(b, json!({"title": "Mine"})))
        .await;
    let docked = c
        .call("branch.dock", json!({"node_id": b, "docked": true}))
        .await;
    assert_eq!(docked["content"]["docked"], true);

    c.call("node.delete", json!({"node_id": b})).await;
    let ids = |ns: Vec<Node>| ns.iter().map(|n| n.id).collect::<Vec<_>>();
    assert_eq!(ids(c.nodes(pid).await), [root, root + 1]);
    let back = c.call("node.restore", json!({"node_id": b})).await;
    assert_eq!(back.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_branch_keeps_the_given_model_effort_and_account() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "first").await;
    let second = c
        .call(
            "account.add",
            json!({"driver": "claude", "name": "Second", "config_dir": env.dir.path().join("second")}),
        )
        .await["id"]
        .clone();
    let at = |extra: Value| {
        let mut p = json!({"project_id": pid, "message_id": root});
        (p.as_object_mut().unwrap()).extend(extra.as_object().unwrap().clone());
        p
    };
    for (extra, code) in [
        (json!({"model": "-p"}), "bad_request"),
        (json!({"effort": "very high"}), "bad_request"),
        (json!({"account_id": 99}), "not_found"),
    ] {
        let err = c.try_call("branch.create", at(extra)).await;
        assert_eq!(err.unwrap_err().0, code);
    }
    assert_eq!(c.nodes(pid).await.len(), 2, "refused before any node");
    let picks = json!({"account_id": second, "model": "opus", "effort": "high"});
    let given = c.call("branch.create", at(picks)).await["id"].clone();
    // None given: the message's account, and no picks of its own.
    let bare = c.call("branch.create", at(json!({}))).await["id"].clone();
    drop(c);
    env.restart().await;
    let nodes = env.client().await.nodes(pid).await;
    let picks = |id: &Value| {
        let n = nodes.iter().find(|n| json!(n.id) == *id).unwrap();
        json!([n.account_id, n.content.model, n.content.effort])
    };
    assert_eq!(picks(&given), json!([second, "opus", "high"]));
    assert_eq!(picks(&bare), json!([1, null, null]));
}

/// The branch is gone by then: a client that hears of an error instead keeps it on the screen and
/// cannot bring it back.
#[tokio::test]
async fn a_delete_is_told_even_when_a_view_cannot_be_read() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let branch = c
        .call(
            "branch.create",
            json!({"project_id": pid, "parent_id": reply}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    c.call(
        "view.create",
        json!({"project_id": pid, "item": {"kind": "note", "title": "n", "text": "x"}}),
    )
    .await;
    rusqlite::Connection::open(env.dir.path().join("data/clerse.db"))
        .unwrap()
        .execute("UPDATE views SET item_json = '{'", [])
        .unwrap();
    c.call("node.delete", json!({"node_id": branch})).await;
    c.wait_event(|e| matches!(e, Event::NodeDeleted { node_id } if *node_id == branch))
        .await;
}

/// Two windows on one workspace: the second one's copy of the layout is older than what the first
/// one stored, so it cannot be written over that.
#[tokio::test]
async fn a_canvas_made_from_an_older_one_is_refused() {
    let env = Env::new("allow").await;
    let (mut a, mut b) = (env.client().await, env.client().await);
    let (pid, root) = a.setup(&env.proj()).await;
    let get = json!({"project_id": pid});
    a.call("canvas.get", get.clone()).await;
    let mut old = b.call("canvas.get", get.clone()).await;
    let section = json!({"windows": [], "sections": [{"root": root, "x": 5.0, "y": 0.0,
        "w": 900.0, "h": 700.0, "chat_w": 900.0}]});
    let set = |layout: &Value| json!({"project_id": pid, "layout": layout});
    a.call("canvas.set", set(&section)).await;
    old["camera"] = json!({"x": 1.0, "y": 2.0, "zoom": 1.0});
    // Also the next one that is on its way already.
    for _ in 0..2 {
        let e = b.try_call("canvas.set", set(&old)).await.unwrap_err();
        assert_eq!(e.0, wire_code(ErrorCode::Conflict));
    }
    let mut now = b.call("canvas.get", get.clone()).await;
    assert_eq!(now["sections"][0]["x"], 5.0, "{now}");
    now["camera"] = old["camera"].clone();
    b.call("canvas.set", set(&now)).await;
    b.call("canvas.set", set(&now)).await;
    assert!(a.try_call("canvas.set", set(&section)).await.is_err());
    assert_eq!(a.call("canvas.get", get).await, now);
}
