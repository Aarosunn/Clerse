//! Views and links (ADR 0011).

use crate::harness::{Client, Env, PNG_B64, last_stdin, setting};
use clerse_protocol::{Event, Node, ViewState};
use serde_json::{Value, json};

#[tokio::test]
async fn views_are_stored_updated_and_soft_deleted_across_restarts() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let note = json!({"kind": "note", "title": "idea", "text": "try x"});
    let v = c
        .call(
            "view.create",
            json!({"project_id": pid, "node_id": a1, "linked_id": root, "item": note}),
        )
        .await;
    let id = v["id"].as_i64().unwrap();
    assert_eq!(
        (v["state"].as_str(), v["linked_id"].as_i64()),
        (Some("open"), Some(root))
    );
    c.wait_event(|e| matches!(e, Event::ViewUpdated { view } if view.id == id))
        .await;
    let v = c
        .call(
            "view.update",
            json!({"view_id": id, "state": "minimised", "unlink": true}),
        )
        .await;
    assert_eq!(v["state"], "minimised");
    assert!(v.get("linked_id").is_none(), "{v}");
    // Bad input never reaches the table.
    for (m, p, code) in [
        (
            "view.create",
            json!({"project_id": pid, "item": {"kind": "terminal", "title": "t"}}),
            "bad_request",
        ),
        (
            "view.create",
            json!({"project_id": pid, "item": {"kind": "image", "title": "i",
                "media_type": "image/tiff", "data": "AAAA"}}),
            "bad_request",
        ),
        (
            "view.create",
            json!({"project_id": pid, "linked_id": 999, "item": {"kind": "note", "title": "t"}}),
            "not_found",
        ),
        (
            "view.update",
            json!({"view_id": id, "linked_id": root, "unlink": true}),
            "bad_request",
        ),
        (
            "view.update",
            json!({"view_id": 999, "state": "open"}),
            "not_found",
        ),
    ] {
        let e = c.try_call(m, p.clone()).await.unwrap_err();
        assert_eq!(e.0, code, "{m} {p}: {e:?}");
    }
    assert_eq!(
        c.call("view.list", json!({"project_id": pid}))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Soft delete: hidden, kept across a restart, restorable with its state.
    c.call("view.delete", json!({"view_id": id})).await;
    c.wait_event(|e| matches!(e, Event::ViewDeleted { view_id } if *view_id == id))
        .await;
    assert_eq!(
        c.call("view.list", json!({"project_id": pid})).await,
        json!([])
    );
    let again = c.try_call("view.delete", json!({"view_id": id})).await;
    assert_eq!(again.unwrap_err().0, "not_found");
    let upd = c
        .try_call("view.update", json!({"view_id": id, "state": "open"}))
        .await;
    assert_eq!(upd.unwrap_err().0, "not_found");
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let back = c.call("view.restore", json!({"view_id": id})).await;
    assert_eq!(back["state"], "minimised");
    let list = c.call("view.list", json!({"project_id": pid})).await;
    assert_eq!(list[0]["item"]["text"], "try x");
    assert_eq!(list[0]["node_id"], a1);
}

#[tokio::test]
async fn view_events_are_logged_without_their_image_bytes() {
    // review-p2: every `view.update` (a minimise, a link click) emits the whole View; the event
    // log must not get a copy of each image tab every time. Subscribers still get the bytes.
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let v = c
        .call(
            "view.create",
            json!({"project_id": pid, "item": {"kind": "image", "title": "shot",
                "media_type": "image/png", "data": PNG_B64}}),
        )
        .await;
    for state in ["minimised", "open", "hidden"] {
        c.call("view.update", json!({"view_id": v["id"], "state": state}))
            .await;
    }
    let ev = c
        .wait_event(|e| matches!(e, Event::ViewUpdated { view } if view.state == ViewState::Hidden))
        .await;
    let Event::ViewUpdated { view } = ev else {
        unreachable!()
    };
    assert_eq!(view.item.data.as_deref(), Some(PNG_B64));
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let (rows, with_bytes): (i64, i64) = db
        .query_row(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE instr(payload_json, ?1) > 0)
             FROM events WHERE kind = 'view_updated'",
            [PNG_B64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((rows, with_bytes), (4, 0));
    // review-p4 low: events without a View are logged as sent (no stray `"view":{"item":null}`).
    let stray: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM events WHERE instr(payload_json, '\"item\":null') > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stray, 0);
}

