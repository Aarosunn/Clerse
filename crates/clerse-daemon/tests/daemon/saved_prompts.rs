use crate::harness::{Client, Env, PNG_B64};
use serde_json::{Value, json};

pub(crate) async fn save(c: &mut Client, node: i64, text: &str) -> Value {
    c.ask("inbox.save", json!({"node_id": node, "text": text}))
        .await
}

pub(crate) async fn saved(c: &mut Client, pid: i64) -> Vec<Value> {
    let list = c.ask("inbox.list_saved", json!({"project_id": pid})).await;
    list.as_array().unwrap().clone()
}

pub(crate) fn texts(prompts: &[Value]) -> Vec<&str> {
    (prompts.iter())
        .map(|p| p["text"].as_str().unwrap())
        .collect()
}

pub(crate) async fn heard(c: &mut Client) -> Value {
    let is_ours = |e: &clerse_protocol::Event| {
        serde_json::to_value(e).unwrap()["event"] == "saved_prompts_updated"
    };
    serde_json::to_value(c.wait_event(is_ours).await).unwrap()
}

pub(crate) fn was_heard(c: &Client) -> bool {
    (c.events.iter()).any(|e| serde_json::to_value(e).unwrap()["event"] == "saved_prompts_updated")
}

async fn listed_also_after_a_restart(env: &mut Env, c: &mut Client, pid: i64, want: &[&str]) {
    let before = saved(c, pid).await;
    assert_eq!(texts(&before), want);
    let places: Vec<_> = before.iter().map(|p| p["position"].clone()).collect();
    assert_eq!(places, (0..want.len()).map(Value::from).collect::<Vec<_>>());
    env.restart().await;
    *c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    assert_eq!(saved(c, pid).await, before, "after a restart");
}

#[tokio::test]
async fn saved_prompts_are_added_edited_moved_removed_and_brought_back() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    assert_eq!(saved(&mut c, pid).await, [] as [Value; 0]);

    let a = save(&mut c, root, "a").await;
    assert_eq!((&a["node_id"], &a["position"]), (&json!(root), &json!(0)));
    assert_eq!(a["created_at"], a["updated_at"]);
    let b = save(&mut c, root, " b\n").await;
    save(&mut c, root, "c").await;
    listed_also_after_a_restart(&mut env, &mut c, pid, &["a", " b\n", "c"]).await;

    let edit = json!({"saved_prompt_id": b["id"], "version": b["version"], "text": "B"});
    let edited = c.ask("inbox.update", edit).await;
    assert_eq!(
        (&edited["text"], &edited["position"]),
        (&json!("B"), &json!(1))
    );
    assert_ne!(edited["version"], b["version"]);
    listed_also_after_a_restart(&mut env, &mut c, pid, &["a", "B", "c"]).await;

    let to = |to: u32| json!({"saved_prompt_id": a["id"], "to": to});
    let moved = c.ask("inbox.move", to(2)).await;
    assert_eq!(
        (&moved["position"], &moved["version"]),
        (&json!(2), &a["version"])
    );
    listed_also_after_a_restart(&mut env, &mut c, pid, &["B", "c", "a"]).await;
    c.ask("inbox.move", to(1)).await;
    listed_also_after_a_restart(&mut env, &mut c, pid, &["B", "a", "c"]).await;

    let which = json!({"saved_prompt_id": a["id"]});
    assert_eq!(c.ask("inbox.delete", which.clone()).await, Value::Null);
    listed_also_after_a_restart(&mut env, &mut c, pid, &["B", "c"]).await;
    for (method, params) in [
        ("inbox.delete", which.clone()),
        ("inbox.move", to(0)),
        (
            "inbox.update",
            json!({"saved_prompt_id": a["id"], "version": a["version"], "text": "x"}),
        ),
    ] {
        let gone = c.try_ask(method, params).await;
        assert_eq!(gone.unwrap_err().0, "not_found", "{method}");
    }

    let back = c.ask("inbox.restore", which.clone()).await;
    assert_eq!((&back["text"], &back["position"]), (&json!("a"), &json!(1)));
    listed_also_after_a_restart(&mut env, &mut c, pid, &["B", "a", "c"]).await;
    assert_eq!(c.ask("inbox.restore", which).await, back, "nothing to do");
    assert!(env.log().is_empty(), "no reply was started: {}", env.log());
}

