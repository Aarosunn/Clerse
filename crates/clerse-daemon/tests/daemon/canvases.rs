use crate::harness::{Client, Env};
use clerse_protocol::{CanvasFull, ErrorCode, Event, Node, Outcome};
use serde_json::{Value, json};
use std::collections::BTreeSet;

async fn on_canvas(c: &mut Client, pid: i64) -> BTreeSet<i64> {
    let canvas = c.call("canvas.chats", json!({"project_id": pid})).await;
    let chats = canvas["chats"].as_array().unwrap();
    chats
        .iter()
        .map(|c| c["chat_id"].as_i64().unwrap())
        .collect()
}

async fn show(c: &mut Client, pid: i64, chat: i64) {
    c.call("canvas.show", json!({"project_id": pid, "node_id": chat}))
        .await;
}

async fn moved(c: &mut Client, chat: i64, off: bool) {
    let is = |n: &Node| n.id == chat && n.content.off_canvas == off;
    c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if is(node)))
        .await;
}

#[tokio::test]
async fn the_sixth_chat_sends_the_oldest_away_and_a_message_brings_it_back() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    let mut chats = vec![first];
    for _ in 0..4 {
        chats.push(c.new_chat(pid).await);
    }
    let mut replies = vec![];
    for chat in &chats {
        replies.push(c.turn(*chat, "hi").await);
    }
    let mut other = env.client().await;
    show(&mut other, pid, chats[1]).await;

    let sixth = c.new_chat(pid).await;
    moved(&mut c, first, true).await;
    c.turn(sixth, "hi").await;
    show(&mut c, pid, sixth).await;
    c.start(replies[0], "are you there?").await.unwrap();
    moved(&mut c, first, false).await;
    moved(&mut c, chats[2], true).await;
    let left = [first, chats[1], chats[3], chats[4], sixth];
    assert_eq!(on_canvas(&mut c, pid).await, left.into());
}

#[tokio::test]
async fn a_message_to_a_chat_that_left_waits_while_the_five_work() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    for n in 0..5 {
        let chat = c.new_chat(pid).await;
        c.start(chat, &n.to_string()).await.unwrap();
    }
    moved(&mut c, first, true).await;
    let before = on_canvas(&mut c, pid).await;

    let send = json!({"node_id": first, "prompt": "x"});
    let line = json!({"id": 900, "method": "turn.send", "params": send});
    let Outcome::Error(refused) = c.raw(&format!("{line}\n")).await.outcome else {
        panic!("it was sent")
    };
    assert_eq!(refused.code, ErrorCode::CanvasFull);
    let why = "the canvas is full: 5 work. Wait, or close a chat.";
    assert_eq!(refused.message, why);
    let full = CanvasFull {
        busy: 5,
        ..CanvasFull::default()
    };
    assert_eq!(refused.full, Some(full));
    let nodes: Value = c.call("node.list", json!({"project_id": pid})).await;
    let kept = nodes.as_array().unwrap().iter().find(|n| n["id"] == first);
    assert_eq!(kept.unwrap()["status"], "draft", "it can be sent again");
    let e = c
        .try_call("branch.create", json!({"project_id": pid}))
        .await;
    assert_eq!(e.unwrap_err().0, "canvas_full");
    assert_eq!(on_canvas(&mut c, pid).await, before);

    let set = |n: i64| json!({"scope": "global", "key": "max_canvas_chats", "value": n});
    for wrong in [0, 21] {
        let e = c.try_call("settings.set", set(wrong)).await;
        assert_eq!(e.unwrap_err().0, "bad_request");
    }
    c.call("settings.set", set(6)).await;
    c.start(first, "x").await.unwrap();
    assert_eq!(on_canvas(&mut c, pid).await.len(), 6);
}

async fn folder_b(env: &Env) -> (Client, i64, std::path::PathBuf) {
    let path = env.dir.path().join("b");
    std::fs::create_dir(&path).unwrap();
    let mut c = env.client().await;
    let p = c.call("project.add", json!({"path": path})).await;
    let pid = p["id"].as_i64().unwrap();
    c.call("events.subscribe", json!({"project_id": pid})).await;
    (c, pid, path)
}

