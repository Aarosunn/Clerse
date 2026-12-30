use crate::harness::{Client, Env, init_line, last_stdin, result_line, setting, spawns};
use crate::messages::{is_told_but_not_followed, last_message, typed_into_the_cli};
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
    let made = std::process::Command::new("mkfifo").arg(&own).status();
    assert!(made.unwrap().success());
    let extra = format!("FAKE_CLAUDE_ASIDE_FIXTURE='{}'", own.display());
    let env = Env::build(dir, &format!("{real}allow.ndjson"), &extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let card = figure_card(&mut c, pid, root).await;
    let ask = json!({"node_id": root, "prompt": "bluer", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    assert_eq!(a["status"], "streaming");
    c.call("view.delete", json!({"view_id": card["id"]})).await;
    std::thread::spawn(move || std::fs::write(&own, btw));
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

pub(crate) async fn env_whose_side_questions_never_end(turns: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let real = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude/");
    let btw = std::fs::read_to_string(format!("{real}aside_A.ndjson")).unwrap();
    let (said, end) = btw.trim_end().rsplit_once('\n').unwrap();
    assert!(end.contains(r#""type":"result""#), "{end}");
    let no_end = dir.path().join("no_end.ndjson");
    std::fs::write(&no_end, said).unwrap();
    let extra = format!(
        "FAKE_CLAUDE_ASIDE_FIXTURE='{}' FAKE_CLAUDE_HOLD=1",
        no_end.display()
    );
    Env::build(dir, &format!("{real}{turns}.ndjson"), &extra).await
}

#[tokio::test]
async fn a_branch_that_asks_again_takes_the_whole_figure_as_it_is_now() {
    let env = env_whose_side_questions_never_end("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let mut card = figure_card(&mut c, pid, reply).await;
    let link = json!({"view_id": card["id"], "linked_id": root});
    c.call("view.update", link).await;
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
    let ended = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(ended["content"]["end"], "cancelled");
    let branched = c.call("aside.branch", json!({"aside_id": a["id"]})).await;
    let branch = branched["branch_node_id"].as_i64().unwrap();
    let answered = |e: &Event| matches!(e, Event::Result { .. });
    let Event::Result { node_id, .. } = c.wait_event(answered).await else {
        unreachable!()
    };
    let sent = |nodes: &[clerse_protocol::Node], id| {
        let asked = nodes.iter().find(|n| n.id == id).unwrap();
        (
            asked.content.text.clone(),
            asked.content.attachments.clone(),
        )
    };
    let (text, asked_with) = sent(&c.nodes(pid).await, branch);
    assert_eq!(text, "make it blue");
    let names: Vec<_> = asked_with.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["The figure", "How to answer", "n"]);
    let get = json!({"id": asked_with[0].id});
    let figure = c.call("attachment.get", get).await;
    assert_eq!(figure["data"], json!(longest));
    let next = c.turn(node_id, "and now?").await;
    let nodes = c.nodes(pid).await;
    let next = nodes.iter().find(|n| n.id == next).unwrap().parent_id;
    assert_eq!(sent(&nodes, next.unwrap()).1, [], "it knows them");
}

#[tokio::test]
async fn a_question_becomes_a_branch_also_when_its_figure_is_gone() {
    let env = env_whose_side_questions_never_end("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    for now_a_note in [false, true] {
        let card = figure_card(&mut c, pid, reply).await;
        let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
        let a = c.call("aside.ask", ask).await;
        c.call("aside.cancel", json!({"aside_id": a["id"]})).await;
        c.aside_done(a["id"].as_i64().unwrap()).await;
        if now_a_note {
            let mut note = card["item"].clone();
            note["kind"] = json!("note");
            let edit = json!({"view_id": card["id"], "item": note});
            let refused = c.try_call("view.update", edit).await;
            assert_eq!(refused.unwrap_err().0, "bad_request");
            let by_an_older_daemon = "UPDATE views SET item_json = json_set(item_json, '$.kind', \
                                      'note') WHERE item_json ->> '$.kind' = 'figure'";
            env.db().run(by_an_older_daemon);
        } else {
            c.call("view.delete", json!({"view_id": card["id"]})).await;
        }
        let branched = c.call("aside.branch", json!({"aside_id": a["id"]})).await;
        c.wait_event(|e| matches!(e, Event::Result { .. })).await;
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
    let same = json!({"view_id": card["id"], "item": card["item"]});
    c.call("view.update", same).await;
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
async fn the_branch_of_an_answered_question_and_its_retry_have_the_figure_as_it_was_asked_about() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let mut card = figure_card(&mut c, pid, reply).await;
    let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    card["item"]["text"] = json!("root = Stat(\"Build time\", \"9 s\")");
    let edit = json!({"view_id": card["id"], "item": card["item"]});
    c.call("view.update", edit).await;
    let branched = c.call("aside.branch", json!({"aside_id": a["id"]})).await;
    let nodes = c.nodes(pid).await;
    let branch = nodes
        .iter()
        .find(|n| Some(n.id) == branched["branch_node_id"].as_i64());
    let told = json!({"id": branch.unwrap().content.attachments[0].id});
    assert_eq!(c.call("attachment.get", told).await["data"], json!(FIGURE));
    let answer = (nodes.iter()).find(|n| n.parent_id == branch.map(|b| b.id));
    assert_eq!(answer.unwrap().content.attachments, []);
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
async fn a_question_that_had_to_be_asked_twice_keeps_what_it_was_asked_with() {
    let gone = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/claude/gone.ndjson"
    );
    let extra = format!("FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE='{gone}'");
    let env = Env::with_aside("allow", "aside_A", &extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let card = figure_card(&mut c, pid, reply).await;
    let ask = json!({"node_id": reply, "prompt": "make it blue", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert!(!env.argv(2).contains("--resume"), "asked twice");
    let kept = &done["content"]["attachments"];
    assert_eq!(kept.as_array().unwrap().len(), 2);
    assert_eq!(kept, &a["content"]["attachments"]);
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

#[tokio::test]
async fn an_at_path_in_a_figure_is_not_followed() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let card = card_of(&mut c, pid, reply, "root = Text(@/x/y)").await;
    let ask = json!({"node_id": reply, "prompt": "/why @/x/mine", "view_id": card["id"]});
    let a = c.call("aside.ask", ask).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    is_told_but_not_followed(&last_message(&env), "root = Text(@/x/y)");
    let typed = typed_into_the_cli(&env);
    assert!(typed.ends_with("\n\n/why @/x/mine"), "no command: {typed}");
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

#[tokio::test]
async fn switching_figures_leaves_the_process_of_an_open_chat_alone() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "one").await;
    setting(&mut c, "figures", json!(false)).await;
    let second = c.turn(first, "two").await;
    assert_eq!(spawns(&env), 1, "log:\n{}", env.log());
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    c.turn(second, "three").await;
    assert_eq!(spawns(&env), 2);
    assert!(!env.argv(1).contains(HOW), "{}", env.argv(1));
}
