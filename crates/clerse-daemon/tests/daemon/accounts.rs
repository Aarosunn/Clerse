use crate::harness::*;
use clerse_protocol::{Account, EndReason, Event, PermissionMode, Replayed};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

pub(crate) async fn second_account(env: &Env, c: &mut Client) -> (i64, String) {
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
async fn each_account_keeps_its_own_commands() {
    let with = |command: &str| {
        let init = json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m",
            "slash_commands": [command]});
        [init.to_string(), result_line("ok")]
    };
    let env = Env::synthetic(&with("mine")).await;
    let mut c = env.client().await;
    let d = env.dir.path();
    let (bin, fixture) = (d.join("second.sh"), d.join("second.ndjson"));
    std::fs::write(&fixture, with("work").join("\n")).unwrap();
    let script = format!(
        "#!/bin/sh\nFAKE_CLAUDE_LOG='{}' FAKE_CLAUDE_FIXTURE='{}' exec '{}' \"$@\"\n",
        d.join("second.log").display(),
        fixture.display(),
        env!("CARGO_BIN_EXE_clerse-fake-claude"),
    );
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let add = json!({"driver": "claude", "name": "Second", "bin": bin,
        "config_dir": d.join("claude-2")});
    let second = c.call("account.add", add).await["id"].as_i64().unwrap();

    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let (_, a2) = c.turn_with(a1, "two", json!({"account_id": second})).await;
    for (ask, name) in [
        (json!({"node_id": a1}), "mine"),
        (json!({"node_id": a2}), "work"),
        (json!({"node_id": a1, "account_id": second}), "work"),
        (json!({"node_id": a2, "account_id": 1}), "mine"),
    ] {
        let list = c.call("chat.commands", ask.clone()).await;
        assert_eq!(list[0], json!({"name": name}), "{ask}");
        let rest = list.as_array().unwrap()[1..].iter();
        assert!(rest.clone().all(|c| c["terminal_only"] == true), "{ask}");
        assert_eq!(rest.count(), clerse_protocol::CLAUDE_TERMINAL_ONLY.len());
    }
    let unknown = json!({"node_id": a1, "account_id": 99});
    let e = c.try_call("chat.commands", unknown).await.unwrap_err();
    assert_eq!(e.0, "not_found");
}

