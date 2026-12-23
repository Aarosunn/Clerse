//! Chat and workspace metadata: names, descriptions, archive, collections, what a reply shows,
//! canvas layout, closing and deleting.

use crate::harness::{Client, Env, two_turns};
use clerse_protocol::{EndReason, Event, Node};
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

// ---------- archive ----------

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

// ---------- docking ----------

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
