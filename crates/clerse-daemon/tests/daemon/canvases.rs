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