#[tokio::test]
async fn a_linked_view_sent_with_a_stopped_turn_is_sent_again_from_its_reply() {
    // review-p4: the attachment rows are written before the process starts; a turn stopped (or
    // failed) before its answer never gave Claude the View, so the next send must carry it.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call(
        "view.create",
        json!({"project_id": pid, "linked_id": root,
            "item": {"kind": "note", "title": "idea", "text": "try x"}}),
    )
    .await;
    let send = async |c: &mut Client, from: i64, prompt: &str| {
        let started = c
            .call("turn.send", json!({"node_id": from, "prompt": prompt}))
            .await;
        c.control_request().await;
        started["assistant_node"]["id"].as_i64().unwrap()
    };
    let a1 = send(&mut c, root, "write").await;
    assert!(last_stdin(&env).contains("try x"), "{}", last_stdin(&env));
    c.call("turn.cancel", json!({})).await;
    c.wait_event(|e| matches!(e, Event::Error { node_id: Some(n), .. } if *n == a1))
        .await;
    send(&mut c, a1, "again").await;
    assert!(last_stdin(&env).contains("try x"), "{}", last_stdin(&env));
}

/// A new session that gets the chat as text has no linked View: the replay only names it.
#[tokio::test]
async fn linked_views_go_again_when_the_history_goes_as_text() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call(
        "view.create",
        json!({"project_id": pid, "linked_id": root,
            "item": {"kind": "note", "title": "idea", "text": "try x"}}),
    )
    .await;
    let a1 = c.turn(root, "hi").await;
    let a2 = c.turn(a1, "next").await;
    assert!(!last_stdin(&env).contains("try x"), "it is known");
    let cli = async |c: &mut Client, bin: serde_json::Value| {
        c.call(
            "settings.set",
            json!({"scope": "global", "key": "claude_bin", "value": bin}),
        )
        .await;
    };
    cli(&mut c, json!(env.dir.path().join("no-such-claude"))).await;
    let started = (c.call("turn.send", json!({"node_id": a2, "prompt": "and?"}))).await;
    let failed = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Error { node_id: Some(n), .. } if *n == failed))
        .await;
    cli(&mut c, json!("")).await;
    let a4 = c.turn(failed, "again").await;
    let line = last_stdin(&env);
    assert!(
        line.contains("Earlier conversation") && line.contains("try x"),
        "{line}"
    );
    c.turn(a4, "once is enough").await;
    assert!(!last_stdin(&env).contains("try x"), "{}", last_stdin(&env));
}

/// That a View is not linked any more means no news of it, not that it was never said.
#[tokio::test]
async fn the_history_as_text_tells_the_views_that_no_longer_go_along() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut ids = vec![];
    for text in ["still linked", "since unlinked", "since deleted"] {
        let made = c
            .call(
                "view.create",
                json!({"project_id": pid, "linked_id": root,
                    "item": {"kind": "note", "title": "idea", "text": text}}),
            )
            .await;
        ids.push(made["id"].clone());
    }
    let a1 = c.turn(root, "hi").await;
    let unlink = json!({"view_id": ids[1], "unlink": true});
    c.call("view.update", unlink).await;
    c.call("view.delete", json!({"view_id": ids[2]})).await;
    let gone = json!(env.dir.path().join("no-such-claude"));
    setting(&mut c, "claude_bin", gone).await;
    let started = (c.call("turn.send", json!({"node_id": a1, "prompt": "and?"}))).await;
    let failed = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Error { node_id: Some(n), .. } if *n == failed))
        .await;
    setting(&mut c, "claude_bin", json!("")).await;
    c.turn(failed, "again").await;
    let line = last_stdin(&env);
    assert!(line.contains("Earlier conversation"), "{line}");
    for text in ["still linked", "since unlinked", "since deleted"] {
        assert_eq!(line.matches(text).count(), 1, "{text}: {line}");
    }
}

