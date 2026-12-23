//! Branches, retries and edits (ADR 0005, 0024).

use crate::harness::{Client, Env, last_stdin, sid_of, spawns, two_turns};
use clerse_protocol::{EndReason, Event, NodeStatus, Role};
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
    // Nothing that existed changed, but that the retry stands in the first attempt's place.
    for old in &before {
        let mut old = old.clone();
        old.content.replaced = old.id == u2;
        assert_eq!(after.iter().find(|n| n.id == old.id), Some(&old));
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
async fn a_resent_first_message_leaves_the_chat_its_name_and_state() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    c.call(
        "chat.update",
        json!({"node_id": root, "title": "Mine", "by": "owner",
               "collection": "Work", "state": "archived"}),
    )
    .await;
    let started = c.call("turn.resend", json!({"node_id": root})).await;
    let retry = started["user_node"]["id"].as_i64().unwrap();
    let a2 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2))
        .await;
    // The chat is still its first attempt; a change by the retry's id lands there.
    c.call(
        "chat.update",
        json!({"node_id": retry, "description": "about it", "by": "owner"}),
    )
    .await;
    let nodes = c.nodes(pid).await;
    let find = |id: i64| &nodes.iter().find(|n| n.id == id).unwrap().content;
    assert_eq!(find(root).title.as_deref(), Some("Mine"));
    assert_eq!(find(root).collection.as_deref(), Some("Work"));
    assert_eq!(find(root).state, clerse_protocol::ItemState::Archived);
    assert_eq!(find(root).description.as_deref(), Some("about it"));
    assert_eq!(
        (&find(retry).title, &find(retry).description),
        (&None, &None)
    );
}

/// ADR 0024: a retry replaces the turn in its window, `turn.restore` is its undo and its redo.
#[tokio::test]
async fn restore_brings_the_old_turn_back_and_then_the_new_one() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, a1, u2) = two_turns(&env, &mut c).await;
    let a2 = c.nodes(pid).await.last().unwrap().id;
    let started = c
        .call("turn.resend", json!({"node_id": u2, "prompt": "other"}))
        .await;
    let (u3, a3) = (
        started["user_node"]["id"].as_i64().unwrap(),
        started["assistant_node"]["id"].as_i64().unwrap(),
    );
    // Clients hear that the first attempt left, then that the new one is there.
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == u2 && node.content.replaced),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a3))
        .await;
    let nobody = c
        .try_call("turn.send", json!({"node_id": a2, "prompt": "go on"}))
        .await;
    assert_eq!(nobody.unwrap_err().0, "bad_request", "a2 left the line");

    let undone = c.call("turn.restore", json!({"node_id": u2})).await;
    assert_eq!(undone["id"], u2);
    assert!(undone["content"].get("replaced").is_none(), "{undone}");
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == u3 && node.content.replaced),
    )
    .await;
    c.wait_event(
        |e| matches!(e, Event::NodeUpdated { node } if node.id == u2 && !node.content.replaced),
    )
    .await;
    // The chat goes on from the old answer, in its session.
    let a4 = c.turn(a2, "go on").await;
    let nodes = c.nodes(pid).await;
    assert_eq!(sid_of(&nodes, a4), sid_of(&nodes, a2));
    let head = c.call("chat.get_mode", json!({"node_id": a3})).await["node_id"].clone();
    assert_eq!(
        head,
        c.call("chat.get_mode", json!({"node_id": a4})).await["node_id"],
        "every attempt is in one window"
    );

    // Redo, after a restart; a second one changes nothing.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    for _ in 0..2 {
        assert_eq!(
            c.call("turn.restore", json!({"node_id": u3})).await["id"],
            u3
        );
    }
    c.turn(a3, "from the new answer").await;
    let nodes = c.nodes(pid).await;
    let find = |id: i64| &nodes.iter().find(|n| n.id == id).unwrap().content;
    assert!(find(u2).replaced && !find(u3).replaced);

    let code = |r: Result<Value, (String, String)>| r.unwrap_err().0;
    for (node, want) in [(a1, "bad_request"), (9999, "not_found")] {
        assert_eq!(
            code(c.try_call("turn.restore", json!({"node_id": node})).await),
            want
        );
    }
}

