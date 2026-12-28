use crate::harness::{Client, Env, wire_code};
use clerse_protocol::{ErrorCode, Event};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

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
    let empty = json!({});
    assert_eq!(
        c.call("canvas.get", json!({"project_id": pid})).await,
        empty
    );
    let layout = json!({"camera": {"x": -5.0, "y": 3.0, "zoom": 0.5},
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
            "value": {"camera": {"x": 0.0, "y": 0.0, "zoom": 0.0}}}),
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
    let section = json!({"sections": [{"root": root, "x": 5.0, "y": 0.0,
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

fn names_in(folder: &Path) -> Vec<String> {
    let all = std::fs::read_dir(folder).into_iter().flatten();
    let mut names: Vec<_> = all
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_blank_project_has_a_folder_of_its_own() {
    let env = Env::new("allow").await;
    let (mut c, mut hub) = (env.client().await, env.client().await);
    let work = c.call("collection.add", json!({"name": "Work"})).await["id"].clone();
    for (n, folder) in ["x", "x-2"].into_iter().enumerate() {
        let home = env.clerse_home().join(folder);
        let new = json!({"name": " x ", "collection_id": work});
        let mut p = c.ask("project.create", new).await;
        assert!(p["created_at"].is_i64(), "{p}");
        let made = p["created_at"].take();
        let want = json!({"id": n + 1, "name": "x", "path": home, "home": home,
            "rules_go": "clerse", "collection_id": work, "created_at": null});
        assert_eq!(p, want);
        p["created_at"] = made;
        let told = hub
            .wait_event(|e| matches!(e, Event::ProjectUpdated { .. }))
            .await;
        assert_eq!(serde_json::to_value(told).unwrap()["project"], p);
        assert_eq!(names_in(&home), ["AGENTS.md", "CLAUDE.md"]);
        assert_eq!(std::fs::read_to_string(home.join("CLAUDE.md")).unwrap(), "");
        let link = std::fs::read_link(home.join("AGENTS.md")).unwrap();
        assert_eq!(link, Path::new("CLAUDE.md"));
    }
    let mode = std::fs::metadata(env.clerse_home()).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o700, "only its user reads the rules");
    let away = json!({"project_id": 1, "state": "archived"});
    c.call("project.update", away).await;
    assert_eq!(names_in(&env.clerse_home()), ["x", "x-2"]);
}

#[tokio::test]
async fn a_blank_project_without_a_name_gets_the_first_free_number() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    c.ask("project.create", json!({"name": "Project 2"})).await;
    let mut names = vec![];
    for new in [json!({}), json!({"name": "  "}), json!({})] {
        let p = c.ask("project.create", new).await;
        let away = json!({"project_id": p["id"], "state": "archived"});
        c.call("project.update", away).await;
        names.push(p["name"].clone());
    }
    assert_eq!(names, ["Project 1", "Project 3", "Project 4"]);
    let folders = ["Project-1", "Project-2", "Project-3", "Project-4"];
    assert_eq!(names_in(&env.clerse_home()), folders);
}

#[tokio::test]
async fn a_projects_name_makes_a_plain_folder_name() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    for (name, folder) in [
        ("../x", "-x".to_owned()),
        ("...", "project".into()),
        (".git", "git".into()),
        ("a/b", "a-b".into()),
        ("My notes: v1.2_b", "My-notes--v1.2_b".into()),
        ("日本語のメモ", "日本語のメモ".into()),
        (&"n".repeat(300), "n".repeat(100)),
        (&"あ".repeat(300), "あ".repeat(33)),
    ] {
        let p = c.ask("project.create", json!({"name": name})).await;
        assert_eq!(p["name"], name);
        assert_eq!(p["home"], json!(env.clerse_home().join(folder)), "{name}");
    }
    assert_eq!(names_in(&env.clerse_home()).len(), 8);
}

#[tokio::test]
async fn a_new_folder_gets_one_clerse_folder_and_stays_as_it_is() {
    let env = Env::new("allow").await;
    let (mut a, mut b) = (env.client().await, env.client().await);
    let add = json!({"path": env.proj()});
    let (p, same) = tokio::join!(
        a.ask("project.add", add.clone()),
        b.ask("project.add", add.clone())
    );
    assert_eq!(p, same);
    let home = env.clerse_home().join("proj");
    assert_eq!(p["path"], json!(env.proj().canonicalize().unwrap()));
    assert_eq!(p["home"], json!(home));
    assert_eq!(p["rules_go"], "clerse");
    assert_eq!(names_in(&home), ["AGENTS.md", "CLAUDE.md"]);
    assert_eq!(names_in(&env.proj()), Vec::<String>::new());
    assert_eq!(a.ask("project.add", json!({"path": home})).await, p);
    assert_eq!(a.call("project.list", json!({})).await, json!([p]));
    assert_eq!(names_in(&env.clerse_home()), ["proj"]);
}

#[tokio::test]
async fn a_clerse_folder_is_never_one_that_was_there() {
    let env = Env::new("allow").await;
    let real = env.dir.path().canonicalize().unwrap().join("other-drive");
    std::fs::create_dir_all(real.join("x")).unwrap();
    std::os::unix::fs::symlink(&real, env.clerse_home()).unwrap();
    let mut c = env.client().await;
    let x = json!({"name": "x"});
    let p = c.ask("project.create", x.clone()).await;
    assert_eq!(p["home"], json!(real.join("x-2")), "its links are resolved");
    assert_eq!(names_in(&real.join("x")), Vec::<String>::new());
    std::fs::remove_dir_all(real.join("x-2")).unwrap();
    let p = c.ask("project.create", x).await;
    assert_eq!(p["home"], json!(real.join("x-3")), "x-2 is a project's");
}

#[tokio::test]
async fn a_project_that_cannot_be_made_leaves_no_row_and_no_folder() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let calls = [
        ("project.create", json!({"name": "x"})),
        ("project.add", json!({"path": env.proj()})),
    ];
    for (method, params) in &calls {
        let mut params = params.clone();
        params["collection_id"] = json!(99);
        let e = c.try_ask(method, params).await.unwrap_err();
        assert_eq!(e, ("not_found".into(), "no collection 99".into()));
    }
    env.db().refuse("INSERT ON projects");
    for (method, params) in &calls {
        let e = c.try_ask(method, params.clone()).await.unwrap_err();
        assert_eq!(e, ("internal".into(), "no room".into()));
    }
    env.db().stop_refusing();
    assert_eq!(names_in(&env.clerse_home()), Vec::<String>::new());
    let locked = std::fs::Permissions::from_mode(0o500);
    std::fs::set_permissions(env.clerse_home(), locked).unwrap();
    for (method, params) in &calls {
        let e = c.try_ask(method, params.clone()).await.unwrap_err();
        let said = format!(
            "Clerse can't use {}: Permission denied (os error 13). Give your account the right to \
             read and write it, then try again.",
            env.clerse_home().display()
        );
        assert_eq!(e, ("internal".into(), said));
    }
    assert_eq!(names_in(&env.clerse_home()), Vec::<String>::new());
    assert_eq!(c.call("project.list", json!({})).await, json!([]));
}

#[tokio::test]
async fn a_project_from_before_gets_its_folder_with_another_choice() {
    let mut env = Env::new("allow").await;
    let insert = "INSERT INTO projects (path, name, created_at) VALUES ('/old', 'old', 5)";
    env.db().insert(insert, ());
    env.restart().await;
    let mut c = env.client().await;
    let before = json!({"id": 1, "path": "/old", "name": "old", "created_at": 5});
    let list = c.call("project.list", json!({})).await;
    assert_eq!(list, json!([before]));

    let set = |to: &str| json!({"project_id": 1, "rules_go": to});
    let same = c.ask("project.update", set("repo")).await;
    assert_eq!(same, before);
    let e = c.try_ask("project.update", set("nowhere")).await;
    let said = "rules_go is \"clerse\", \"linked\" or \"repo\"";
    assert_eq!(e.unwrap_err(), ("bad_request".into(), said.into()));
    let mut wrong = set("linked");
    wrong["collection_id"] = json!(99);
    let e = c.try_ask("project.update", wrong).await.unwrap_err();
    assert_eq!(e.0, "not_found");
    assert_eq!(names_in(&env.clerse_home()), Vec::<String>::new());
    assert_eq!(c.call("project.list", json!({})).await, list);

    let home = env.clerse_home().join("old");
    let mut want = before.clone();
    want["home"] = json!(home);
    for to in ["linked", "clerse", "repo"] {
        let p = c.ask("project.update", set(to)).await;
        want["rules_go"] = json!(to);
        if to == "repo" {
            want.as_object_mut().unwrap().remove("rules_go");
        }
        assert_eq!(p, want);
        let told = c
            .wait_event(|e| matches!(e, Event::ProjectUpdated { .. }))
            .await;
        assert_eq!(serde_json::to_value(told).unwrap()["project"], want);
        assert_eq!(names_in(&home), ["AGENTS.md", "CLAUDE.md"]);
    }
    assert_eq!(names_in(&env.clerse_home()), ["old"]);
    drop(c);
    env.restart().await;
    let list = env.client().await.call("project.list", json!({})).await;
    assert_eq!(list, json!([want]));
}

#[tokio::test]
async fn a_new_folder_never_becomes_the_folder_of_a_second_project() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let old = c.ask("project.create", json!({"name": "Notes"})).await;
    let folder = env.clerse_home().join("Notes");
    std::fs::remove_dir_all(&folder).unwrap();
    let other_spelling = env.clerse_home().join("notes");
    std::os::unix::fs::symlink(&other_spelling, &folder).unwrap();
    let new = c.ask("project.create", json!({"name": "notes"})).await;
    assert_eq!(old["home"], json!(folder));
    assert_eq!(new["home"], json!(env.clerse_home().join("notes-2")));
    assert!(!other_spelling.exists());
}