#[tokio::test]
async fn a_removed_prompt_comes_back_between_the_same_ones_after_a_move() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut ids = vec![];
    for text in ["a", "b", "c", "d"] {
        ids.push(save(&mut c, root, text).await["id"].clone());
    }
    c.ask("inbox.delete", json!({"saved_prompt_id": ids[1]}))
        .await;
    c.ask("inbox.move", json!({"saved_prompt_id": ids[3], "to": 0}))
        .await;
    assert_eq!(texts(&saved(&mut c, pid).await), ["d", "a", "c"]);
    c.ask("inbox.restore", json!({"saved_prompt_id": ids[1]}))
        .await;
    assert_eq!(texts(&saved(&mut c, pid).await), ["d", "a", "b", "c"]);
}

#[tokio::test]
async fn every_connection_hears_what_changed_in_a_window() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut other = env.client().await;
    other.call("project.list", json!({})).await;

    let a = save(&mut c, root, "a").await;
    let told = json!({"event": "saved_prompts_updated", "project_id": pid, "node_id": root,
        "prompts": [a]});
    assert_eq!(heard(&mut other).await, told);
    assert_eq!(heard(&mut c).await, told);

    let b = save(&mut c, root, "b").await;
    heard(&mut other).await;
    let (a, b) = (
        json!({"saved_prompt_id": a["id"]}),
        json!({"saved_prompt_id": b["id"]}),
    );
    let with = |id: &Value, more: Value| {
        let mut params = id.clone();
        let more = more.as_object().unwrap().clone();
        params.as_object_mut().unwrap().extend(more);
        params
    };
    for (method, params, want) in [
        (
            "inbox.update",
            with(&a, json!({"version": 1, "text": "A"})),
            vec!["A", "b"],
        ),
        ("inbox.move", with(&b, json!({"to": 0})), vec!["b", "A"]),
        ("inbox.delete", b.clone(), vec!["A"]),
        ("inbox.restore", b.clone(), vec!["b", "A"]),
    ] {
        c.ask(method, params).await;
        let told = heard(&mut other).await;
        assert_eq!(texts(told["prompts"].as_array().unwrap()), want, "{method}");
    }

    let same = with(&a, json!({"version": 2, "text": "A"}));
    assert_eq!(c.ask("inbox.update", same).await["version"], 2);
    c.ask("inbox.move", with(&b, json!({"to": 0}))).await;
    c.ask("inbox.restore", b).await;
    other.events.clear();
    other.call("project.list", json!({})).await;
    assert!(!was_heard(&other), "nothing changed: {:?}", other.events);

    let mut db_text = String::new();
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let mut stmt = db
        .prepare("SELECT payload_json FROM events WHERE kind = 'saved_prompts_updated'")
        .unwrap();
    for row in stmt.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        db_text.push_str(&row.unwrap());
    }
    assert!(
        !db_text.is_empty() && !db_text.contains("text"),
        "{db_text}"
    );
}

#[tokio::test]
async fn an_edit_on_an_older_version_is_a_conflict_and_changes_nothing() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut other = env.client().await;
    let first = save(&mut c, root, "first").await;
    let edit = |text: &str| {
        json!({"saved_prompt_id": first["id"], "version": first["version"], "text": text,
            "attachments": [{"kind": "file", "name": text, "data": text}]})
    };
    let theirs = other.ask("inbox.update", edit("theirs")).await;

    c.events.clear();
    let late = c.try_ask("inbox.update", edit("mine")).await;
    assert_eq!(late.unwrap_err().0, "conflict");
    assert_eq!(saved(&mut c, pid).await, std::slice::from_ref(&theirs));

    let again = json!({"saved_prompt_id": first["id"], "version": theirs["version"],
        "text": "mine"});
    let mine = c.ask("inbox.update", again).await;
    assert_eq!(mine["text"], "mine");
    assert_eq!(
        mine["attachments"], theirs["attachments"],
        "not given: kept"
    );
}

