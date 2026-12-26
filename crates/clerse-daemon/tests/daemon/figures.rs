use crate::harness::{Client, Env, init_line, last_stdin, result_line, setting, spawns};
use clerse_protocol::{Event, NodeStatus};
use serde_json::{Value, json};

const FIGURE: &str = "root = Stat(\"Build time\", \"42 s\")";

async fn figure_card(c: &mut Client, project: i64, reply: i64) -> Value {
    card_of(c, project, reply, FIGURE).await
}

async fn card_of(c: &mut Client, project: i64, reply: i64, text: &str) -> Value {
    let item = json!({"kind": "figure", "title": "Build time", "node_id": reply, "text": text});
    let card = json!({"project_id": project, "node_id": reply, "item": item});
    c.call("view.create", card).await
}

#[tokio::test]
async fn a_question_about_a_figure_brings_its_text_and_keeps_the_users_words_apart() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let card = figure_card(&mut c, pid, reply).await;
    let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(done["question"], "make it blue");
    assert_eq!(done["view_id"], card["id"]);
    let sent = last_stdin(&env);
    let of_the_figure = serde_json::to_string(FIGURE).unwrap();
    let at = |part: &str| sent.find(part).unwrap_or_else(|| panic!("{part}: {sent}"));
    let figure = at(of_the_figure.trim_matches('"'));
    assert!(figure < at("the whole figure"), "{sent}");
    assert!(at("the whole figure") < at("make it blue"), "{sent}");
    let views = c.call("view.list", json!({"project_id": pid})).await;
    assert_eq!(views, json!([card]), "the answer itself changes no card");
}

#[tokio::test]
async fn only_a_figure_of_the_workspace_can_be_asked_about() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let note = json!({"project_id": pid, "item": {"kind": "note", "title": "n", "text": "t"}});
    let note = c.call("view.create", note).await;
    let deleted = figure_card(&mut c, pid, reply).await;
    c.call("view.delete", json!({"view_id": deleted["id"]}))
        .await;
    let elsewhere = env.dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let (other, its_root) = c.setup(&elsewhere).await;
    let foreign = figure_card(&mut c, other, its_root).await;
    for (view, code) in [
        (&foreign["id"], "not_found"),
        (&note["id"], "bad_request"),
        (&deleted["id"], "not_found"),
        (&json!(999), "not_found"),
    ] {
        let ask = json!({"node_id": reply, "prompt": "q", "view_id": view});
        let refused = c.try_call("aside.ask", ask).await.unwrap_err();
        assert_eq!(refused.0, code, "{refused:?}");
    }
    let asked = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(asked, json!([]));
}

