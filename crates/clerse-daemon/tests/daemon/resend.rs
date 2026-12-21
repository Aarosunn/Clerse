//! `turn.resend` (ADR 0005): retry, branches, forks.

use crate::harness::{Client, Env, last_stdin, sid_of, spawns, two_turns};
use clerse_protocol::{EndReason, Event, NodeStatus};
use serde_json::{Value, json};

#[tokio::test]
async fn branches_resume_parent_session_with_fork() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;

    let b1 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await;
    let b2 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await;
    let a2 = c.turn(b1["id"].as_i64().unwrap(), "left").await;
    let a3 = c.turn(b2["id"].as_i64().unwrap(), "right").await;

    let nodes = c.nodes(pid).await;
    let parent_sid = sid_of(&nodes, a1);
    // ADR 0009: the first branch continued the live process (same session, no spawn); the second
    // is a fork of the parent's session cut at the parent's last message.
    let resume =
        format!("--resume {parent_sid} --resume-session-at u-{parent_sid}-1 --fork-session");
    assert_eq!(env.log().matches(&resume).count(), 1, "log:\n{}", env.log());
    assert_eq!(env.log().matches("argv ").count(), 2, "log:\n{}", env.log());
    assert_eq!(sid_of(&nodes, a2), parent_sid);
    // The forked branch has its own session: it can't see the other branch's turn.
    assert_ne!(sid_of(&nodes, a3), parent_sid);
    let order: Vec<i64> = nodes.iter().map(|n| n.id).collect();
    assert_eq!(
        order,
        vec![
            root,
            a1,
            b1["id"].as_i64().unwrap(),
            a2,
            b2["id"].as_i64().unwrap(),
            a3
        ]
    );

    let other = c.call("project.add", json!({"path": env.dir.path()})).await;
    let cross = c
        .try_call(
            "branch.create",
            json!({"project_id": other["id"], "parent_id": a1}),
        )
        .await;
    assert_eq!(cross.unwrap_err().0, "not_found");
}

fn last_argv(env: &Env) -> String {
    env.log()
        .lines()
        .rfind(|l| l.starts_with("argv "))
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn resend_makes_a_sibling_and_resumes_the_parent_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, a1, u2) = two_turns(&env, &mut c).await;
    let before = c.nodes(pid).await;

    let started = c.call("turn.resend", json!({"node_id": u2})).await;
    let (u3, a3) = (
        started["user_node"]["id"].as_i64().unwrap(),
        started["assistant_node"]["id"].as_i64().unwrap(),
    );
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a3))
        .await;

    let after = c.nodes(pid).await;
    let new_user = after.iter().find(|n| n.id == u3).unwrap();
    assert_eq!(new_user.parent_id, Some(a1), "same parent as the original");
    assert_eq!(new_user.content.text, "second");
    assert_eq!(new_user.content.resend_of, Some(u2));
    assert_eq!(new_user.status, NodeStatus::Done);
    assert_eq!(
        after.iter().find(|n| n.id == a3).unwrap().parent_id,
        Some(u3)
    );
    // Nothing that existed changed.
    for old in &before {
        assert_eq!(after.iter().find(|n| n.id == old.id), Some(old));
    }
    // The new turn forked the PARENT's session, not the first attempt's.
    let parent_sid = sid_of(&after, a1);
    assert!(
        last_argv(&env).contains(&format!(
            "--resume {parent_sid} --resume-session-at u-{parent_sid}-1 --fork-session"
        )),
        "{}",
        last_argv(&env)
    );
}

#[tokio::test]
async fn resend_with_a_prompt_uses_the_new_text() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _, u2) = two_turns(&env, &mut c).await;
    let started = c
        .call("turn.resend", json!({"node_id": u2, "prompt": "edited"}))
        .await;
    let a3 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a3))
        .await;
    assert!(last_stdin(&env).contains("edited"), "{}", last_stdin(&env));
    let nodes = c.nodes(pid).await;
    let orig = nodes.iter().find(|n| n.id == u2).unwrap();
    assert_eq!(orig.content.text, "second", "the original is not rewritten");
    let new = nodes
        .iter()
        .find(|n| n.id == started["user_node"]["id"].as_i64().unwrap())
        .unwrap();
    assert_eq!(new.content.text, "edited");
    assert_eq!(new.content.resend_of, Some(u2));
}