#[tokio::test]
async fn saved_prompts_stay_through_clear_and_go_and_come_back_with_their_branch() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let head = c
        .call(
            "branch.create",
            json!({"project_id": pid, "parent_id": reply}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    let in_chat = save(&mut c, reply, "in the chat").await;
    assert_eq!(in_chat["node_id"], root, "it is the window's");
    let branch_reply = c.turn(head, "beside").await;
    let in_branch = save(&mut c, branch_reply, "in the branch").await;
    assert_eq!(in_branch["node_id"], head);
    let deleted = save(&mut c, head, "removed before").await;
    c.ask("inbox.delete", json!({"saved_prompt_id": deleted["id"]}))
        .await;
    let both = [in_chat.clone(), in_branch.clone()];
    assert_eq!(saved(&mut c, pid).await, both);

    c.call("node.delete", json!({"node_id": head})).await;
    listed_also_after_a_restart(&mut env, &mut c, pid, &["in the chat"]).await;
    for (method, params) in [
        ("inbox.save", json!({"node_id": head, "text": "x"})),
        (
            "inbox.update",
            json!({"saved_prompt_id": in_branch["id"], "version": 1, "text": "x"}),
        ),
        (
            "inbox.move",
            json!({"saved_prompt_id": in_branch["id"], "to": 0}),
        ),
        ("inbox.delete", json!({"saved_prompt_id": in_branch["id"]})),
        ("inbox.restore", json!({"saved_prompt_id": deleted["id"]})),
    ] {
        let hidden = c.try_ask(method, params).await;
        assert_eq!(hidden.unwrap_err().0, "not_found", "{method}");
    }
    c.events.clear();
    c.call("node.restore", json!({"node_id": head})).await;
    let told = heard(&mut c).await;
    assert_eq!(
        (&told["node_id"], &told["prompts"]),
        (&json!(head), &json!([in_branch]))
    );
    assert_eq!(saved(&mut c, pid).await, both);

    let cleared = c.call("chat.clear", json!({"node_id": reply})).await;
    assert_eq!(cleared["session_epoch"], 1);
    assert_eq!(saved(&mut c, pid).await, both, "also of the branch it cut");
    let after = c.turn(reply, "afresh").await;
    assert_eq!(save(&mut c, after, "later").await["position"], 1);
}

#[tokio::test]
async fn an_attachment_of_a_saved_prompt_comes_back_unchanged() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let image = json!({"kind": "image", "name": "shot.png", "media_type": "image/png",
        "data": PNG_B64});
    let file = json!({"kind": "file", "name": "a.rs", "data": "fn ü() {}\n"});
    let prompt = c
        .ask(
            "inbox.save",
            json!({"node_id": root, "text": "look", "attachments": [image, file]}),
        )
        .await;
    assert!(!prompt.to_string().contains(PNG_B64), "{prompt}");
    let which = json!({"saved_prompt_id": prompt["id"]});
    c.ask("inbox.delete", which.clone()).await;
    env.restart().await;
    let mut c = env.client().await;
    assert_eq!(c.ask("inbox.restore", which).await, prompt);
    let names: Vec<_> = (prompt["attachments"].as_array().unwrap().iter())
        .map(|a| (a["name"].clone(), a["size"].clone()))
        .collect();
    assert_eq!(
        names,
        [(json!("shot.png"), json!(8)), (json!("a.rs"), json!(11))]
    );
    for (at, sent) in [&image, &file].into_iter().enumerate() {
        let id = &prompt["attachments"][at]["id"];
        let got = c.call("attachment.get", json!({"id": id})).await;
        assert_eq!((&got["data"], &got["kind"]), (&sent["data"], &sent["kind"]));
    }

    let edit = |version: u32, attachments: Value| json!({"saved_prompt_id": prompt["id"], "version": version, "attachments": attachments});
    let same = c.ask("inbox.update", edit(1, json!([image, file]))).await;
    assert_eq!(same, prompt, "nothing changed");
    let other = json!([{"kind": "note", "name": "n", "data": "other"}]);
    let edited = c.ask("inbox.update", edit(1, other)).await;
    assert_eq!(edited["text"], "look");
    assert_eq!(edited["attachments"].as_array().unwrap().len(), 1);
    assert_eq!(edited["attachments"][0]["name"], "n");
    for replaced in prompt["attachments"].as_array().unwrap() {
        let gone = c.try_call("attachment.get", json!({"id": replaced["id"]}));
        assert_eq!(gone.await.unwrap_err().0, "not_found");
    }
    let none = c.ask("inbox.update", edit(2, json!([]))).await;
    assert_eq!(none.get("attachments"), None);
    assert_eq!(saved(&mut c, pid).await, [none]);
}

