//! Accounts (ADR 0025): list, add, update, and a turn that runs on another account's CLI.

use crate::harness::*;
use clerse_protocol::{Account, EndReason, Event};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

/// A second account in `env`: its own folder, and a `claude` that notes the folder it was given.
async fn second_account(env: &Env, c: &mut Client) -> (i64, String) {
    let d = env.dir.path();
    let folder = d.join("claude-2").to_string_lossy().into_owned();
    let bin = d.join("second.sh");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\necho \"$CLAUDE_CONFIG_DIR\" >> '{}'\nexec '{}' \"$@\"\n",
            d.join("second.log").display(),
            d.join("claude.sh").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let a: Account = serde_json::from_value(
        c.call(
            "account.add",
            json!({"driver": "claude", "name": " Second ", "bin": bin, "config_dir": folder}),
        )
        .await,
    )
    .unwrap();
    assert_eq!(a.name, "Second", "trimmed");
    (a.id, folder)
}

#[tokio::test]
async fn accounts_are_listed_added_and_changed_and_survive_a_restart() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let mut other = env.client().await;
    let all: Vec<Account> =
        serde_json::from_value(c.call("account.list", json!({})).await).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].id, all[0].name.as_str()), (1, "Claude"));
    assert_eq!(all[0].config_dir, None);
    let ids: Vec<_> = all[0].models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["fable", "opus", "sonnet", "haiku"]);
    assert_eq!(
        all[0].models[1].efforts,
        ["low", "medium", "high", "xhigh", "max"]
    );

    let (second, folder) = second_account(&env, &mut c).await;
    let Event::AccountsUpdated { accounts } = other
        .wait_event(|e| matches!(e, Event::AccountsUpdated { .. }))
        .await
    else {
        unreachable!()
    };
    assert_eq!(accounts.len(), 2, "an unsubscribed client hears of it");

    let home = directories::BaseDirs::new().unwrap().home_dir().to_owned();
    // Refused, and nothing is stored.
    for (params, code) in [
        (json!({"driver": "claude", "name": "  "}), "bad_request"),
        (json!({"driver": "nope", "name": "X"}), "bad_request"),
        (
            json!({"driver": "claude", "name": "X", "config_dir": "rel/dir"}),
            "bad_request",
        ),
        (
            json!({"driver": "claude", "name": "X", "bin": "./claude"}),
            "bad_request",
        ),
        (
            json!({"driver": "claude", "name": "X", "config_dir": "~/.claude-2"}),
            "bad_request",
        ),
        (
            json!({"driver": "claude", "name": "X", "config_dir": format!("{folder}/../claude-2")}),
            "bad_request",
        ),
        (
            json!({"driver": "claude", "name": "X", "config_dir": folder}),
            "already_exists",
        ),
        (
            json!({"driver": "claude", "name": "X", "config_dir": format!("{folder}/./")}),
            "already_exists",
        ),
        // Account 1 again, under its folder's name and without one.
        (
            json!({"driver": "claude", "name": "X", "config_dir": home.join(".claude")}),
            "already_exists",
        ),
        (json!({"driver": "claude", "name": "X"}), "already_exists"),
    ] {
        let e = c.try_call("account.add", params.clone()).await.unwrap_err();
        assert_eq!(e.0, code, "{params}");
    }
    let e = c
        .try_call("account.update", json!({"account_id": 99, "name": "X"}))
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");

    let changed = c
        .call(
            "account.update",
            json!({"account_id": second, "name": "Work", "bin": ""}),
        )
        .await;
    assert_eq!(changed["name"], "Work");
    assert!(changed.get("bin").is_none(), "cleared: {changed}");
    assert_eq!(changed["config_dir"], folder, "left as it was");
    drop((c, other));
    env.restart().await;
    let mut c = env.client().await;
    let all = c.call("account.list", json!({})).await;
    assert_eq!(all[1], changed);
}

#[tokio::test]
async fn a_new_folder_forgets_the_old_logins_limits() {
    let env = Env::new("model_fable_turn").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    let limits = c.call("usage.limits", json!({})).await;
    assert_eq!(limits[0]["account_id"], 1, "{limits}");
    let folder = env.dir.path().join("other").to_string_lossy().into_owned();

    c.call("account.update", json!({"account_id": 1, "name": "Mine"}))
        .await;
    assert_eq!(c.call("usage.limits", json!({})).await, limits);
    let moved = json!({"account_id": 1, "config_dir": format!("{folder}/")});
    let moved = c.call("account.update", moved).await;
    assert_eq!(moved["config_dir"], folder, "one spelling is stored");
    assert_eq!(c.call("usage.limits", json!({})).await, json!([]));
}

#[tokio::test]
async fn a_codex_that_does_not_start_fails_the_turn_in_words() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let bin = env.dir.path().join("no-codex");
    let codex: Account = serde_json::from_value(
        c.call(
            "account.add",
            json!({"driver": "codex", "name": "Codex", "bin": bin}),
        )
        .await,
    )
    .unwrap();
    let (pid, root) = c.setup(&env.proj()).await;
    let send = json!({"node_id": root, "prompt": "x", "account_id": codex.id});
    let started = c.call("turn.send", send).await;
    let id = started["assistant_node"]["id"].as_i64().unwrap();
    c.finished(id).await;
    let nodes = c.nodes(pid).await;
    let reply = nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(reply.content.end, Some(EndReason::SpawnFailed));
    let why = reply.content.error.as_deref().unwrap();
    assert!(why.starts_with("cannot start Codex"), "{why}");
}

/// A chat stays on the account it last used; changing it starts a fresh session there with the
/// history as text, because a session belongs to the account that made it.
#[tokio::test]
async fn a_turn_on_another_account_uses_its_cli_and_never_its_neighbours_session() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (second, folder) = second_account(&env, &mut c).await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let (_, a2) = c.turn_with(a1, "two", json!({"account_id": second})).await;
    assert!(!env.argv(1).contains("--resume"), "{}", env.argv(1));
    let a3 = c.turn(a2, "three").await;
    let nodes = c.nodes(pid).await;
    let account = |id: i64| nodes.iter().find(|n| n.id == id).unwrap().account_id;
    assert_eq!([account(a1), account(a2), account(a3)], [1, second, second]);
    let log = std::fs::read_to_string(env.dir.path().join("second.log")).unwrap();
    assert!(
        !log.is_empty() && log.lines().all(|l| l == folder),
        "its CLI ran with its folder: {log:?}"
    );

    // An unknown account is refused before anything is stored.
    let e = c
        .try_call(
            "turn.send",
            json!({"node_id": a3, "prompt": "x", "account_id": 99}),
        )
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");
    assert_eq!(c.nodes(pid).await.len(), nodes.len());
    assert_ne!(
        c.call("node.list", json!({"project_id": pid})).await,
        Value::Null
    );
}