/// The same when it turns out only later that the session is gone.
#[tokio::test]
async fn linked_views_go_again_when_the_session_is_gone() {
    let env = Env::with_resumed("allow", "gone").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    setting(&mut c, "max_live_processes", json!(0)).await;
    for text in ["try x", "try y"] {
        c.call(
            "view.create",
            json!({"project_id": pid, "linked_id": root,
                "item": {"kind": "note", "title": "idea", "text": text}}),
        )
        .await;
    }
    let a1 = c.turn(root, "hi").await;
    // This one goes with the message itself: it is not there twice.
    c.call(
        "view.create",
        json!({"project_id": pid, "linked_id": root,
            "item": {"kind": "note", "title": "idea", "text": "try z"}}),
    )
    .await;
    c.turn(a1, "next").await;
    let line = last_stdin(&env);
    assert!(line.contains("Earlier conversation"), "{line}");
    for text in ["try x", "try y", "try z"] {
        assert_eq!(line.matches(text).count(), 1, "{text}: {line}");
    }
}

#[tokio::test]
async fn linked_views_go_into_the_context_when_missing_or_changed_and_unlinked_ones_never() {
    // Appended before a message when missing from the chat's context or
    // changed since last sent; what was sent is read back from the chain's own attachments.
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let linked = c
        .call(
            "view.create",
            json!({"project_id": pid, "linked_id": root,
                "item": {"kind": "note", "title": "idea", "text": "try x"}}),
        )
        .await;
    c.call(
        "view.create",
        json!({"project_id": pid, "item": {"kind": "note", "title": "secret", "text": "unlinked-text"}}),
    )
    .await;
    // A Claude-made tab is read from its tool call in the DAG (recorded `allow`: one Bash call).
    let tool = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == a1)
        .unwrap()
        .content
        .tools[0]
        .clone();
    let own_tool = c
        .call(
            "view.create",
            json!({"project_id": pid, "linked_id": root, "item": {"kind": "output",
                "title": "ls", "node_id": a1, "tool_use_id": tool.id}}),
        )
        .await;
    let a2 = c.turn(a1, "next").await;
    let line = last_stdin(&env);
    assert!(line.contains("try x") && line.contains("next"), "{line}");
    let out = tool.result.unwrap();
    let probe = out.lines().next().unwrap();
    // `ls` was made by `a1` on this chat's own session chain (`t.from === T`): skipped here.
    assert!(
        !line.contains(&probe.replace('"', "\\\"")),
        "self-made tool tab must be skipped on its own chat: {probe} in {line}"
    );
    assert!(!line.contains("unlinked-text"), "{line}");
    let nodes = c.nodes(pid).await;
    let u2 = nodes
        .iter()
        .find(|n| n.id == a2)
        .unwrap()
        .parent_id
        .unwrap();
    let u2 = nodes.iter().find(|n| n.id == u2).unwrap();
    let names: Vec<_> = u2
        .content
        .attachments
        .iter()
        .map(|a| (a.name.as_str(), a.view_id))
        .collect();
    assert_eq!(names, [("idea", linked["id"].as_i64())]);
    // Re-link the Claude-made tool tab to another chat: that chat does not have `a1`, so `tool_text`
    // resolves it from the DAG and sends it once.
    let root2 = c.new_chat(pid).await;
    c.call(
        "view.update",
        json!({"view_id": own_tool["id"], "linked_id": root2}),
    )
    .await;
    let b1 = c.turn(root2, "other chat").await;
    let line2 = last_stdin(&env);
    assert!(
        line2.contains(&probe.replace('"', "\\\"")),
        "other chat must receive resolved tool tab: {probe} in {line2}"
    );
    c.turn(b1, "other again").await;
    assert!(
        !last_stdin(&env).contains(&probe.replace('"', "\\\"")),
        "{}",
        last_stdin(&env)
    );
    // Unchanged: not sent again.
    let a3 = c.turn(a2, "again").await;
    assert!(!last_stdin(&env).contains("try x"), "{}", last_stdin(&env));
    // Changed: sent again once, then not resent on the next turn.
    c.call(
        "view.update",
        json!({"view_id": linked["id"], "item": {"kind": "note", "title": "idea", "text": "try y"}}),
    )
    .await;
    let a4 = c.turn(a3, "more").await;
    assert!(last_stdin(&env).contains("try y"), "{}", last_stdin(&env));
    c.turn(a4, "still unchanged").await;
    assert!(!last_stdin(&env).contains("try y"), "{}", last_stdin(&env));
    // A fork from before it was sent does not have it in its context: sent there too.
    c.turn(a1, "fork").await;
    let line = last_stdin(&env);
    assert!(line.contains("try y") && line.contains("fork"), "{line}");
    // Unlinked: nothing more.
    c.call("view.update", json!({"view_id": linked["id"], "unlink": true, "item": {"kind": "note", "title": "idea", "text": "try z"}}))
        .await;
    c.turn(a3, "last").await;
    assert!(!last_stdin(&env).contains("try z"), "{}", last_stdin(&env));
}

