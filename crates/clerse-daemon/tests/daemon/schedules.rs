use crate::harness::*;
use crate::messages::{inbox, sent_as};
use crate::spawned::Mcp;
use clerse_protocol::{Event, Pause};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const YEAR_2100: i64 = 4_102_444_800_000;
const HOUR: i64 = 60 * 60 * 1000;

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    since.as_millis() as i64
}

async fn add(c: &mut Client, node: i64, text: &str, when: Value) -> i64 {
    let new = json!({"node_id": node, "text": text, "when": when});
    c.ask("schedule.add", new).await["id"].as_i64().unwrap()
}

async fn list(c: &mut Client) -> Vec<Value> {
    let all = c.ask("schedule.list", json!({})).await;
    all.as_array().unwrap().clone()
}

fn due_at(env: &Env, schedule: i64, at: i64) {
    let set = "UPDATE schedules SET next_at = ?2 WHERE id = ?1";
    assert_eq!(env.db().change(set, (schedule, at)), 1);
}

async fn chat_after_a_turn() -> (Env, Client, i64, i64) {
    let env = Env::synthetic(&[init_line(), result_line("ok")]).await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    c.turn(root, "hello").await;
    (env, c, project, root)
}

#[tokio::test]
async fn a_message_with_a_time_is_sent_once_as_the_words_of_the_user() {
    let (env, mut c, project, root) = chat_after_a_turn().await;
    let when = json!({"kind": "once", "at": YEAR_2100});
    let id = add(&mut c, root, "  good morning ", when.clone()).await;
    let mut waits = list(&mut c).await;
    assert!(waits[0]["created_at"].take().is_i64());
    assert_eq!(
        waits,
        [
            json!({"id": id, "node_id": root, "project_id": project, "text": "  good morning ",
            "when": when, "next_at": YEAR_2100, "created_at": null})
        ]
    );

    due_at(&env, id, now());
    let other = add(&mut c, root, "much later", when).await;
    let sent = sent_as(&mut c, "  good morning ").await;
    assert_eq!(sent.content.written_by, None, "the user's own words");
    c.finished(sent.id + 1).await;
    let kept = c.ask("message.sent", json!({"node_id": root})).await;
    assert_eq!(kept.as_array().unwrap().len(), 1);
    assert_eq!(
        (&kept[0]["schedule_id"], &kept[0]["writer"]),
        (&json!(id), &json!("owner"))
    );
    let left: Vec<_> = list(&mut c).await.iter().map(|s| s["id"].clone()).collect();
    assert_eq!(left, [json!(other)]);
}

#[tokio::test]
async fn a_changed_message_goes_out_once_with_its_new_words() {
    let (env, mut c, _, root) = chat_after_a_turn().await;
    let when = json!({"kind": "once", "at": YEAR_2100});
    let id = add(&mut c, root, "old words", when).await;
    let when = json!({"kind": "once", "at": YEAR_2100 + HOUR});
    let new = json!({"schedule_id": id, "text": "new words", "when": when});
    let changed = c.ask("schedule.change", new).await;
    assert_eq!((&changed["id"], &changed["when"]), (&json!(id), &when));
    assert_eq!(list(&mut c).await, [changed]);

    due_at(&env, id, now());
    add(&mut c, root, "much later", when).await;
    let sent = sent_as(&mut c, "new words").await;
    c.finished(sent.id + 1).await;
    let kept = c.ask("message.sent", json!({"node_id": root})).await;
    assert_eq!(kept.as_array().unwrap().len(), 1);
    let late =
        json!({"schedule_id": id, "text": "too late", "when": {"kind": "once", "at": YEAR_2100}});
    let gone = c.try_ask("schedule.change", late).await.unwrap_err();
    assert_eq!(gone.0, "not_found");
}

#[tokio::test]
async fn what_was_due_while_the_daemon_was_off_waits_for_the_user() {
    let (mut env, mut c, project, root) = chat_after_a_turn().await;
    let once = json!({"kind": "once", "at": YEAR_2100});
    let once = add(&mut c, root, "only once", once).await;
    let often = json!({"kind": "hours", "hours": 1});
    let often = add(&mut c, root, "every hour", often).await;
    let was_due = now() - 3 * HOUR;
    let db = env.db();
    env.daemon.take().unwrap().shutdown().await;
    for id in [once, often] {
        due_at(&env, id, was_due);
    }
    env.start().await;

    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": project}))
        .await;
    let all = list(&mut c).await;
    let missed: Vec<_> = all.iter().map(|s| &s["missed_at"]).collect();
    assert_eq!(missed, [&json!(was_due); 2]);
    assert_eq!(all[0]["next_at"], Value::Null);
    let next = all[1]["next_at"].as_i64().unwrap();
    assert!(next > now() - HOUR && (next - was_due) % HOUR == 0);
    let messages = "SELECT COUNT(*) FROM messages";
    assert_eq!(db.value::<i64>(messages, []), 0, "nothing by itself");

    let sent = c.ask("schedule.send", json!({"schedule_id": once})).await;
    assert_eq!(
        (&sent["text"], &sent["schedule_id"]),
        (&json!("only once"), &json!(once))
    );
    sent_as(&mut c, "only once").await;
    c.ask("schedule.delete", json!({"schedule_id": often}))
        .await;
    assert_eq!(list(&mut c).await, Vec::<Value>::new());
    for gone in [once, often] {
        for call in ["schedule.send", "schedule.delete"] {
            let answer = c.try_ask(call, json!({"schedule_id": gone})).await;
            assert_eq!(answer.unwrap_err().0, "not_found", "{call}");
        }
    }
    assert_eq!(db.value::<i64>(messages, []), 1);
}

