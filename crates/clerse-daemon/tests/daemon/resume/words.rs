use super::*;

const RARE: &str = "zanzibar";

const ABOUT_THE_CHAT: &str = "
    INSERT INTO agents (id, project_id, chat_id, parent_node_id, tool_call_id, status, info_json, started_at)
        VALUES (71, :project, :chat, :reply, 'a', 'done', '{\"description\":\"zanzibar\"}', 1);
    INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at, agent_id)
        VALUES (900, :project, 'assistant', 'done', '{\"text\":\"zanzibar\"}', 1, 1, 71);
    INSERT INTO shells (id, project_id, chat_id, parent_node_id, tool_call_id, command, title, status, started_at)
        VALUES (72, :project, :chat, :reply, 's', 'echo zanzibar', '', 'done', 1);
    INSERT INTO asides (id, project_id, node_id, status, question, content_json, created_at, updated_at)
        VALUES (70, :project, :reply, 'done', 'zanzibar', '{\"text\":\"zanzibar\"}', 1, 1);
    INSERT INTO plans (node_id, tasks_json, updated_at) VALUES (:reply, '[{\"id\":\"1\",\"subject\":\"zanzibar\",\"status\":\"pending\"}]', 1);
    INSERT OR REPLACE INTO event_changes (what, project_id, n, at)
        SELECT value, :project, :n, :now FROM json_each('[\"agent:71\",\"node:900\",\"shell:72\",
            \"aside:70\",\"plan::reply\",\"chat_inbox::chat\",\"saved_prompts::chat\",
            \"chat_repos::chat\",\"chat_mode::chat\",\"chat_cleared::chat\",\"context_usage::reply\",
            \"chat_commands::chat:1\",\"chat_remote_control::chat\"]');";

struct World {
    env: Env,
    c: Client,
    project: i64,
    chat: i64,
    here: Place,
}

async fn world() -> World {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    let reply = c.turn(chat, RARE).await;
    c.parked().await;
    let title = json!({"node_id": chat, "by": "owner", "title": RARE});
    c.ask("chat.update", title).await;
    c.ask("inbox.save", json!({"node_id": chat, "text": RARE}))
        .await;
    let n = stands_at(&env).await.n as i64;
    let ids = [
        (":project", project),
        (":chat", chat),
        (":reply", reply),
        (":now", clerse_now()),
        (":n", n),
    ];
    let about = ids
        .iter()
        .fold(ABOUT_THE_CHAT.to_owned(), |sql, (name, id)| {
            sql.replace(name, &id.to_string())
        });
    env.db().run(&about);
    World {
        env,
        c,
        project,
        chat,
        here,
    }
}

#[tokio::test]
async fn words_of_a_wiped_chat_never_come_back_and_its_undo_brings_them() {
    let mut w = world().await;
    let stands = back(&mut w.env.client().await, since(w.project, &w.here)).await;
    for kind in ["agent", "shell", "aside", "plan", "saved_prompts"] {
        let told = stands.told();
        let is = |e: &String| e.starts_with(&format!("{kind}_updated"));
        assert!(told.iter().any(is), "{kind} is told while it stands");
    }
    assert!(stands.lines.contains(RARE));

    let wiped = w.c.ask("chat.wipe", json!({"node_id": w.chat})).await;
    let came = back(&mut w.env.client().await, since(w.project, &w.here)).await;
    assert_all_missed(&came);
    assert!(!came.lines.contains(RARE), "{}", came.lines);
    let told = came.told();
    let (chat, heir) = (w.chat, &wiped["heir_id"]);
    for wanted in [
        format!("node_updated {heir}"),
        format!("chat_wiped {chat}"),
        format!("node_deleted {chat}"),
        "node_deleted 900".to_owned(),
    ] {
        assert!(told.contains(&wanted), "{wanted} in {told:?}");
    }
    for row in (w.env.db()).rows::<(String,)>("SELECT what FROM event_changes", []) {
        assert!(!row.0.contains(RARE), "{row:?}");
    }

    let undo = json!({"wipe_id": wiped["wipe_id"]});
    w.c.ask("chat.unwipe", undo).await;
    let came = back(&mut w.env.client().await, since(w.project, &w.here)).await;
    assert!(came.told().contains(&format!("node_updated {chat}")));
    assert!(came.told().contains(&format!("node_deleted {heir}")));
    assert!(came.lines.contains(RARE));
}

#[tokio::test]
async fn words_of_an_erased_chat_never_come_back() {
    let mut w = world().await;
    w.c.ask("chat.wipe", json!({"node_id": w.chat})).await;
    w.env.db().run("UPDATE wipes SET wiped_at = 1");
    w.env.restart().await;
    let came = back(&mut w.env.client().await, since(w.project, &w.here)).await;
    assert_all_missed(&came);
    assert!(!came.lines.contains(RARE), "{}", came.lines);
    let told = came.told();
    assert!(told.contains(&format!("node_deleted {}", w.chat)));
    assert!(!told.iter().any(|e| e.starts_with("chat_wiped")));
}

#[tokio::test]
async fn a_deleted_branch_comes_as_deleted_with_all_under_it() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    let first = c.turn(root, "one").await;
    let (asked, reply) = c.turn_with(first, RARE, json!({})).await;
    c.parked().await;
    c.ask("node.delete", json!({"node_id": asked})).await;
    let came = back(&mut env.client().await, since(project, &here)).await;
    assert!(!came.lines.contains(RARE), "{}", came.lines);
    let told = came.told();
    for gone in [asked, reply] {
        assert!(told.contains(&format!("node_deleted {gone}")), "{told:?}");
        assert!(!told.contains(&format!("node_updated {gone}")), "{told:?}");
    }
    assert!(told.contains(&format!("node_updated {first}")));
}

#[tokio::test]
async fn a_wipe_that_was_not_told_to_the_end_makes_all_places_before_it_too_old() {
    let mut w = world().await;
    w.env.db().refuse("UPDATE OF place ON canvas_chats");
    let told = w.c.try_ask("chat.wipe", json!({"node_id": w.chat})).await;
    w.env.db().stop_refusing();
    told.expect_err("the canvas could not be settled");
    let wipes: i64 = w.env.db().value("SELECT count(*) FROM wipes", []);
    assert_eq!(wipes, 1, "it is wiped all the same");
    let came = back(&mut w.env.client().await, since(w.project, &w.here)).await;
    assert_eq!(came.answer.projects[0].is, CatchUp::Old);
}

#[tokio::test]
async fn a_layout_and_a_card_from_before_a_wipe_that_rewrote_them_are_not_kept() {
    let mut w = world().await;
    let progress = json!({"kind": "progress", "title": "Progress"});
    let card = json!({"project_id": w.project, "node_id": w.chat, "item": progress});
    let card = w.c.ask("view.create", card).await["id"].clone();
    let section =
        json!({"root": w.chat, "x": 0.0, "y": 0.0, "w": 900.0, "h": 700.0, "chat_w": 400.0});
    let layout = json!({"project_id": w.project, "layout": {"sections": [section]}});
    w.c.ask("canvas.set", layout.clone()).await;
    let seen = stands_at(&w.env).await;
    w.c.ask("chat.wipe", json!({"node_id": w.chat})).await;
    let mut late = w.env.client().await;
    let item = json!({"view_id": card, "item": progress});
    for (method, change) in [("canvas.set", layout), ("view.update", item)] {
        let no = late.try_ask(method, with_seen(change, &seen)).await;
        assert_eq!(no.expect_err(method).0, "conflict", "{method}");
    }
}