/// A client whose answer was lost finds its message by the id of its request. No message has that of
/// another.
#[tokio::test]
async fn a_message_names_the_request_that_sent_it() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut sent = vec![];
    c.next_id = 1 << 51;
    let mut tip = root;
    for (method, node) in [
        ("turn.send", None),
        ("turn.send", None),
        ("turn.resend", Some(root)),
    ] {
        let params = json!({"node_id": node.unwrap_or(tip), "prompt": "hi"});
        let id = c.next_id;
        let started = c.call(method, params).await;
        tip = started["assistant_node"]["id"].as_i64().unwrap();
        assert_eq!(started["user_node"]["content"]["send_id"], id);
        sent.push((started["user_node"]["id"].as_i64().unwrap(), Some(id)));
        c.finished(tip).await;
    }
    let nodes = c.nodes(pid).await;
    let users = nodes.iter().filter(|n| n.role == Role::User);
    let mut stored: Vec<_> = users.map(|n| (n.id, n.content.send_id)).collect();
    stored.sort();
    assert_eq!(stored, sent);
}

/// Undo while the retry still answers: the retry is stopped, then the old attempt stands.
#[tokio::test]
async fn restore_stops_the_running_turn_first() {
    // Every turn waits for an answer to its permission request.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.start(root, "hi").await.unwrap();
    let a1 = first["assistant_node"]["id"].as_i64().unwrap();
    c.call("turn.cancel", json!({"node_id": a1})).await;
    c.finished(a1).await;
    let retry = c.call("turn.resend", json!({"node_id": root})).await;
    let u2 = retry["user_node"]["id"].as_i64().unwrap();
    let a2 = retry["assistant_node"]["id"].as_i64().unwrap();
    c.control_request().await;

    // The one that stands already: nothing to do, so nothing is stopped.
    c.call("turn.restore", json!({"node_id": u2})).await;
    let end = |nodes: &[clerse_protocol::Node], id| {
        let n = nodes.iter().find(|n| n.id == id).unwrap();
        (n.status, n.content.end)
    };
    assert_eq!(end(&c.nodes(pid).await, a2).0, NodeStatus::Streaming);

    let back = c.call("turn.restore", json!({"node_id": root})).await;
    assert!(back["content"].get("replaced").is_none(), "{back}");
    let nodes = c.nodes(pid).await;
    assert_eq!(
        end(&nodes, a2),
        (NodeStatus::Error, Some(EndReason::Cancelled))
    );
    assert!(nodes.iter().find(|n| n.id == u2).unwrap().content.replaced);
    // The window is free: the chat goes on from the old answer.
    c.start(a1, "go on").await.unwrap();
}

/// `branch.create` beside a message: its context, and one more version of it.
#[tokio::test]
async fn a_branch_beside_a_message_names_the_message_it_is_a_version_of() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, a1, u2) = two_turns(&env, &mut c).await;
    let root = c.nodes(pid).await[0].id;
    let a2 = c.nodes(pid).await.last().unwrap().id;
    // The version is of the message, whichever attempt at it the branch was made from.
    let retry = c.call("turn.resend", json!({"node_id": u2})).await;
    let u3 = retry["user_node"]["id"].as_i64().unwrap();
    let a3 = retry["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a3))
        .await;
    for (params, parent, of) in [
        (json!({"message_id": u2}), json!(a1), json!(u2)),
        (json!({"message_id": u3}), json!(a1), json!(u2)),
        (json!({"parent_id": a1}), json!(a1), json!(u2)),
        // Nothing follows a3 yet: a branch there is a version of no message.
        (json!({"parent_id": a3}), json!(a3), json!(null)),
        // A first message has no context: its branch is a root, but no chat.
        (json!({"message_id": root}), json!(null), json!(root)),
    ] {
        let mut call = params.clone();
        call["project_id"] = json!(pid);
        let b = c.call("branch.create", call).await;
        assert_eq!(b["parent_id"], parent, "{params}");
        assert_eq!(b["content"]["branch_of"], of, "{params}");
        assert_eq!(b["status"], "draft", "{params}");
        assert_eq!(b["content"]["branch_head"], true, "{params}");
    }
    // A direct fork from an older reply is a version of what followed it too.
    let (fork, _) = c.turn_with(a1, "instead", json!({})).await;
    let nodes = c.nodes(pid).await;
    let fork = nodes.iter().find(|n| n.id == fork).unwrap();
    assert_eq!(fork.content.branch_of, Some(u2));
    assert!(fork.is_branch());

    let code = |r: Result<Value, (String, String)>| r.unwrap_err().0;
    for (params, want) in [
        (json!({"message_id": a2}), "bad_request"),
        (json!({"message_id": u2, "parent_id": a1}), "bad_request"),
        (json!({"message_id": 9999}), "not_found"),
    ] {
        let mut call = params.clone();
        call["project_id"] = json!(pid);
        assert_eq!(
            code(c.try_call("branch.create", call).await),
            want,
            "{params}"
        );
    }
}