#[tokio::test]
async fn a_linked_note_with_no_text_is_not_sent_until_it_has_some() {
    // Artifact `vwLinkedTo`: a note is skipped while blank; once written it goes, named by its
    // first line (the editor saves with `view.update`).
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let note = c
        .call(
            "view.create",
            json!({"project_id": pid, "linked_id": root,
                "item": {"kind": "note", "title": "note", "text": "  \n"}}),
        )
        .await;
    let a2 = c.turn(a1, "empty").await;
    let nodes = c.nodes(pid).await;
    let user = |id| {
        let parent = nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .parent_id
            .unwrap();
        nodes
            .iter()
            .find(|n| n.id == parent)
            .unwrap()
            .content
            .attachments
            .len()
    };
    assert_eq!(user(a2), 0, "a blank note sends nothing");
    c.call(
        "view.update",
        json!({"view_id": note["id"], "item": {"kind": "note", "title": "retry idea", "text": "retry idea\nmore"}}),
    )
    .await;
    c.turn(a2, "written").await;
    let line = last_stdin(&env);
    assert!(
        line.contains("retry idea") && line.contains("more"),
        "{line}"
    );
}

#[tokio::test]
async fn a_linked_view_sends_only_the_changed_views_and_keeps_the_message_limits() {
    // review-p2: editing a note must not re-send a linked image; linked Views count
    // toward the message limits (refused up front, like a client's own attachments).
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let image =
        json!({"kind": "image", "title": "shot", "media_type": "image/png", "data": PNG_B64});
    let note = |t: &str| json!({"kind": "note", "title": "idea", "text": t});
    let make = async |c: &mut Client, item: Value| {
        c.call(
            "view.create",
            json!({"project_id": pid, "linked_id": root, "item": item}),
        )
        .await
    };
    make(&mut c, image).await;
    let v = make(&mut c, note("try x")).await;
    let names = |nodes: &[Node], a: i64| -> Vec<String> {
        let u = nodes.iter().find(|n| n.id == a).unwrap().parent_id.unwrap();
        let u = nodes.iter().find(|n| n.id == u).unwrap();
        u.content
            .attachments
            .iter()
            .map(|a| a.name.clone())
            .collect()
    };
    let a2 = c.turn(a1, "next").await;
    assert_eq!(names(&c.nodes(pid).await, a2), ["shot", "idea"]);
    c.call(
        "view.update",
        json!({"view_id": v["id"], "item": note("try y")}),
    )
    .await;
    let a3 = c.turn(a2, "more").await;
    assert_eq!(names(&c.nodes(pid).await, a3), ["idea"]);
    assert!(!last_stdin(&env).contains(PNG_B64), "{}", last_stdin(&env));
    // Five 250 kB notes: over the 1 MB text total of one message.
    let big = "x".repeat(250_000);
    for i in 0..5 {
        let item = json!({"kind": "note", "title": format!("n{i}"), "text": big});
        let id = make(&mut c, item).await["id"].as_i64().unwrap();
        // This client reads only while it waits: take each large event before writing more.
        c.wait_event(|e| matches!(e, Event::ViewUpdated { view } if view.id == id))
            .await;
    }
    let err = c
        .try_call("turn.send", json!({"node_id": a3, "prompt": "go"}))
        .await
        .unwrap_err();
    assert_eq!(err.0, "bad_request", "{err:?}");
    assert!(err.1.contains("linked"), "{err:?}");
}

