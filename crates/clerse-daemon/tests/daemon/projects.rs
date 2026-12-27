use crate::harness::{Client, Env, wire_code};
use clerse_protocol::{ErrorCode, Event};
use serde_json::{Value, json};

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
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["state"], "archived");
    assert_eq!(c.nodes(pid).await.len(), 1);
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(listed[0]["state"], "archived");
    assert_eq!(listed[0]["collection_id"], side);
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
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "project.update",
        json!({"project_id": pid, "state": "archived"}),
    )
    .await;

    let bad = c
        .try_call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    assert_eq!(bad.unwrap_err().0, "busy");
    assert_eq!(
        c.call("project.list", json!({})).await[0]["state"],
        "archived"
    );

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
    assert!(listed[0]["restored_at"].is_i64(), "{listed}");

    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;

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

pub(super) async fn updated_until_list_change(c: &mut Client) -> Vec<i64> {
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
    c.call("collection.add", json!({"name": "Mark 1"})).await;
    assert_eq!(updated_until_list_change(&mut c).await, [a, b]);
    assert_eq!(
        c.call("project.update_many", json!({"updates": []})).await,
        json!([])
    );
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
    assert!(again["restored_at"].is_i64(), "{again}");
    let listed = c.call("project.list", json!({})).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert!(listed[0].get("state").is_none(), "{listed}");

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
        (
            sections(1, json!({"col": {"leaf": {"branch": 5}}})),
            "bad_request",
        ),
        (
            sections(1, json!({"tree": {"leaf": "chat"}})),
            "bad_request",
        ),
        (
            sections(
                1,
                json!({"tree": {"leaf": {"branch": 5}},
                    "away": [{"tile": {"branch": 5}, "beside": [], "side": "right", "share": 0.5}]}),
            ),
            "bad_request",
        ),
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
    let kept: String = env.db().value(
        "SELECT value_json FROM settings WHERE scope = ?1 AND key LIKE 'canvas_layout_unread:%'",
        [format!("project:{pid2}")],
    );
    assert!(kept.contains(r#""zoom":0.0"#), "{kept}");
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
async fn a_canvas_with_the_old_window_list_still_opens() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let scope = format!("project:{pid}");
    let layout = json!({"camera": {"x": -5.0, "y": 3.0, "zoom": 0.5},
        "sections": [{"root": root, "x": 5.0, "y": 0.0, "w": 900.0, "h": 700.0,
            "chat_w": 872.0, "col": {"leaf": "chat"}}]});
    let mut old = layout.clone();
    old["windows"] = json!([
        {"kind": "terminal", "id": 1, "x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
        {"kind": "view", "id": 2, "x": 0.0, "y": 0.0, "w": -1.0, "h": 1.0}]);
    let stored = json!({"scope": scope, "key": "canvas_layout", "value": old});
    c.call("settings.set", stored).await;
    let get = json!({"project_id": pid});
    assert_eq!(c.call("canvas.get", get.clone()).await, layout);
    let unread: i64 = env.db().value(
        "SELECT count(*) FROM settings WHERE scope = ?1 AND key LIKE 'canvas_layout_unread:%'",
        [&scope],
    );
    assert_eq!(unread, 0, "it was not set aside");

    let set = json!({"project_id": pid, "layout": old});
    assert_eq!(c.call("canvas.set", set).await, json!(null));
    let kept: String = env.db().value(
        "SELECT value_json FROM settings WHERE scope = ?1 AND key = 'canvas_layout'",
        [&scope],
    );
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), layout);
}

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
