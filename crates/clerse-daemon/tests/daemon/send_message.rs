use crate::harness::*;
use crate::messages::{from_another_chat, heard, inbox, sent_as};
use crate::spawned::{HOLD, Mcp, calls, chat};
use clerse_protocol::{ChatInbox, PermissionMode, Writer};
use serde_json::{Value, json};

const TO: i64 = 2;

pub(crate) fn call_of(tool: &str, id: &str, input: &Value) -> String {
    json!({"type": "assistant", "parent_tool_use_id": null, "message": {
        "model": "claude-haiku-5-5", "content": [{"type": "tool_use", "id": id,
            "name": format!("mcp__clerse__{tool}"), "input": input}]}})
    .to_string()
}

fn call_line(id: &str, input: &Value) -> String {
    call_of("send_message", id, input)
}

pub(crate) fn asks_of(tool: &str, id: &str, input: &Value) -> String {
    json!({"type": "control_request", "request_id": id, "request": {
        "subtype": "can_use_tool", "tool_name": format!("mcp__clerse__{tool}"),
        "tool_use_id": id, "input": input}})
    .to_string()
}

fn words(to: i64, text: &str) -> Value {
    json!({"to": to, "text": text})
}

async fn two_chats(lines: &[String]) -> (Env, Client, i64) {
    let env = chat(lines, HOLD).await;
    let mut c = env.client().await;
    let (project, from) = c.setup(&env.proj()).await;
    let made = c
        .call("branch.create", json!({"project_id": project}))
        .await;
    assert_eq!(made["id"], TO);
    let named = json!({"node_id": TO, "title": "The plan", "by": "owner"});
    c.call("chat.update", named).await;
    (env, c, from)
}

#[tokio::test]
async fn what_an_agent_writes_is_sent_in_the_other_chat_and_runs_in_auto() {
    let asks = words(TO, "is it done?");
    let (env, mut c, from) = two_chats(&[init_line(), call_line("t1", &asks)]).await;
    c.call("chat.set_mode", json!({"node_id": TO, "mode": "bypass"}))
        .await;
    let reply = calls(&mut c, from, "ask the other chat", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let said = mcp.call("send_message", asks.clone()).await.unwrap();
    assert_eq!(
        (&said["chat"], &said["state"]),
        (&json!(TO), &json!("waiting"))
    );
    let counted = |i: &ChatInbox| i.node_id == from && i.in_row == 1;
    heard(&mut c, counted).await;
    let sent = sent_as(&mut c, "is it done?").await;
    assert_eq!(sent.content.permission_mode, Some(PermissionMode::Auto));
    let by = sent.content.written_by.unwrap();
    let expected = (Writer::Chat, Some(from), Some(reply));
    assert_eq!((by.writer, by.chat, by.reply), expected);
    assert_eq!(inbox(&mut c, TO).await.in_row, 1);
}

#[tokio::test]
async fn only_what_the_running_reply_called_is_sent_and_only_where_it_may() {
    let tries = [
        (words(1, "to myself"), "cannot write to itself"),
        (words(99, "to nobody"), "no chat 99"),
        (json!({"to": "2", "text": "a text"}), "the number of a chat"),
        (words(TO, "it is off"), "switched it off there"),
        (words(TO, "one too many"), "2 messages in a row"),
    ];
    let may = [words(TO, "it may"), words(TO, "it may again")];
    let mut lines = vec![init_line()];
    lines.extend(
        may.iter()
            .map(|input| call_line(&input["text"].to_string(), input)),
    );
    lines.extend((tries.iter()).map(|(input, says)| call_line(says, input)));
    let (env, mut c, from) = two_chats(&lines).await;
    setting(&mut c, "agent_messages_in_row", json!(2)).await;
    calls(&mut c, from, "write", tries.len() + may.len()).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let off = json!({"node_id": TO, "on": false});
    c.ask("message.receive", off).await;
    for (input, says) in &tries[..4] {
        let why = mcp.call("send_message", input.clone()).await.unwrap_err();
        assert!(why.contains(says), "{why}");
    }
    assert!(inbox(&mut c, TO).await.waiting.is_empty());
    c.ask("message.receive", json!({"node_id": TO, "on": true}))
        .await;
    for input in may {
        mcp.call("send_message", input).await.unwrap();
    }
    let (input, says) = &tries[4];
    let why = mcp.call("send_message", input.clone()).await.unwrap_err();
    assert!(why.contains(says), "{why}");
}

#[tokio::test]
async fn the_card_names_the_chat_and_a_no_sends_nothing() {
    let asks = words(TO, "secret plan");
    let lines = [
        init_line(),
        call_line("t1", &asks),
        asks_of("send_message", "t1", &asks),
    ];
    let (env, mut c, from) = two_chats(&lines).await;
    c.start(from, "go").await.unwrap();
    let ask = c.control_request().await;
    let says = ask.details.join("; ");
    assert!(says.contains("the chat \u{201c}The plan\u{201d}"), "{says}");
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let no = json!({"request_id": ask.request_id, "decision": "deny"});
    c.call("permission.respond", no).await;
    c.wait_event(|e| matches!(e, clerse_protocol::Event::PermissionResolved { .. }))
        .await;
    c.call("turn.cancel", json!({"node_id": from})).await;
    let sent = mcp.call("send_message", asks).await;
    assert!(sent.is_err(), "{sent:?}");
    assert!(inbox(&mut c, TO).await.waiting.is_empty());
    assert_eq!(inbox(&mut c, from).await.in_row, 0);
}

#[tokio::test]
async fn no_text_and_no_pile_of_them_grows_without_an_end() {
    let long = "x".repeat(20_001);
    let tries = [words(TO, &long[1..]), words(TO, &long), words(TO, "more")];
    let ids = ["fits", "too long", "too many"];
    let mut lines = vec![init_line()];
    lines.extend(
        ids.iter()
            .zip(&tries)
            .map(|(id, input)| call_line(id, input)),
    );
    let (env, mut c, from) = two_chats(&lines).await;
    let put_away = json!({"node_id": TO, "state": "archived", "by": "owner"});
    c.call("chat.update", put_away).await;
    for _ in 0..19 {
        from_another_chat(&env, TO, "waits");
    }
    calls(&mut c, from, "write", tries.len()).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let [fits, too_long, too_many] = tries;
    let why = mcp.call("send_message", too_long).await.unwrap_err();
    assert!(why.contains("20000 characters"), "{why}");
    mcp.call("send_message", fits).await.unwrap();
    let why = mcp.call("send_message", too_many).await.unwrap_err();
    assert!(why.contains("20 messages of other chats"), "{why}");
    assert_eq!(inbox(&mut c, TO).await.waiting.len(), 20);
}