#[tokio::test]
async fn a_linked_view_tracks_seen_state_independently_per_chat() {
    // Artifact `seenBy(T)`: each chat keeps its own seen state for linked View tabs, persisting
    // across unlink/relink and daemon restarts; editing a note resends once to each chat.
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root1) = c.setup(&env.proj()).await;
    let root2 = c.new_chat(pid).await;
    let a1 = c.turn(root1, "chat1 start").await;
    let b1 = c.turn(root2, "chat2 start").await;

    let v = c
        .call(
            "view.create",
            json!({"project_id": pid, "linked_id": root1,
                "item": {"kind": "note", "title": "first version", "text": "first version\nbody one"}}),
        )
        .await;
    let vid = v["id"].as_i64().unwrap();

    // Chat 1 receives it once, not twice.
    let a2 = c.turn(a1, "c1 t2").await;
    assert!(
        last_stdin(&env).contains("body one"),
        "{}",
        last_stdin(&env)
    );
    let a3 = c.turn(a2, "c1 t3").await;
    assert!(
        !last_stdin(&env).contains("body one"),
        "{}",
        last_stdin(&env)
    );

    // Re-link the same View to Chat 2: Chat 2 has not seen it, so it gets it once.
    c.call("view.update", json!({"view_id": vid, "linked_id": root2}))
        .await;
    let b2 = c.turn(b1, "c2 t2").await;
    assert!(
        last_stdin(&env).contains("body one"),
        "{}",
        last_stdin(&env)
    );
    let b3 = c.turn(b2, "c2 t3").await;
    assert!(
        !last_stdin(&env).contains("body one"),
        "{}",
        last_stdin(&env)
    );

    // Re-link back to Chat 1 and restart daemon: Chat 1 still remembers seeing it.
    c.call("view.update", json!({"view_id": vid, "linked_id": root1}))
        .await;
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let a4 = c.turn(a3, "c1 after restart").await;
    assert!(
        !last_stdin(&env).contains("body one"),
        "{}",
        last_stdin(&env)
    );

    // Edit the note (via `view.update` as C2b does): Chat 1 gets the edit once, then Chat 2 gets
    // it independently once when re-linked.
    c.call(
        "view.update",
        json!({"view_id": vid,
            "item": {"kind": "note", "title": "second version", "text": "second version\nbody two"}}),
    )
    .await;
    let a5 = c.turn(a4, "c1 edited").await;
    assert!(
        last_stdin(&env).contains("body two"),
        "{}",
        last_stdin(&env)
    );
    c.turn(a5, "c1 after edit").await;
    assert!(
        !last_stdin(&env).contains("body two"),
        "{}",
        last_stdin(&env)
    );

    c.call("view.update", json!({"view_id": vid, "linked_id": root2}))
        .await;
    let b4 = c.turn(b3, "c2 edited").await;
    assert!(
        last_stdin(&env).contains("body two"),
        "{}",
        last_stdin(&env)
    );
    c.turn(b4, "c2 after edit").await;
    assert!(
        !last_stdin(&env).contains("body two"),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn a_linked_progress_tab_resends_when_its_plan_changes() {
    // Artifact `vwSig`: a Progress tab's signature includes the plan items; when a plan changes
    // (here via recorded `plan_tasks` + `btw_tasks` ticking task #3 back to pending), a linked
    // chat gets the updated Progress tab once.
    let env = Env::with_aside("plan_tasks", "btw_tasks", "").await;
    let mut c = env.client().await;
    let (pid, root1) = c.setup(&env.proj()).await;
    let root2 = c.new_chat(pid).await;
    let a1 = c.turn(root1, "plan it").await;
    let b1 = c.turn(root2, "start chat 2").await;

    c.call(
        "view.create",
        json!({"project_id": pid, "node_id": a1, "linked_id": root2,
            "item": {"kind": "progress", "title": "progress"}}),
    )
    .await;

    // First send on Chat 2: includes Chat 1's 3 completed plan tasks.
    let b2 = c.turn(b1, "check progress").await;
    let line = last_stdin(&env);
    assert!(
        line.contains("Choose file name for hello-world script") && line.contains("[x] #3"),
        "{line}"
    );
    // Unchanged plan: not resent.
    let b3 = c.turn(b2, "still same").await;
    assert!(
        !last_stdin(&env).contains("Choose file name for hello-world script"),
        "{}",
        last_stdin(&env)
    );

    // A btw ticks task #3 from completed back to pending on Chat 1.
    let aside = c
        .call(
            "aside.ask",
            json!({"node_id": a1, "prompt": "set task 3 back to pending"}),
        )
        .await;
    c.wait_event(|e| matches!(e, Event::PlanUpdated { node_id, .. } if *node_id == a1))
        .await;
    c.aside_done(aside["id"].as_i64().unwrap()).await;

    // Chat 2 now receives the updated plan once, then suppresses it again.
    let b4 = c.turn(b3, "see update").await;
    let line = last_stdin(&env);
    assert!(
        line.contains("Choose file name for hello-world script") && line.contains("[ ] #3"),
        "{line}"
    );
    c.turn(b4, "no change").await;
    assert!(
        !last_stdin(&env).contains("Choose file name for hello-world script"),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn a_branch_linked_view_is_not_sent_to_main_or_sibling_branch() {
    // A View linked only to branch B is never sent on the parent/main chat or a sibling branch;
    // an unlinked View made on branch B is never sent anywhere. Branch B itself (a chat window in
    // Rust) gets the View linked to it once.
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "root turn").await;
    let a2 = c.turn(a1, "main turn").await;

    let br_b = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let ba1 = c.turn(br_b, "branch B start").await;
    let br_c = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let ca1 = c.turn(br_c, "branch C start").await;

    c.call(
        "view.create",
        json!({"project_id": pid, "node_id": ba1, "linked_id": br_b,
            "item": {"kind": "note", "title": "b-note", "text": "only-branch-b"}}),
    )
    .await;
    c.call(
        "view.create",
        json!({"project_id": pid, "node_id": ba1,
            "item": {"kind": "note", "title": "unlinked", "text": "branch-unlinked"}}),
    )
    .await;

    // Parent/main chat and sibling branch C never receive it.
    c.turn(a2, "main continues").await;
    assert!(
        !last_stdin(&env).contains("only-branch-b")
            && !last_stdin(&env).contains("branch-unlinked"),
        "{}",
        last_stdin(&env)
    );
    c.turn(ca1, "branch C continues").await;
    assert!(
        !last_stdin(&env).contains("only-branch-b")
            && !last_stdin(&env).contains("branch-unlinked"),
        "{}",
        last_stdin(&env)
    );

    // Branch B receives its own linked View once (and never the unlinked one).
    let ba2 = c.turn(ba1, "branch B continues").await;
    let line = last_stdin(&env);
    assert!(
        line.contains("only-branch-b") && !line.contains("branch-unlinked"),
        "{line}"
    );
    c.turn(ba2, "branch B again").await;
    assert!(
        !last_stdin(&env).contains("only-branch-b"),
        "{}",
        last_stdin(&env)
    );
}

/// A card made in a branch outlives it: with the reply gone from `node.list`, the View carries
/// the tool call itself, until the branch is back.
#[tokio::test]
async fn a_deleted_branchs_card_keeps_its_call() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let b = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let reply = c.turn(b, "run it").await;
    let nodes = c.nodes(pid).await;
    let tool = nodes.iter().find(|n| n.id == reply).unwrap().content.tools[0].clone();
    let item = json!({"kind": "output", "title": "out", "node_id": reply, "tool_use_id": tool.id});
    let v = c
        .call(
            "view.create",
            json!({"project_id": pid, "node_id": reply, "item": item}),
        )
        .await;
    assert!(v.get("call").is_none(), "the node has it: {v}");
    let id = v["id"].as_i64().unwrap();

    c.call("node.delete", json!({"node_id": b})).await;
    // Before the nodes go, so no client shows an empty card in between.
    let first = c
        .wait_event(|e| {
            matches!(e, Event::NodeDeleted { .. })
                || matches!(e, Event::ViewUpdated { view } if view.call.is_some())
        })
        .await;
    assert!(
        matches!(&first, Event::ViewUpdated { view } if view.id == id && view.call.as_ref() == Some(&tool)),
        "{first:?}"
    );
    let listed = c.call("view.list", json!({"project_id": pid})).await;
    assert_eq!(listed[0]["call"], json!(tool));
    // A change of the card in the meantime does not lose it.
    let moved = c
        .call("view.update", json!({"view_id": id, "state": "minimised"}))
        .await;
    assert_eq!(moved["call"], json!(tool));

    c.call("node.restore", json!({"node_id": b})).await;
    c.wait_event(|e| matches!(e, Event::NodeCreated { node } if node.id == reply))
        .await;
    c.wait_event(
        |e| matches!(e, Event::ViewUpdated { view } if view.id == id && view.call.is_none()),
    )
    .await;
}