#[tokio::test]
async fn an_account_without_a_login_says_how_to_sign_in() {
    let said = "Not logged in \u{b7} Please run /login";
    let refused = json!({"type": "result", "is_error": true, "result": said, "session_id": "s"});
    let env = Env::synthetic(&[init_line(), refused.to_string()]).await;
    let mut c = env.client().await;
    let (second, folder) = second_account(&env, &mut c).await;
    let (pid, root) = c.setup(&env.proj()).await;
    let send = json!({"node_id": root, "prompt": "hi", "account_id": second});
    let started = c.call("turn.send", send).await;
    let id = started["assistant_node"]["id"].as_i64().unwrap();
    c.finished(id).await;
    let nodes = c.nodes(pid).await;
    let reply = nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(reply.content.end, Some(EndReason::Auth));
    let hint = format!(
        "Second is not signed in. In a terminal: CLAUDE_CONFIG_DIR='{folder}' '{}' auth login",
        env.dir.path().join("second.sh").display()
    );
    let want = format!("{hint}\n{said}");
    assert_eq!(reply.content.error.as_deref(), Some(want.as_str()));

    let ask = json!({"node_id": id, "prompt": "and now?"});
    let aside = c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    let aside = c.aside_done(aside).await;
    assert_eq!(aside["content"]["error"], want, "{aside}");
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

#[tokio::test]
async fn a_side_question_after_a_switch_runs_on_the_new_account() {
    let env = Env::with_aside("deny", "aside_A", "").await;
    let mut c = env.client().await;
    let (second, _) = second_account(&env, &mut c).await;
    let (pid, root) = c.setup(&env.proj()).await;
    let deny = |id: String| json!({"request_id": id, "decision": "deny"});
    let first = json!({"node_id": root, "prompt": "the first", "model": "opus", "effort": "max"});
    let a1 = c.call("turn.send", first).await["assistant_node"]["id"]
        .as_i64()
        .unwrap();
    let ask = c.control_request().await;
    c.call("permission.respond", deny(ask.request_id)).await;
    c.finished(a1).await;
    let next = json!({"node_id": a1, "prompt": "the next", "model": "haiku", "account_id": second});
    let a2 = c.call("turn.send", next).await["assistant_node"]["id"]
        .as_i64()
        .unwrap();
    let ask = c.control_request().await;

    let aside = json!({"node_id": a2, "prompt": "and now?"});
    let aside = c.call("aside.ask", aside).await;
    assert_eq!(aside["account_id"], second);
    let id = aside["id"].as_i64().unwrap();
    assert_eq!(c.aside_done(id).await["status"], "done");
    let argv = env.argv(2);
    assert!(!argv.contains("--resume"), "not its session: {argv}");
    assert!(argv.contains("--model haiku"), "{argv}");
    assert!(!argv.contains("--effort"), "{argv}");
    let told = last_stdin(&env);
    assert!(told.contains("Earlier conversation") && told.contains("the first"));
    let runs = || {
        let log = std::fs::read_to_string(env.dir.path().join("second.log")).unwrap();
        log.lines().count()
    };
    assert_eq!(runs(), 2, "the turn and the side question");

    c.call("chat.describe", json!({"node_id": a2})).await;
    assert_eq!(runs(), 3);

    c.call("permission.respond", deny(ask.request_id)).await;
    c.finished(a2).await;
    let branch = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"].clone();
    let nodes = c.nodes(pid).await;
    let question = nodes.iter().find(|n| branch == json!(n.id)).unwrap();
    assert_eq!(question.parent_id, Some(a1), "where it was asked");
    assert_eq!(question.content.model.as_deref(), Some("haiku"));
    let answer = (nodes.iter().find(|n| n.parent_id == Some(question.id))).unwrap();
    assert_eq!((question.account_id, answer.account_id), (second, second));
}

#[tokio::test]
async fn a_question_asked_again_on_another_account_tells_its_figure_once() {
    let env = crate::figures::env_whose_side_questions_never_end("deny").await;
    let mut c = env.client().await;
    let (second, _) = second_account(&env, &mut c).await;
    let (pid, root) = c.setup(&env.proj()).await;
    let item = |text: &str| json!({"kind": "figure", "title": "f", "text": text});
    let card = json!({"project_id": pid, "linked_id": root, "item": item("as it was")});
    let card = c.call("view.create", card).await["id"].clone();
    let first = json!({"node_id": root, "prompt": "the first"});
    let a1 = c.call("turn.send", first).await["assistant_node"]["id"].clone();
    let deny = |id: String| json!({"request_id": id, "decision": "deny"});
    let ask = c.control_request().await;
    assert!(last_stdin(&env).contains("as it was"));
    c.call("permission.respond", deny(ask.request_id)).await;
    c.finished(a1.as_i64().unwrap()).await;
    let next = json!({"node_id": a1, "prompt": "the next", "account_id": second});
    let a2 = c.call("turn.send", next).await["assistant_node"]["id"].clone();
    let ask = c.control_request().await;
    let aside = json!({"node_id": a2, "prompt": "bluer", "view_id": card});
    let aside = c.call("aside.ask", aside).await["id"].clone();
    c.call("aside.cancel", json!({"aside_id": aside})).await;
    c.aside_done(aside.as_i64().unwrap()).await;
    c.call("permission.respond", deny(ask.request_id)).await;
    c.finished(a2.as_i64().unwrap()).await;
    let edit = json!({"view_id": card, "item": item("as it is")});
    c.call("view.update", edit).await;
    c.call("aside.branch", json!({"aside_id": aside})).await;
    c.control_request().await;
    let told = last_stdin(&env);
    assert!(told.contains("Earlier conversation"), "{told}");
    assert!(!told.contains("as it was"), "{told}");
    assert_eq!(
        told.matches("as it is").count(),
        1 + 1,
        "with how to answer: {told}"
    );
}

#[tokio::test]
async fn a_moved_chat_tells_what_was_done_and_takes_no_model_along() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (second, _) = second_account(&env, &mut c).await;
    let (pid, root) = c.setup(&env.proj()).await;
    let bypass = json!({"node_id": root, "mode": "bypass"});
    c.call("chat.set_mode", bypass).await;
    let with = json!({"model": "opus", "effort": "high"});
    let (_, a1) = c.turn_with(root, "one", with).await;
    let (u2, a2) = c.turn_with(a1, "two", json!({"account_id": second})).await;
    let told = last_stdin(&env);
    assert!(told.contains("Earlier conversation"), "{told}");
    assert!(told.contains("[tool] ran: echo clerse-ok"), "{told}");
    assert!(!told.contains("could not be resumed"), "{told}");
    let argv = env.argv(1);
    assert!(
        !argv.contains("opus") && !argv.contains("--effort"),
        "{argv}"
    );
    assert!(argv.contains("bypassPermissions"), "{argv}");
    let nodes = c.nodes(pid).await;
    let content = |id: i64| &nodes.iter().find(|n| n.id == id).unwrap().content;
    assert_eq!(content(a1).replayed, None);
    assert_eq!(content(a2).replayed, Some(Replayed::default()));
    assert!(!content(a2).resume_fallback, "nothing was lost");
    assert_eq!(content(u2).permission_mode, Some(PermissionMode::Bypass));
    let a3 = c.turn(a2, "three").await;
    let nodes = c.nodes(pid).await;
    let third = nodes.iter().find(|n| n.id == a3).unwrap();
    assert_eq!(third.content.replayed, None, "it has the chat now");
}