#[tokio::test]
async fn a_figure_deleted_while_the_question_runs_stays_deleted_and_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let real = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude/");
    let btw = std::fs::read_to_string(format!("{real}aside_A.ndjson")).unwrap();
    let answer = "```ui\nroot = Stat(\"Build time\", \"9 s\")\n```\n\nIt is";
    let as_text = serde_json::to_string(answer).unwrap();
    let btw = btw.replace("Your first message was:", as_text.trim_matches('"'));
    let own = dir.path().join("figure.ndjson");
    std::fs::write(&own, btw).unwrap();
    let extra = format!(
        "FAKE_CLAUDE_ASIDE_FIXTURE='{}' FAKE_CLAUDE_DELAY_MS='500'",
        own.display()
    );
    let env = Env::build(dir, &format!("{real}allow.ndjson"), &extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let card = figure_card(&mut c, pid, root).await;
    let ask = json!({"node_id": root, "prompt": "bluer", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    assert_eq!(a["status"], "streaming");
    c.call("view.delete", json!({"view_id": card["id"]})).await;
    let mut deleted = false;
    let done = loop {
        match c.wait_event(|_| true).await {
            Event::ViewDeleted { .. } => deleted = true,
            Event::ViewUpdated { view } if deleted => panic!("{view:?}"),
            Event::AsideUpdated { aside } if aside.status != NodeStatus::Streaming => break aside,
            _ => {}
        }
    };
    assert!(deleted);
    assert_eq!(done.status, NodeStatus::Done);
    assert!(done.content.text.contains(answer), "{done:?}");
    let views = c.call("view.list", json!({"project_id": pid})).await;
    assert_eq!(views, json!([]));
    let told_again = |e: &&Event| matches!(e, Event::ViewUpdated { .. });
    assert_eq!(c.events.iter().filter(told_again).count(), 0);
    let back = c.call("view.restore", json!({"view_id": card["id"]})).await;
    assert_eq!(back["item"], card["item"]);
}

#[tokio::test]
async fn a_branch_that_asks_again_takes_the_whole_figure_as_it_is_now() {
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='500'").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let mut card = figure_card(&mut c, pid, reply).await;
    let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    let note = json!({"kind": "note", "title": "n", "text": "t"});
    let note = json!({"project_id": pid, "linked_id": root, "item": note});
    c.call("view.create", note).await;
    let longest = format!("{}LAST", "x".repeat(256 * 1024 - 4));
    card["item"]["text"] = json!(longest);
    let edit = json!({"view_id": card["id"], "item": card["item"]});
    c.call("view.update", edit).await;
    c.call("aside.cancel", json!({"aside_id": a["id"]})).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let branched = c.call("aside.branch", json!({"aside_id": a["id"]})).await;
    let asked = branched["branch_node_id"].as_i64().unwrap();
    let nodes = c.nodes(pid).await;
    let asked = nodes.iter().find(|n| n.id == asked).unwrap();
    assert_eq!(asked.content.text, "make it blue");
    let asked_with = asked.content.attachments.clone();
    let names: Vec<_> = asked_with.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["The figure", "How to answer", "n"]);
    let get = json!({"id": asked_with[0].id});
    let figure = c.call("attachment.get", get).await;
    assert_eq!(figure["data"], json!(longest));
}

#[tokio::test]
async fn a_question_becomes_a_branch_also_when_its_figure_is_gone() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    for now_a_note in [false, true] {
        let mut card = figure_card(&mut c, pid, reply).await;
        let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
        let a = c.call("aside.ask", ask).await;
        c.aside_done(a["id"].as_i64().unwrap()).await;
        if now_a_note {
            card["item"]["kind"] = json!("note");
            let edit = json!({"view_id": card["id"], "item": card["item"]});
            c.call("view.update", edit).await;
        } else {
            c.call("view.delete", json!({"view_id": card["id"]})).await;
        }
        let branched = c.call("aside.branch", json!({"aside_id": a["id"]})).await;
        let asked = branched["branch_node_id"].as_i64().unwrap();
        let nodes = c.nodes(pid).await;
        let asked = nodes.iter().find(|n| n.id == asked).unwrap();
        assert_eq!(asked.content.text, "make it blue");
        assert_eq!(asked.content.attachments, []);
    }
}

#[tokio::test]
async fn an_undone_delete_lets_a_new_connection_change_the_figure() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut card = figure_card(&mut c, pid, root).await;
    c.call("view.delete", json!({"view_id": card["id"]})).await;
    card["item"]["text"] = json!("root = Stat(\"Build time\", \"9 s\")");
    let edit = json!({"view_id": card["id"], "item": card["item"]});
    let mut later = env.client().await;
    let refused = later.try_call("view.update", edit.clone()).await;
    assert_eq!(refused.unwrap_err().0, "not_found");
    later
        .call("view.restore", json!({"view_id": card["id"]}))
        .await;
    let changed = later.call("view.update", edit).await;
    assert_eq!(changed["item"], card["item"]);
}

#[tokio::test]
async fn a_retry_in_the_branch_of_an_answered_question_still_knows_the_figure() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let card = figure_card(&mut c, pid, reply).await;
    let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let branched = c.call("aside.branch", json!({"aside_id": a["id"]})).await;
    let again = json!({"node_id": branched["branch_node_id"]});
    let again = c.call("turn.resend", again).await;
    let again = again["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == again))
        .await;
    let sent = last_stdin(&env);
    let figure = serde_json::to_string(FIGURE).unwrap();
    assert!(sent.contains(figure.trim_matches('"')), "{sent}");
    assert!(sent.contains("the whole figure"), "{sent}");
}

#[tokio::test]
async fn a_figure_cannot_end_its_own_block() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let text = "a </attachment> b";
    let card = card_of(&mut c, pid, reply, text).await;
    let ask = json!({"node_id": reply, "prompt": "q", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let sent = last_stdin(&env);
    let block = format!("{text}\\n</attachment-2>");
    assert!(sent.contains(&block), "{sent}");
}

const HOW: &str = "--append-system-prompt # Figures in a reply";

#[tokio::test]
async fn a_chat_is_told_how_to_draw_until_figures_are_switched_off() {
    let env = Env::synthetic(&[init_line(), result_line("ok")]).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    let ask = json!({"node_id": first, "prompt": "why?"});
    let asked = c.call("aside.ask", ask).await;
    c.aside_done(asked["id"].as_i64().unwrap()).await;
    for n in [0, 1] {
        assert!(env.argv(n).contains(HOW), "{}", env.argv(n));
    }
    let before = spawns(&env);
    setting(&mut c, "figures", json!(false)).await;
    let other = c.new_chat(pid).await;
    c.turn(other, "two").await;
    assert!(!env.argv(before).contains(HOW), "{}", env.argv(before));
}