fn heard(c: &mut Client, here: i64) -> Vec<(bool, i64)> {
    let node = |e: Event| match e {
        Event::NodeCreated { node } | Event::NodeUpdated { node } => Some((false, node.id)),
        Event::AssistantDelta { node_id, .. }
        | Event::ToolUse { node_id, .. }
        | Event::Result { node_id, .. } => Some((false, node_id)),
        Event::CanvasChatsUpdated { canvas } if canvas.project_id == here => {
            Some((true, canvas.chats.len() as i64))
        }
        _ => None,
    };
    c.events.drain(..).filter_map(node).collect()
}

#[tokio::test]
async fn a_window_hears_a_guest_from_the_moment_it_comes_until_it_leaves() {
    let env = Env::new("deny").await;
    let mut a = env.client().await;
    let (here, _) = a.setup(&env.proj()).await;
    let (mut b, there, _) = folder_b(&env).await;
    let (guest, other) = (b.new_chat(there).await, b.new_chat(there).await);
    on_canvas(&mut a, here).await;
    a.events.clear();

    show(&mut b, here, guest).await;
    b.start(other, "not for you").await.unwrap();
    let sent = b.start(guest, "write").await.unwrap();
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();
    let first = b.control_request().await;
    let second = b.control_request().await;
    let ask = [first, second]
        .into_iter()
        .find(|r| r.node_id == reply)
        .unwrap();
    on_canvas(&mut a, here).await;
    let said = heard(&mut a, here);
    assert_eq!(said[0], (true, 2), "the canvas is told first: {said:?}");
    let nodes: BTreeSet<i64> = (said.iter().filter(|h| !h.0)).map(|h| h.1).collect();
    assert_eq!(nodes, [guest, reply].into());

    show(&mut b, there, guest).await;
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    b.call("permission.respond", yes).await;
    b.finished(reply).await;
    on_canvas(&mut a, here).await;
    let said = heard(&mut a, here);
    let left = said.iter().position(|h| *h == (true, 1)).unwrap();
    assert!(said[left..].iter().all(|h| h.0), "{said:?}");
}

#[tokio::test]
async fn a_guest_goes_by_its_own_folder() {
    let env = Env::new("deny").await;
    let script = env.dir.path().join("claude.sh");
    let places = env.dir.path().join("places");
    let place = format!("#!/bin/sh\npwd >> '{}'\n", places.display());
    let old = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, old.replacen("#!/bin/sh\n", &place, 1)).unwrap();
    let mut a = env.client().await;
    let (here, own) = a.setup(&env.proj()).await;
    let (mut b, there, path) = folder_b(&env).await;
    let guest = b.new_chat(there).await;
    show(&mut a, here, guest).await;

    let sent = a.start(guest, "write").await.unwrap();
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();
    let ask = a.control_request().await;
    let always = json!({"request_id": ask.request_id, "decision": "allow_always"});
    a.call("permission.respond", always).await;
    a.finished(reply).await;
    let ran_in = std::fs::read_to_string(&places).unwrap();
    let path = std::fs::canonicalize(path).unwrap();
    assert_eq!(ran_in.lines().last(), path.to_str());
    let rules = a.call("allow_rule.list", json!({})).await;
    let of: Vec<_> = (rules.as_array().unwrap().iter())
        .map(|r| r["project_id"].as_i64())
        .collect();
    assert_eq!(of, [Some(there)]);
    a.start(own, "write").await.unwrap();
    a.control_request().await;

    let parent = json!({"project_id": there, "parent_id": reply});
    let branch = a.call("branch.create", parent).await["id"].clone();
    a.call("node.delete", json!({"node_id": branch})).await;
    a.call("node.restore", json!({"node_id": branch})).await;
    let gone = json!({"project_id": here, "state": "archived"});
    a.call("project.update", gone).await;
    let nodes = b.nodes(there).await;
    let ids: BTreeSet<i64> = nodes.iter().map(|n| n.id).collect();
    assert!(ids.is_superset(&[guest, reply, branch.as_i64().unwrap()].into()));
    assert!(nodes.iter().all(|n| n.project_id == there));
    show(&mut b, there, guest).await;
    assert_eq!(on_canvas(&mut b, there).await, [guest].into());
}
