//! Collections: added, moved, deleted, restored, and told to every connection.

use crate::harness::{Client, Env};
use crate::projects::updated_until_list_change;
use clerse_protocol::Event;
use serde_json::{Value, json};

fn collection_names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect()
}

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
    let other_dir = env.dir.path().join("other");
    std::fs::create_dir(&other_dir).unwrap();
    let mut other = env.client().await;
    other.setup(&other_dir).await;

    let list = c.call("collection.list", json!({})).await;
    assert_eq!(list, json!([{"id": 1, "name": "Inbox", "position": 0}]));
    let work = c.call("collection.add", json!({"name": "  Work "})).await;
    assert_eq!(work, json!({"id": 2, "name": "Work", "position": 1}));
    assert_eq!(collections_event(&mut c).await, ["Inbox", "Work"]);
    assert_eq!(collections_event(&mut other).await, ["Inbox", "Work"]);
    let school = c.call("collection.add", json!({"name": "School"})).await;
    assert_eq!(school["position"], 2);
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
    let same = c
        .call(
            "collection.move",
            json!({"collection_id": school["id"], "to": 1}),
        )
        .await;
    assert_eq!(same["position"], 1);

    let mut bare = env.client().await;
    bare.call("collection.add", json!({"name": "Last"})).await;
    let last = ["Inbox", "School", "Work", "work", "Last"];
    assert_eq!(
        next_list_change(&mut bare).await,
        (0, last.map(String::from).into())
    );
    let moved_list = |e: &Event| {
        matches!(e, Event::CollectionsUpdated { collections }
            if collections.len() == 4 && collections[1].name == "School")
    };
    c.wait_event(moved_list).await;
    assert_eq!(
        next_list_change(&mut c).await,
        (0, last.map(String::from).into())
    );

    drop((c, other, bare));
    env.restart().await;
    let mut c = env.client().await;
    let list = c.call("collection.list", json!({})).await;
    assert_eq!(collection_names(&list), last);
    assert_eq!(list[2], json!({"id": 2, "name": "Work", "position": 2}));
}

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
    c.call("collection.add", json!({"name": "Z"})).await;
    let z = ["Inbox", "Work", "School", "Z"].map(String::from);
    assert_eq!(next_list_change(&mut c).await, (0, z.into()));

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