#[tokio::test]
async fn resend_of_a_root_starts_a_new_root() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "first").await;
    let started = c.call("turn.resend", json!({"node_id": root})).await;
    let a = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a))
        .await;
    let nodes = c.nodes(pid).await;
    let new = nodes
        .iter()
        .find(|n| n.id == started["user_node"]["id"].as_i64().unwrap())
        .unwrap();
    assert_eq!((new.parent_id, new.content.resend_of), (None, Some(root)));
    assert!(!last_argv(&env).contains("--resume"), "{}", last_argv(&env));
    // Same chat, same task list (ADR 0010); another chat gets its own.
    assert_eq!(env.task_list(1), env.task_list(0));
    let other = c.call("branch.create", json!({"project_id": pid})).await;
    c.turn(other["id"].as_i64().unwrap(), "other chat").await;
    assert_ne!(env.task_list(2), env.task_list(0));
}

#[tokio::test]
async fn resend_after_a_failed_turn() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let good = c.turn(root, "first").await;
    let bogus = env.dir.path().join("no-such-claude");
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": bogus}),
    )
    .await;
    let started = c
        .call("turn.send", json!({"node_id": good, "prompt": "second"}))
        .await;
    let (u2, bad) = (
        started["user_node"]["id"].as_i64().unwrap(),
        started["assistant_node"]["id"].as_i64().unwrap(),
    );
    c.wait_event(|e| matches!(e, Event::Error { node_id: Some(n), .. } if *n == bad))
        .await;
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": ""}),
    )
    .await;

    let started = c.call("turn.resend", json!({"node_id": u2})).await;
    let a = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a))
        .await;
    let nodes = c.nodes(pid).await;
    assert_eq!(
        nodes.iter().find(|n| n.id == a).unwrap().status,
        NodeStatus::Done
    );
    let failed = nodes.iter().find(|n| n.id == bad).unwrap();
    assert_eq!(failed.status, NodeStatus::Error, "the failed attempt stays");
    assert_eq!(failed.content.end, Some(EndReason::SpawnFailed));
}

#[tokio::test]
async fn resend_rejects_assistant_draft_unknown_and_busy() {
    let env = Env::new("deny").await; // blocks on its control_request
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let code = |r: Result<Value, (String, String)>| r.unwrap_err().0;
    // A draft has nothing to resend.
    assert_eq!(
        code(c.try_call("turn.resend", json!({"node_id": root})).await),
        "bad_request"
    );
    assert_eq!(
        code(c.try_call("turn.resend", json!({"node_id": 9999})).await),
        "not_found"
    );
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let a = started["assistant_node"]["id"].as_i64().unwrap();
    // Running: busy, and nothing was created.
    let n = c.nodes(pid).await.len();
    assert_eq!(
        code(c.try_call("turn.resend", json!({"node_id": root})).await),
        "busy"
    );
    assert_eq!(c.nodes(pid).await.len(), n);
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    // Assistant node, and an empty edit.
    assert_eq!(
        code(c.try_call("turn.resend", json!({"node_id": a})).await),
        "bad_request"
    );
    assert_eq!(
        code(
            c.try_call("turn.resend", json!({"node_id": root, "prompt": "  "}))
                .await
        ),
        "bad_request"
    );
    assert_eq!(c.nodes(pid).await.len(), n, "rejections create nothing");
}

#[tokio::test]
async fn resend_always_forks_even_when_the_parent_process_is_idle() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let started = c.call("turn.resend", json!({"node_id": root})).await;
    let a2 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2))
        .await;
    assert_ne!(a1, a2);
    assert_eq!(spawns(&env), 2, "log:\n{}", env.log());
}

/// Root 1 answered; `turn.resend` of it makes a new root whose reply waits on a permission.
async fn resent_root_waiting_on_a_permission(env: &Env, c: &mut Client) -> (i64, i64, i64) {
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let started = c.call("turn.resend", json!({"node_id": root})).await;
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    assert_ne!(
        started["user_node"]["id"], root,
        "a root resend makes a new root"
    );
    c.control_request().await; // the new reply is running, parked on its permission
    (pid, root, reply)
}

