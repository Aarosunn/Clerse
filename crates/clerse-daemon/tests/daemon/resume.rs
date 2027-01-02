use crate::harness::*;
use clerse_protocol::{
    CatchUp, DaemonVersion, Event, EventMsg, NodeStatus, Outcome, Place, Resumed, ServerMsg,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use tokio::io::AsyncWriteExt;

mod starts;
mod words;

const UNKNOWN_RUN: &str = "c41a000000000000000000000000009e";
const PICTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

struct Back {
    before: Vec<EventMsg>,
    answer: Resumed,
    missed: Vec<EventMsg>,
    lines: String,
}

impl Back {
    fn told(&self) -> Vec<String> {
        self.missed.iter().map(named).collect()
    }
}

fn named(event: &EventMsg) -> String {
    let v = serde_json::to_value(&event.event).unwrap();
    let within = [
        ("/node", "id"),
        ("/view", "id"),
        ("/aside", "id"),
        ("/agent", "id"),
        ("/shell", "id"),
        ("/project", "id"),
        ("/canvas", "project_id"),
        ("/inbox", "node_id"),
        ("", "node_id"),
        ("", "view_id"),
        ("", "aside_id"),
        ("", "project_id"),
    ];
    let id = (within.iter()).find_map(|(of, field)| v.pointer(of)?[field].as_i64());
    let id = id.map_or(String::new(), |id| format!(" {id}"));
    format!("{}{id}", v["event"].as_str().unwrap())
}

async fn stands_at(env: &Env) -> Place {
    let first = env.client().await.first.expect("it is open");
    let first: DaemonVersion = serde_json::from_value(first).unwrap();
    first.at.expect("where the numbers stand")
}

async fn try_back(c: &mut Client, params: Value) -> Result<Back, String> {
    let id = c.next_id;
    c.next_id += 1;
    let line = json!({"id": id, "method": "events.resume", "params": params});
    let line = format!("{line}\n");
    c.wr.write_all(line.as_bytes()).await.unwrap();
    let mut before = vec![];
    let answer = loop {
        match c.read().await {
            ServerMsg::Event(event) => before.push(*event),
            ServerMsg::Response(answer) => break answer,
        }
    };
    let answer: Resumed = match answer.outcome {
        Outcome::Result(answer) => serde_json::from_value(answer).unwrap(),
        Outcome::Error(e) => return Err(format!("{}: {}", wire_code(e.code), e.message)),
    };
    let (mut missed, mut lines) = (vec![], String::new());
    for _ in 0..answer.missed {
        match c.read().await {
            ServerMsg::Event(event) => {
                lines += &serde_json::to_string(&*event).unwrap();
                missed.push(*event);
            }
            ServerMsg::Response(r) => panic!("an answer among what was missed: {r:?}"),
        }
    }
    Ok(Back {
        before,
        answer,
        missed,
        lines,
    })
}

async fn back(c: &mut Client, params: Value) -> Back {
    try_back(c, params).await.expect("events.resume works")
}

fn since(project: i64, place: &Place) -> Value {
    json!({"project_id": project, "common": place,
        "projects": [{"project_id": project, "after": place}]})
}

fn assert_all_missed(back: &Back) {
    assert_eq!(back.answer.common, Some(CatchUp::Missed));
    for project in &back.answer.projects {
        assert_eq!(project.is, CatchUp::Missed, "{project:?}");
    }
}

fn of_unknown_run(n: u64) -> Place {
    serde_json::from_value(json!({"run": UNKNOWN_RUN, "n": n})).unwrap()
}

fn idea(text: &str) -> Value {
    json!({"kind": "note", "title": "idea", "text": text})
}

async fn note(c: &mut Client, project: i64, text: &str) -> i64 {
    let view = json!({"project_id": project, "item": idea(text)});
    c.ask("view.create", view).await["id"].as_i64().unwrap()
}

fn says(words: &[&str]) -> Vec<String> {
    let mut lines = vec![init_line(), text_start_line()];
    lines.extend(words.iter().map(|word| delta_line(word)));
    lines.extend([assistant_text_line(&words.concat()), result_line("")]);
    lines
}

#[tokio::test]
async fn the_daemon_says_that_it_numbers_its_changes() {
    let env = Env::new("allow").await;
    let first = env.client().await.first.unwrap();
    let can = first["can"].as_array().expect("it says what it can");
    assert!(can.contains(&json!("numbers")), "{first}");
}

#[tokio::test]
async fn a_client_that_was_away_gets_each_changed_thing_once_as_it_is_now() {
    let env = Env::new("allow").await;
    let mut works = env.client().await;
    let (project, chat) = works.setup(&env.proj()).await;
    let first = note(&mut works, project, "one").await;
    let second = note(&mut works, project, "two").await;
    note(&mut works, project, "untouched").await;
    let away = stands_at(&env).await;

    works.ask("collection.add", json!({"name": "Work"})).await;
    for text in ["changed", "changed again"] {
        let change = json!({"view_id": first, "item": idea(text)});
        works.ask("view.update", change).await;
    }
    works.ask("view.delete", json!({"view_id": second})).await;
    let new = note(&mut works, project, "four").await;
    for (method, params) in [
        (
            "chat.update",
            json!({"node_id": chat, "title": "Plans", "by": "owner"}),
        ),
        ("inbox.save", json!({"node_id": chat, "text": "later"})),
        ("chat.set_mode", json!({"node_id": chat, "mode": "bypass"})),
    ] {
        works.ask(method, params).await;
    }
    let branch = works.new_chat(project).await;

    let came = back(&mut env.client().await, since(project, &away)).await;
    assert_all_missed(&came);
    assert!(came.before.is_empty(), "{:?}", came.before);
    let wanted = [
        "collections_updated".to_owned(),
        format!("node_updated {chat}"),
        format!("node_updated {branch}"),
        format!("view_updated {first}"),
        format!("view_updated {new}"),
        format!("chat_mode_updated {chat}"),
        format!("saved_prompts_updated {project}"),
        format!("canvas_chats_updated {project}"),
        format!("view_deleted {second}"),
    ];
    let (mut told, mut all) = (came.told(), wanted.to_vec());
    assert_eq!(told.first(), wanted.first(), "whole lists come first");
    assert_eq!(told.last(), wanted.last(), "what is gone comes last");
    assert_eq!(told[1..3], wanted[1..3], "then the messages");
    told.sort();
    all.sort();
    assert_eq!(told, all);
    assert!(came.lines.contains("changed again") && came.lines.contains("Plans"));
    for event in &came.missed {
        let n = event.n.expect("the number of its last change");
        assert!(n > away.n && n <= came.answer.at.n, "{event:?}");
    }
    let again = back(&mut env.client().await, since(project, &came.answer.at)).await;
    assert_all_missed(&again);
    assert_eq!(again.told(), [""; 0], "nothing changed since");
}

#[tokio::test]
async fn ten_changes_come_as_ten_events_with_rising_numbers() {
    let env = Env::new("allow").await;
    let mut works = env.client().await;
    let (project, _) = works.setup(&env.proj()).await;
    let away = stands_at(&env).await;
    let mut wanted = vec![];
    for n in 0..10 {
        let view = note(&mut works, project, &format!("note {n}")).await;
        wanted.push(format!("view_updated {view}"));
    }
    let came = back(&mut env.client().await, since(project, &away)).await;
    assert_eq!(came.told(), wanted);
    let numbers: Vec<_> = came.missed.iter().map(|e| e.n.unwrap()).collect();
    let rising: Vec<_> = (away.n + 1..).take(10).collect();
    assert_eq!(numbers, rising);
}

fn card(event: &EventMsg) -> i64 {
    match &event.event {
        Event::ViewUpdated { view } => view.id,
        other => panic!("only cards changed: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_changes_while_a_client_comes_back_is_neither_lost_nor_doubled() {
    const NOTES: usize = 300;
    let env = Env::new("allow").await;
    let mut works = env.client().await;
    let (project, _) = works.setup(&env.proj()).await;
    let mut place = stands_at(&env).await;
    let work = tokio::spawn(async move {
        let mut made = BTreeSet::new();
        for n in 0..NOTES {
            made.insert(note(&mut works, project, &format!("{n}")).await);
        }
        made
    });
    let (mut have, mut times) = (BTreeSet::new(), 0);
    while have.len() < NOTES {
        times += 1;
        let mut c = env.client().await;
        let came = back(&mut c, since(project, &place)).await;
        assert_all_missed(&came);
        place = came.answer.at;
        assert!(came.before.iter().all(|e| e.n.unwrap() <= place.n));
        let things: BTreeSet<_> = came.missed.iter().map(card).collect();
        assert_eq!(things.len(), came.missed.len(), "each thing once");
        have.extend(things);
        for _ in 0..3 {
            if have.len() == NOTES {
                break;
            }
            let ServerMsg::Event(event) = c.read().await else {
                panic!("nothing was asked");
            };
            let n = event.n.unwrap();
            assert!(n > place.n, "{n} came after {}", place.n);
            place.n = n;
            have.insert(card(&event));
        }
    }
    assert!(times > 1, "it was away in between");
    assert_eq!(have, work.await.unwrap());
}

#[tokio::test]
async fn a_place_that_is_no_good_is_told_apart() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    let never_given = Place {
        n: here.n + 1,
        ..here.clone()
    };
    for (place, is) in [
        (&here, CatchUp::Missed),
        (&of_unknown_run(here.n), CatchUp::Other),
        (&never_given, CatchUp::Other),
    ] {
        let came = back(&mut c, since(project, place)).await;
        assert_eq!(came.answer.common, Some(is), "{place:?}");
        assert_eq!(came.answer.projects[0].is, is, "{place:?}");
        assert_eq!(came.answer.missed, 0, "{place:?}");
    }
    let gone = json!({"projects": [{"project_id": 99, "after": here}]});
    let gone = back(&mut c, gone).await.answer;
    assert_eq!((gone.common, gone.projects[0].is), (None, CatchUp::Gone));

    env.daemon.take().unwrap().shutdown().await;
    env.db().run("UPDATE event_runs SET last_n = NULL");
    env.start().await;
    let came = back(&mut env.client().await, since(project, &here)).await;
    assert_eq!(came.answer.common, Some(CatchUp::Old));
    assert_eq!(came.answer.projects[0].is, CatchUp::Old);
}

#[tokio::test]
async fn too_many_changes_in_one_canvas_are_read_anew() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    c.ask("collection.add", json!({"name": "Work"})).await;
    for (from, to, is, missed) in [
        (1, 2000, CatchUp::Missed, 2001),
        (2001, 2001, CatchUp::Old, 1),
    ] {
        env.db().run(&format!(
            "WITH RECURSIVE i(i) AS (SELECT {from} UNION ALL SELECT i + 1 FROM i WHERE i < {to})
             INSERT INTO event_changes (what, project_id, n, at)
             SELECT 'view:' || (100000 + i), {project}, {}, 1 FROM i",
            here.n + 1
        ));
        let came = back(&mut env.client().await, since(project, &here)).await;
        assert_eq!(came.answer.projects[0].is, is);
        assert_eq!(came.answer.common, Some(CatchUp::Missed));
        assert_eq!(came.answer.missed, missed);
    }
}

#[tokio::test]
async fn a_call_that_is_refused_changes_nothing() {
    let env = Env::new("allow").await;
    let mut works = env.client().await;
    let (project, _) = works.setup(&env.proj()).await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": project}))
        .await;
    let here = stands_at(&env).await;
    let many: Vec<_> = (0..1001)
        .map(|n| json!({"project_id": n, "after": here}))
        .collect();
    for (params, code) in [
        (json!({"project_id": 99}), "not_found"),
        (json!({"project_id": 99, "common": here}), "not_found"),
        (json!({"common": {"run": "short", "n": 1}}), "bad_request"),
        (json!({"projects": many}), "bad_request"),
    ] {
        let no = try_back(&mut c, params.clone()).await.err();
        let no = no.unwrap_or_else(|| panic!("{code} was expected"));
        assert!(no.starts_with(code), "{no}");
        assert!(!no.contains("cannot do that yet"), "{no}");
    }
    let view = note(&mut works, project, "still heard").await;
    c.wait_event(|e| matches!(e, Event::ViewUpdated { view: v } if v.id == view))
        .await;
}

#[tokio::test]
async fn going_to_another_canvas_brings_what_it_missed_and_ends_the_old_one() {
    let env = Env::new("allow").await;
    let mut works = env.client().await;
    let (one, _) = works.setup(&env.proj()).await;
    let other = env.dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let two = works.ask("project.add", json!({"path": other})).await;
    let two = two["id"].as_i64().unwrap();
    let mut c = env.client().await;
    let here = stands_at(&env).await;
    back(&mut c, since(one, &here)).await;
    let chat = works.new_chat(two).await;
    let go = json!({"project_id": two, "projects": [{"project_id": two, "after": here}]});
    let came = back(&mut c, go).await;
    assert_eq!(came.answer.common, None);
    let canvas = format!("canvas_chats_updated {two}");
    assert_eq!(
        came.told(),
        [format!("node_updated {chat}"), canvas.clone()]
    );
    let live: Vec<_> = came.before.iter().map(named).collect();
    assert!(live.contains(&canvas), "what goes to everyone: {live:?}");

    note(&mut works, one, "not heard").await;
    let view = note(&mut works, two, "heard").await;
    let first = c
        .wait_event(|e| matches!(e, Event::ViewUpdated { .. }))
        .await;
    assert!(matches!(first, Event::ViewUpdated { view: v } if v.id == view));
}

#[tokio::test]
async fn a_reply_is_one_event_after_it_ran_and_its_pieces_write_nothing() {
    let words: Vec<String> = (0..200).map(|n| format!("word{n} ")).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let env = Env::synthetic(&says(&words)).await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    let reply = c.turn(root, "go").await;
    c.parked().await;
    let came = back(&mut env.client().await, since(project, &here)).await;
    assert_all_missed(&came);
    let name = format!("node_updated {reply}");
    let of_reply = came.told().into_iter().filter(|e| *e == name);
    assert_eq!(of_reply.count(), 1);
    assert!(came.lines.contains("word199"));
    assert!(came.answer.at.n - here.n > 200, "each piece had a number");
    let db = env.db();
    let rows: i64 = db.value("SELECT count(*) FROM event_changes", []);
    assert!(rows < 30, "{rows} rows");
    let words = "SELECT count(*) FROM event_changes WHERE what LIKE '%word%'";
    assert_eq!(db.value::<i64>(words, []), 0);
}

#[tokio::test]
async fn an_answered_request_is_pending_nowhere_after_coming_back() {
    let env = Env::new("ask").await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    c.ask("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let asked = c.control_request().await;
    let waits = back(&mut env.client().await, since(project, &here)).await;
    assert_eq!(waits.answer.permissions, std::slice::from_ref(&asked));

    let yes = json!({"request_id": asked.request_id, "decision": "allow"});
    c.ask("permission.respond", yes).await;
    c.finished(asked.node_id).await;
    c.parked().await;
    let came = back(&mut env.client().await, since(project, &waits.answer.at)).await;
    assert!(came.answer.permissions.is_empty());
    assert!(!came.lines.contains("\"pending\""), "{}", came.lines);
    let is_done = |e: &EventMsg| {
        matches!(&e.event, Event::NodeUpdated { node }
            if node.id == asked.node_id && node.status == NodeStatus::Done)
    };
    assert!(came.missed.iter().any(is_done), "{:?}", came.told());
}

#[tokio::test]
async fn a_client_cannot_set_what_counts_as_too_old() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let set = json!({"scope": "global", "key": "events_floor", "value": 0});
    let no = c.try_ask("settings.set", set).await;
    let no = no.expect_err("the daemon keeps it itself");
    assert_eq!(no.0, "bad_request", "{}", no.1);
}

fn camera_at(project: i64, x: f64) -> Value {
    let camera = json!({"x": x, "y": 0.0, "zoom": 1.0});
    json!({"project_id": project, "layout": {"camera": camera}})
}

async fn camera(c: &mut Client, project: i64) -> Option<f64> {
    let layout = c.ask("canvas.get", json!({"project_id": project})).await;
    layout["camera"]["x"].as_f64()
}

fn with_seen(mut change: Value, seen: &Place) -> Value {
    change["seen"] = json!(seen);
    change
}

#[tokio::test]
async fn a_layout_from_before_the_line_broke_is_kept_only_if_no_other_came_since() {
    let env = Env::new("allow").await;
    let mut other = env.client().await;
    let (project, _) = other.setup(&env.proj()).await;
    other.ask("canvas.set", camera_at(project, 1.0)).await;
    let seen = stands_at(&env).await;
    note(&mut other, project, "no layout").await;
    let set = |x, seen: &Place| with_seen(camera_at(project, x), seen);
    let mut fits = env.client().await;
    fits.ask("canvas.set", set(2.0, &seen)).await;
    assert_eq!(camera(&mut other, project).await, Some(2.0));

    let mut late = env.client().await;
    let no_good = of_unknown_run(stands_at(&env).await.n);
    for seen in [&seen, &no_good] {
        let no = late.try_ask("canvas.set", set(3.0, seen)).await;
        assert_eq!(no.unwrap_err().0, "conflict", "{seen:?}");
    }
    assert_eq!(camera(&mut other, project).await, Some(2.0));

    let mut has_read = env.client().await;
    camera(&mut has_read, project).await;
    has_read.ask("canvas.set", set(4.0, &seen)).await;
    assert_eq!(camera(&mut other, project).await, Some(4.0));
}

#[tokio::test]
async fn a_card_from_before_the_line_broke_is_kept_only_if_no_other_came_since() {
    let env = Env::new("allow").await;
    let mut other = env.client().await;
    let (project, _) = other.setup(&env.proj()).await;
    let view = note(&mut other, project, "one").await;
    let write = |text, seen: &Place| with_seen(json!({"view_id": view, "item": idea(text)}), seen);
    let seen = stands_at(&env).await;
    let only_shown = json!({"view_id": view, "state": "minimised"});
    other.ask("view.update", only_shown).await;
    let mut fits = env.client().await;
    fits.ask("view.update", write("two", &seen)).await;
    let mut late = env.client().await;
    let no = late.try_ask("view.update", write("three", &seen)).await;
    assert_eq!(no.unwrap_err().0, "conflict");
    let views = json!({"project_id": project});
    let views = other.ask("view.list", views).await;
    assert_eq!(views[0]["item"]["text"], "two");
    let now = stands_at(&env).await;
    late.ask("view.update", write("three", &now)).await;
}

#[tokio::test]
async fn a_client_that_asks_for_no_numbers_hears_what_it_always_heard() {
    let env = Env::synthetic(&says(&["Hel", "lo"])).await;
    let (mut works, mut old) = (env.client().await, env.client().await);
    let (project, root) = works.setup(&env.proj()).await;
    old.call("events.subscribe", json!({"project_id": project}))
        .await;
    let reply = works.turn(root, "go").await;
    let mut text = String::new();
    loop {
        let of_reply = |e: &Event| matches!(e, Event::AssistantDelta { .. } | Event::Result { .. });
        match old.wait_event(of_reply).await {
            Event::AssistantDelta { text: piece, .. } => text += &piece,
            Event::Result { node_id, .. } => {
                assert_eq!(node_id, reply);
                break;
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(text, "Hello");
}

#[tokio::test]
async fn a_lean_client_gets_a_missed_card_without_its_picture() {
    let env = Env::new("allow").await;
    let mut works = env.client().await;
    let (project, _) = works.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    let item = json!({"kind": "image", "title": "p", "media_type": "image/png", "data": PICTURE});
    let card = json!({"project_id": project, "item": item});
    let card = works.ask("view.create", card).await["id"].clone();
    for is_lean in [false, true] {
        let mut c = env.stranger().await;
        let who = json!({"key": env.key(), "lean": is_lean});
        c.ask("daemon.version", who).await;
        let came = back(&mut c, since(project, &here)).await;
        assert_eq!(came.told(), [format!("view_updated {card}")]);
        assert_eq!(came.lines.contains(PICTURE), !is_lean);
        assert_eq!(came.lines.contains("\"data_bytes\""), is_lean);
    }
}