#[tokio::test]
async fn nothing_is_written_into_an_added_folder_that_holds_the_clerse_folders() {
    for inside in ["clerse", "a/b"] {
        let env = Env::new("allow").await;
        let mut c = env.client().await;
        let all = env.proj().canonicalize().unwrap().join(inside);
        std::fs::create_dir_all(&all).unwrap();
        std::os::unix::fs::symlink(&all, env.clerse_home()).unwrap();
        let before = names_in(&env.proj());
        let p = c.ask("project.add", json!({"path": env.proj()})).await;
        assert_eq!((&p["home"], &p["rules_go"]), (&Value::Null, &Value::Null));
        assert_eq!(names_in(&env.proj()), before);
        assert_eq!(names_in(&all), Vec::<String>::new());
        let own = json!({"project_id": p["id"], "rules_go": "clerse"});
        let p = c.ask("project.update", own).await;
        assert_eq!(p["home"], json!(all.join("proj")), "the user's own choice");
    }
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let whole = env.dir.path();
    let p = c.ask("project.add", json!({"path": whole})).await;
    assert_eq!(p["home"], Value::Null);
    assert!(!env.clerse_home().exists());
    let p = c.ask("project.add", json!({"path": env.proj()})).await;
    assert_eq!(p["home"], json!(env.clerse_home().join("proj")));
}
