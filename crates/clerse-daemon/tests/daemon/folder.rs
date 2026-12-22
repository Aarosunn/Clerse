//! A folder's own Claude settings: what `folder.*` answers and keeps (ADR 0032).

use crate::harness::*;
use clerse_protocol::*;
use serde_json::{Value, json};
use std::path::Path;

/// Gives `folder` one hook of its own.
fn add_hook(folder: &Path) {
    std::fs::create_dir_all(folder.join(".claude")).unwrap();
    let hook = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "make x"}]}]}});
    std::fs::write(folder.join(".claude/settings.json"), hook.to_string()).unwrap();
}

#[tokio::test]
async fn an_answer_is_kept_per_folder_told_to_every_client_and_can_be_changed() {
    let mut env = Env::new("allow").await;
    add_hook(&env.proj());
    let other = env.dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let p2 = c.call("project.add", json!({"path": other})).await["id"].clone();
    let mut watcher = env.client().await;

    let r = c.call("folder.get", json!({"project_id": pid})).await;
    assert_eq!(r.get("claude"), None);
    assert_eq!(r["found"][0]["text"], "make x");
    assert_eq!(c.call("folder.list", json!({})).await, json!([]));

    for answer in ["yes", "no"] {
        let r = c
            .call(
                "folder.answer",
                json!({"project_id": pid, "claude": answer}),
            )
            .await;
        assert_eq!(r["claude"], answer);
        let told = watcher
            .wait_event(|e| matches!(e, Event::FolderAnswered(_)))
            .await;
        let told = serde_json::to_value(told).unwrap();
        assert_eq!(
            (&told["project_id"], &told["claude"]),
            (&json!(pid), &json!(answer))
        );
    }

    env.restart().await;
    let mut c = env.client().await;
    let kept = json!([{"project_id": pid, "claude": "no"}]);
    assert_eq!(c.call("folder.list", json!({})).await, kept);
    let r = c.call("folder.get", json!({"project_id": p2})).await;
    assert_eq!((r.get("claude"), &r["files"]), (None, &json!([])));
}

#[tokio::test]
async fn an_answer_cannot_be_forged_or_given_for_no_folder() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let raw = json!({"scope": format!("project:{pid}"), "key": "folder_claude", "value": "yes"});
    let refused = [
        ("settings.set", raw, "bad_request"),
        ("folder.get", json!({"project_id": 99}), "not_found"),
        (
            "folder.answer",
            json!({"project_id": 99, "claude": "yes"}),
            "not_found",
        ),
        (
            "folder.answer",
            json!({"project_id": pid, "claude": "maybe"}),
            "bad_request",
        ),
    ];
    for (method, params, code) in refused {
        let e = c.try_call(method, params).await.unwrap_err();
        assert_eq!(e.0, code, "{method}: {}", e.1);
    }
    let list: Value = c.call("folder.list", json!({})).await;
    assert_eq!(list, json!([]));
}