#[tokio::test]
async fn a_message_with_a_time_waits_in_a_paused_inbox_and_does_not_open_it() {
    let (env, mut c, _, root) = chat_after_a_turn().await;
    let pause = "INSERT INTO inboxes (window_head, paused, in_row) VALUES (?1, 'row', 10)
                 ON CONFLICT DO UPDATE SET paused = 'row', in_row = 10";
    env.db().change(pause, [root]);
    let once = json!({"kind": "once", "at": YEAR_2100});
    let id = add(&mut c, root, "later", once.clone()).await;
    due_at(&env, id, now());
    add(&mut c, root, "much later", once).await;
    crate::messages::heard(&mut c, |i| i.waiting.len() == 1).await;
    let left = inbox(&mut c, root).await;
    assert_eq!((left.paused, left.in_row), (Some(Pause::Row), 10));
    assert_eq!(list(&mut c).await.len(), 1, "it is due, not missed");
}

#[tokio::test]
async fn an_agent_can_neither_see_nor_set_a_message_with_a_time() {
    let (env, mut c, _, root) = chat_after_a_turn().await;
    let once = json!({"kind": "once", "at": YEAR_2100});
    let id = add(&mut c, root, "mine", once.clone()).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    for (method, params) in [
        ("schedule.list", json!({})),
        (
            "schedule.add",
            json!({"node_id": root, "text": "theirs", "when": once}),
        ),
        ("schedule.send", json!({"schedule_id": id})),
        ("schedule.delete", json!({"schedule_id": id})),
    ] {
        assert_eq!(mcp.ask(method, params.clone()).await, Some(Value::Null));
        let tool = json!({"name": method, "arguments": params});
        assert_eq!(mcp.ask("tools/call", tool).await, Some(Value::Null));
    }
    let left = list(&mut c).await;
    assert_eq!((left.len(), &left[0]["text"]), (1, &json!("mine")));
}

#[tokio::test]
async fn a_cleared_chat_keeps_its_messages_with_a_time() {
    let (env, mut c, _, root) = chat_after_a_turn().await;
    let once = json!({"kind": "once", "at": YEAR_2100});
    let id = add(&mut c, root, "good morning", once.clone()).await;
    let before = list(&mut c).await;
    c.ask("chat.clear", json!({"node_id": root})).await;
    assert_eq!(list(&mut c).await, before);
    due_at(&env, id, now());
    add(&mut c, root, "much later", once).await;
    let sent = sent_as(&mut c, "good morning").await;
    assert_eq!(sent.content.session_epoch, 1, "in the fresh session");
}

#[tokio::test]
async fn a_message_with_a_time_goes_to_the_model_of_the_last_message() {
    let env = Env::synthetic(&[init_line(), result_line("ok")]).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let picks = json!({"model": "haiku", "effort": "low"});
    c.turn_with(root, "hello", picks).await;
    let once = json!({"kind": "once", "at": YEAR_2100});
    let id = add(&mut c, root, "good morning", once.clone()).await;
    due_at(&env, id, now());
    add(&mut c, root, "much later", once).await;
    let sent = sent_as(&mut c, "good morning").await.content;
    let picks = (sent.model.as_deref(), sent.effort.as_deref());
    assert_eq!(picks, (Some("haiku"), Some("low")));
}

#[tokio::test]
async fn a_message_for_when_the_limit_resets_goes_on_by_itself_and_starts_nothing_to_look() {
    let limited = json!({"type": "result", "is_error": true, "result": "You've hit your limit",
        "session_id": "s", "api_error_status": 429});
    let env = Env::synthetic(&[init_line(), limited.to_string()]).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let started = c.start(root, "hello").await.unwrap();
    c.finished(started["assistant_node"]["id"].as_i64().unwrap())
        .await;
    let resets_at = |at: i64| {
        let window = json!({"id": "five_hour", "label": "5 hours", "used": 1.0, "resets_at": at});
        let usage = json!({"account_id": 1, "windows": [window], "received_at": 1});
        let set = "UPDATE accounts SET usage_json = ?1 WHERE id = 1";
        assert_eq!(env.db().change(set, [usage.to_string()]), 1);
    };
    resets_at(YEAR_2100);
    let from_a_chat = "from another chat";
    crate::messages::from_another_chat(&env, root, from_a_chat);
    let limit = json!({"kind": "limit", "account_id": 1});
    let id = add(&mut c, root, "go on", limit.clone()).await;
    crate::messages::heard(&mut c, |i| i.paused == Some(Pause::Failed)).await;
    let waits = list(&mut c).await;
    assert_eq!(waits[0]["when"], limit);
    assert_eq!(waits[0]["next_at"], json!(YEAR_2100 + 5000));

    let started = spawns(&env);
    let once = json!({"kind": "once", "at": YEAR_2100});
    due_at(&env, id, now());
    add(&mut c, root, "much later", once.clone()).await;
    let put_off = |e: &Event| match e {
        Event::SchedulesUpdated { schedules } => {
            schedules.len() == 2 && schedules[0].next_at == Some(YEAR_2100 + 5000)
        }
        _ => false,
    };
    c.wait_event(put_off).await;
    assert_eq!(inbox(&mut c, root).await.paused, Some(Pause::Failed));
    assert_eq!(spawns(&env), started, "a look starts no process");

    resets_at(now() - 1);
    due_at(&env, id, now());
    add(&mut c, root, "later still", once).await;
    let sent = sent_as(&mut c, "go on").await;
    c.finished(sent.id + 1).await;
    assert!(spawns(&env) <= started + 1, "only the one that replies");
    let left = inbox(&mut c, root).await.waiting;
    let left: Vec<_> = left.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(left, [from_a_chat]);
}
