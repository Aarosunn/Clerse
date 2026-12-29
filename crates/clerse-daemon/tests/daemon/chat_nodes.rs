use crate::agents::{finished, started};
use crate::harness::{Client, Env, ask_line, delta_line, init_line, text_start_line, wire_code};
use crate::spawned::{agents, chat_of};
use clerse_protocol::ErrorCode;
use serde_json::{Value, json};
use std::collections::BTreeMap;

async fn chat_at(c: &mut Client, node: i64) -> Value {
    c.call("chat.nodes", json!({"node_id": node})).await
}

async fn refused(c: &mut Client, node: i64) -> String {
    let asked = c.try_call("chat.nodes", json!({"node_id": node})).await;
    asked.unwrap_err().0
}

async fn branch(c: &mut Client, pid: i64, at: &str, node: i64) -> i64 {
    let made = c.call("branch.create", json!({"project_id": pid, at: node}));
    made.await["id"].as_i64().unwrap()
}

async fn listed(c: &mut Client, pid: i64) -> Vec<Value> {
    let nodes = c.call("node.list", json!({"project_id": pid})).await;
    serde_json::from_value(nodes).unwrap()
}

fn id(node: &Value) -> i64 {
    node["id"].as_i64().unwrap()
}

#[tokio::test]
async fn every_message_names_its_chat_and_all_chats_together_are_the_list() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    let reply = c.turn(first, "one").await;
    let below = branch(&mut c, pid, "parent_id", reply).await;
    c.turn(below, "below the reply").await;
    let (replaced, _) = c.turn_with(reply, "two", json!({})).await;
    let (_, again) = c.resent(json!({"node_id": replaced})).await;
    let (_, first_again) = c.resent(json!({"node_id": first, "prompt": "ONE"})).await;
    let beside = branch(&mut c, pid, "message_id", first).await;
    c.turn(beside, "beside the first").await;
    let nested = branch(&mut c, pid, "message_id", beside).await;
    let nested_reply = c.turn(nested, "beside that one").await;
    let gone = branch(&mut c, pid, "parent_id", reply).await;
    let gone_reply = c.turn(gone, "deleted").await;
    for deleted in [beside, gone] {
        c.call("node.delete", json!({"node_id": deleted})).await;
    }

    let second = c.new_chat(pid).await;
    let second_reply = c.turn(second, "another chat").await;
    let cut = branch(&mut c, pid, "parent_id", second_reply).await;
    let cut_reply = c.turn(cut, "cut loose").await;
    let clear = json!({"node_id": second_reply});
    c.call("chat.clear", clear).await;
    c.parked().await;

    let list = listed(&mut c, pid).await;
    let mut chat_of_message = BTreeMap::new();
    let mut chats = BTreeMap::new();
    for node in &list {
        let chat = chat_at(&mut c, id(node)).await;
        let head = chat["chat_id"].as_i64().unwrap();
        chat_of_message.insert(id(node), head);
        assert_eq!(*chats.entry(head).or_insert_with(|| chat.clone()), chat);
    }
    for (head, chat) in &chats {
        let own = list.iter().filter(|n| chat_of_message[&id(n)] == *head);
        let own: Vec<Value> = own.cloned().collect();
        assert_eq!(chat["nodes"], json!(own), "chat {head}");
    }
    assert_eq!(chats.into_keys().collect::<Vec<_>>(), [first, second, cut]);
    let of_first = [
        first,
        reply,
        below,
        replaced,
        again,
        first_again,
        nested,
        nested_reply,
    ];
    let heads = |nodes: &[i64]| -> Vec<i64> { nodes.iter().map(|n| chat_of_message[n]).collect() };
    assert_eq!(heads(&of_first), [first; 8]);
    assert_eq!(heads(&[second_reply, cut_reply]), [second, cut]);

    let agent = agents(&mut c, reply).await.remove(0).id;
    let [task, run] = chat_of(&mut c, agent).await;
    for unseen in [beside, gone, gone_reply, task.id, run.id, 9999] {
        let why = refused(&mut c, unseen).await;
        assert_eq!(why, wire_code(ErrorCode::NotFound), "{unseen}");
    }
}

#[tokio::test]
async fn reading_a_closed_chat_leaves_it_closed() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, chat) = c.setup(&env.proj()).await;
    c.turn(chat, "one").await;
    c.parked().await;
    let close = json!({"node_id": chat, "off_canvas": true});
    c.call("chat.canvas", close).await;
    let before = listed(&mut c, pid).await;
    assert_eq!(before[0]["content"]["off_canvas"], true);
    c.events.clear();

    assert_eq!(chat_at(&mut c, chat).await["nodes"], json!(before));

    assert_eq!(listed(&mut c, pid).await, before);
    assert!(c.events.is_empty(), "{:?}", c.events);
}

#[tokio::test]
async fn a_running_reply_has_its_text_so_far() {
    let lines = [
        init_line(),
        text_start_line(),
        delta_line("partial"),
        ask_line("r1"),
    ];
    let env = Env::synthetic(&lines).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.start(root, "go").await.unwrap();
    c.control_request().await;
    let reply = &chat_at(&mut c, root).await["nodes"][1];
    assert_eq!(reply["status"], "streaming");
    assert_eq!(reply["content"]["text"], "partial");
}
