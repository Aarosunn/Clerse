use crate::harness::{Client, Env, last_stdin};
use clerse_protocol::Event;
use serde_json::{Value, json};

const FIGURE: &str = "root = Stat(\"Build time\", \"42 s\")";

async fn figure_card(c: &mut Client, project: i64, reply: i64) -> Value {
    let item = json!({"kind": "figure", "title": "Build time", "node_id": reply, "text": FIGURE});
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
    for (view, code) in [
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
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='500'").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let card = figure_card(&mut c, pid, root).await;
    let ask = json!({"node_id": root, "prompt": "bluer", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    assert_eq!(a["status"], "streaming");
    c.call("view.delete", json!({"view_id": card["id"]})).await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    let views = c.call("view.list", json!({"project_id": pid})).await;
    assert_eq!(views, json!([]));
    let told_again = |e: &&Event| matches!(e, Event::ViewUpdated { .. });
    assert_eq!(c.events.iter().filter(told_again).count(), 0);
    let back = c.call("view.restore", json!({"view_id": card["id"]})).await;
    assert_eq!(back["item"], card["item"]);
}

#[tokio::test]
async fn a_branch_that_asks_again_takes_the_figure_with_it() {
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='500'").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let card = figure_card(&mut c, pid, reply).await;
    let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    c.call("aside.cancel", json!({"aside_id": a["id"]})).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let branched = c.call("aside.branch", json!({"aside_id": a["id"]})).await;
    let asked = branched["branch_node_id"].as_i64().unwrap();
    let nodes = c.nodes(pid).await;
    let asked = nodes.iter().find(|n| n.id == asked).unwrap();
    assert_eq!(asked.content.text, "make it blue");
    let names: Vec<_> = (asked.content.attachments.iter())
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(names, ["The figure"]);
}