#[tokio::test]
async fn a_resent_first_message_stays_in_its_chats_slot_cancel_and_send_find_it() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root, reply) = resent_root_waiting_on_a_permission(&env, &mut c).await;
    // A second turn from the running reply is refused...
    let busy = c
        .try_call("turn.send", json!({"node_id": reply, "prompt": "again"}))
        .await;
    assert_eq!(busy.unwrap_err().0, "busy");
    // ...and the old root is the same chat, so it is busy too.
    let busy = c.try_call("turn.resend", json!({"node_id": root})).await;
    assert_eq!(busy.unwrap_err().0, "busy");
    // Stop by the new reply's id reaches the turn.
    c.call("turn.cancel", json!({"node_id": reply})).await;
    c.wait_event(|e| matches!(e, Event::Error { node_id: Some(n), .. } if *n == reply))
        .await;
}

#[tokio::test]
async fn a_resent_first_message_keeps_the_chats_title_collection_and_state() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let _ = a1;
    c.call(
        "chat.update",
        json!({"node_id": root, "title": "Mine", "by": "owner",
               "collection": "Work", "state": "archived"}),
    )
    .await;
    let started = c.call("turn.resend", json!({"node_id": root})).await;
    let new_root = started["user_node"]["id"].as_i64().unwrap();
    let a2 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2))
        .await;
    let nodes = c.nodes(pid).await;
    let n = nodes.iter().find(|n| n.id == new_root).unwrap();
    assert_eq!(n.content.title.as_deref(), Some("Mine"));
    assert_eq!(n.content.title_by, Some(clerse_protocol::Author::Owner));
    assert_eq!(n.content.collection.as_deref(), Some("Work"));
    assert_eq!(n.content.state, clerse_protocol::ItemState::Archived);
}

#[tokio::test]
async fn promoting_an_attempt_turns_it_into_a_branch_without_copying_turns() {
    let mut env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let (u2, _a2) = c.turn_with(a1, "second v1", json!({})).await;

    // Sole attempt cannot be promoted.
    assert_eq!(
        c.try_call("branch.promote", json!({"node_id": u2}))
            .await
            .unwrap_err()
            .0,
        "bad_request"
    );

    // Retry u2 -> attempt 2 (u2_r1), then retry attempt 2 -> attempt 3 (u2_r2).
    let r1 = c
        .call("turn.resend", json!({"node_id": u2, "prompt": "second v2"}))
        .await;
    let u2_r1 = r1["user_node"]["id"].as_i64().unwrap();
    let a2_r1 = r1["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2_r1))
        .await;
    // Add a follow-up turn under attempt 2 to verify turns are NOT copied.
    let (u3_r1, a3_r1) = c.turn_with(a2_r1, "follow up on v2", json!({})).await;

    let r2 = c
        .call(
            "turn.resend",
            json!({"node_id": u2_r1, "prompt": "second v3"}),
        )
        .await;
    let u2_r2 = r2["user_node"]["id"].as_i64().unwrap();
    let a2_r2 = r2["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2_r2))
        .await;

    let count_before = c.nodes(pid).await.len();

    // Promote attempt 2 (u2_r1) to its own branch.
    let promoted = c.call("branch.promote", json!({"node_id": u2_r1})).await;
    assert_eq!(promoted["id"], u2_r1);
    assert_eq!(promoted["parent_id"], a1);
    assert!(promoted["content"].get("resend_of").is_none(), "{promoted}");

    // Same node count: zero turns copied!
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.len(), count_before, "no turns may be copied");
    let find = |id: i64| nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(find(u2_r1).content.resend_of, None);
    assert_eq!(find(a2_r1).parent_id, Some(u2_r1));
    assert_eq!(find(u3_r1).parent_id, Some(a2_r1));
    assert_eq!(find(a3_r1).parent_id, Some(u3_r1));
    // Attempt 1 stays, and attempt 3 (which pointed to u2_r1) now points to u2.
    assert_eq!(find(u2).content.resend_of, None);
    assert_eq!(find(u2_r2).content.resend_of, Some(u2));

    // Promoted branch is its own window head (can be docked as a branch).
    let docked = c
        .call("branch.dock", json!({"node_id": u2_r1, "docked": true}))
        .await;
    assert_eq!(docked["id"], u2_r1);
    assert_eq!(docked["content"]["docked"], true);

    // Persists across daemon restart.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let nodes = c.nodes(pid).await;
    let find = |id: i64| nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(find(u2_r1).content.resend_of, None);
    assert_eq!(find(u2_r2).content.resend_of, Some(u2));
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": a3_r1})).await["node_id"],
        u2_r1
    );
}