#[tokio::test]
async fn a_new_agents_first_task_does_not_replace_the_old_plan() {
    let env = Env::new("plan_tasks").await;
    let mut c = env.client().await;
    let (second, _) = second_account(&env, &mut c).await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "plan it").await;
    let old = c.call("plan.get", json!({"node_id": a1})).await;
    let send = json!({"node_id": a1, "prompt": "go on", "account_id": second});
    let a2 = c.call("turn.send", send).await["assistant_node"]["id"]
        .as_i64()
        .unwrap();
    let first = c
        .wait_event(|e| matches!(e, Event::PlanUpdated { node_id, .. } if *node_id == a2))
        .await;
    let Event::PlanUpdated { tasks, .. } = first else {
        unreachable!()
    };
    assert_eq!(tasks.len(), 1, "its own plan begins empty: {tasks:?}");
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2))
        .await;
    assert!(last_stdin(&env).contains("[Plan so far, all of it done]"));
    assert_eq!(c.call("plan.get", json!({"node_id": a1})).await, old);

    let (_, a3) = c.turn_with(a2, "back", json!({"account_id": 1})).await;
    assert!(!env.argv(2).contains("--resume"), "{}", env.argv(2));
    assert!(last_stdin(&env).contains("Assistant (Second):"));
    let list = env.task_list(0);
    assert_eq!(env.task_list(1), format!("{list}-m{a1}"));
    assert_eq!(env.task_list(2), format!("{list}-m{a2}"));
    let ask = json!({"node_id": a3, "prompt": "why?"});
    let aside = c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    assert_eq!(env.task_list(3), env.task_list(2));
}

#[tokio::test]
async fn a_message_asked_again_runs_on_what_the_resend_names() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (second, _) = second_account(&env, &mut c).await;
    let (pid, root) = c.setup(&env.proj()).await;
    let with = json!({"account_id": second, "model": "opus", "effort": "high"});
    let (_, a1) = c.turn_with(root, "one", with.clone()).await;
    let (u2, a2) = c.turn_with(a1, "two", with).await;
    let a3 = c.turn(a2, "three").await;

    let again = json!({"node_id": u2, "account_id": 1, "prompt": "two, edited"});
    let (u4, a4) = c.resent(again).await;
    let argv = env.argv(spawns(&env) - 1);
    for left in ["--resume", "opus", "--effort"] {
        assert!(!argv.contains(left), "{left}: {argv}");
    }
    let told = last_stdin(&env);
    assert!(told.contains("Earlier conversation"), "{told}");
    assert!(
        told.contains("two, edited") && !told.contains("three"),
        "{told}"
    );
    let nodes = c.nodes(pid).await;
    let node = |id: i64| nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!([node(u4).account_id, node(a4).account_id], [1, 1]);
    assert_eq!(
        (node(u4).parent_id, node(u4).content.resend_of),
        (Some(a1), Some(u2))
    );
    assert!(node(u2).content.replaced && !node(a3).content.replaced);
    assert_eq!(node(a4).content.replayed, Some(Replayed::default()));

    let (u5, _) = c.resent(json!({"node_id": u2, "model": "haiku"})).await;
    let (u6, _) = c.resent(json!({"node_id": u2})).await;
    let nodes = c.nodes(pid).await;
    let asked = |id: i64| {
        let n = nodes.iter().find(|n| n.id == id).unwrap();
        let of = &n.content;
        (n.account_id, of.model.as_deref(), of.effort.as_deref())
    };
    assert_eq!(asked(u5), (second, Some("haiku"), None));
    assert_eq!(asked(u6), (second, Some("opus"), Some("high")));

    for (bad, why) in [
        (json!({"account_id": 99}), "not_found"),
        (json!({"model": "-x"}), "bad_request"),
        (json!({"effort": "a b"}), "bad_request"),
    ] {
        let mut params = bad;
        params["node_id"] = json!(u6);
        let e = c.try_call("turn.resend", params).await;
        assert_eq!(e.unwrap_err().0, why);
    }
    assert_eq!(c.nodes(pid).await.len(), nodes.len());
}