#[tokio::test]
async fn what_a_message_may_not_be_is_not_saved_for_later() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let kept = save(&mut c, root, "kept").await;
    let id = &kept["id"];
    let bad = json!([{"kind": "image", "name": "a", "media_type": "image/png", "data": "no!"}]);
    for (method, params, code) in [
        (
            "inbox.save",
            json!({"node_id": root, "text": " \n"}),
            "bad_request",
        ),
        (
            "inbox.save",
            json!({"node_id": root, "text": "x".repeat(1_000_001)}),
            "bad_request",
        ),
        (
            "inbox.save",
            json!({"node_id": root, "text": "x", "attachments": bad}),
            "bad_request",
        ),
        (
            "inbox.save",
            json!({"node_id": 999, "text": "x"}),
            "not_found",
        ),
        (
            "inbox.update",
            json!({"saved_prompt_id": id, "version": 1, "text": ""}),
            "bad_request",
        ),
        (
            "inbox.update",
            json!({"saved_prompt_id": id, "version": 1, "text": "x", "attachments": bad}),
            "bad_request",
        ),
        (
            "inbox.update",
            json!({"saved_prompt_id": 999, "version": 1, "text": "x"}),
            "not_found",
        ),
        (
            "inbox.move",
            json!({"saved_prompt_id": id, "to": 1}),
            "bad_request",
        ),
        (
            "inbox.restore",
            json!({"saved_prompt_id": 999}),
            "not_found",
        ),
        ("inbox.list_saved", json!({"project_id": 999}), "not_found"),
    ] {
        let refused = c.try_ask(method, params).await;
        assert_eq!(refused.unwrap_err().0, code, "{method}");
    }
    assert_eq!(saved(&mut c, pid).await, [kept]);
}

#[tokio::test]
async fn a_saved_prompt_waits_beside_a_running_reply_and_blocks_nothing() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "run"}))
        .await;
    let request = c.control_request().await;
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    let prompt = save(&mut c, reply, "later").await;
    c.call(
        "permission.respond",
        json!({"request_id": request.request_id, "decision": "deny"}),
    )
    .await;
    c.finished(reply).await;
    c.parked().await;
    assert_eq!(c.nodes(pid).await.len(), 2, "nothing was sent");
    assert_eq!(saved(&mut c, pid).await, [prompt]);
}

#[tokio::test]
async fn an_edit_that_changes_nothing_is_no_new_version() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let prompt = save(&mut c, root, "a").await;
    heard(&mut c).await;
    for more in [
        json!({"attachments": []}),
        json!({"attachments": [], "text": "a"}),
        json!({}),
    ] {
        let mut params = json!({"saved_prompt_id": prompt["id"], "version": 1});
        let more = more.as_object().unwrap().clone();
        params.as_object_mut().unwrap().extend(more);
        assert_eq!(c.ask("inbox.update", params).await, prompt);
    }
    assert_eq!(saved(&mut c, pid).await, [prompt]);
    assert!(!was_heard(&c), "{:?}", c.events);
}

#[tokio::test]
async fn a_connection_that_follows_no_workspace_hears_that_a_deleted_branch_took_its_prompts() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut heads = vec![];
    let mut reply = c.turn(root, "go").await;
    for _ in 0..3 {
        let at = json!({"project_id": pid, "parent_id": reply});
        let head = c.call("branch.create", at).await["id"].as_i64().unwrap();
        reply = c.turn(head, "beside").await;
        save(&mut c, head, "later").await;
        heads.push(head);
    }
    save(&mut c, root, "stays").await;
    c.call("node.delete", json!({"node_id": heads[2]})).await;
    let mut hub = env.client().await;
    assert_eq!(saved(&mut hub, pid).await.len(), 3);

    c.call("node.delete", json!({"node_id": heads[0]})).await;
    let mut told = vec![];
    for _ in 0..2 {
        let event = heard(&mut hub).await;
        assert_eq!(event["prompts"], json!([]));
        told.push(event["node_id"].as_i64().unwrap());
    }
    assert_eq!(told, heads[..2]);
    hub.call("project.list", json!({})).await;
    assert!(
        !was_heard(&hub),
        "only what was hidden now: {:?}",
        hub.events
    );
}

#[tokio::test]
async fn a_branch_comes_back_also_when_its_saved_prompts_cannot_be_read() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let at = json!({"project_id": pid, "parent_id": reply});
    let head = c.call("branch.create", at).await["id"].clone();
    c.call("node.delete", json!({"node_id": head})).await;
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    db.execute_batch("ALTER TABLE saved_prompts RENAME TO broken")
        .unwrap();
    let back = c.call("node.restore", json!({"node_id": head})).await;
    assert_eq!(back[0]["id"], head);
}

#[tokio::test]
async fn the_id_of_a_replaced_attachment_is_never_given_to_another_one() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let with = |data: &str| {
        json!({"node_id": root, "text": "look",
            "attachments": [{"kind": "file", "name": "f", "data": data}]})
    };
    let first = c.ask("inbox.save", with("first")).await;
    let cleared = json!({"saved_prompt_id": first["id"], "version": 1, "attachments": []});
    c.ask("inbox.update", cleared).await;
    let second = c.ask("inbox.save", with("second")).await;
    let old = &first["attachments"][0]["id"];
    assert_ne!(&second["attachments"][0]["id"], old);
    let gone = c.try_call("attachment.get", json!({"id": old})).await;
    assert_eq!(gone.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn a_change_that_is_answered_with_an_error_was_not_made() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let kept = save(&mut c, root, "kept").await;
    let removed = json!({"saved_prompt_id": save(&mut c, root, "removed").await["id"]});
    c.ask("inbox.delete", removed.clone()).await;
    c.call("project.list", json!({})).await;
    c.events.clear();

    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let rename = |from: &str, to: &str| {
        db.execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
            .unwrap();
    };
    rename("saved_prompt_attachments", "broken");
    for (method, params) in [
        ("inbox.save", json!({"node_id": root, "text": "again"})),
        ("inbox.restore", removed),
    ] {
        let failed = c.try_ask(method, params).await;
        assert_eq!(failed.unwrap_err().0, "internal", "{method}");
    }
    rename("broken", "saved_prompt_attachments");
    assert_eq!(saved(&mut c, pid).await, [kept]);
    assert!(!was_heard(&c), "{:?}", c.events);
}

#[tokio::test]
async fn a_branch_is_deleted_also_when_saved_prompts_cannot_be_read() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let at = json!({"project_id": pid, "parent_id": reply});
    let head = c.call("branch.create", at).await["id"].clone();
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    db.execute_batch("ALTER TABLE saved_prompts RENAME TO broken")
        .unwrap();
    c.call("node.delete", json!({"node_id": head})).await;
    assert!(c.nodes(pid).await.iter().all(|n| head != n.id));
}
