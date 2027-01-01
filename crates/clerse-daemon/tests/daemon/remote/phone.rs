use super::*;
use clerse_protocol::{EndReason, Node, NodeStatus, PermissionOutcome, Role};

const SESSION: &str = "00000000-0000-4000-8000-000000000002";
const FIRST: &str = "00000000-0000-4000-8000-000000000009";
const SECOND: &str = "00000000-0000-4000-8000-000000000018";
const NOT_READ: &str = "Message from your phone (Clerse could not read its text)";

fn recorded() -> Vec<Value> {
    let lines = include_str!("phone.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap());
    lines.collect()
}

fn from_the_phone() -> Vec<Value> {
    let lines = recorded();
    let is_first = |line: &Value| line["type"] == "command_lifecycle";
    let from = lines.iter().position(is_first).unwrap();
    let to = lines.iter().rposition(is_first).unwrap();
    lines[from..=to].to_vec()
}

fn then(phone: &[Value]) -> Value {
    let mut answers = works();
    let on = answers["on"].as_array_mut().unwrap();
    on.extend(phone.iter().cloned());
    answers
}

fn typed(id: &str, content: impl Into<Value>) -> Value {
    json!({"type": "user", "uuid": id, "entrypoint": "clerse", "origin": {"kind": "human"},
        "message": {"role": "user", "content": content.into()}})
}

fn said_from(lines: &[Value]) -> Vec<Value> {
    let is_said = |line: &&Value| line["type"] == "assistant" || line["type"] == "user";
    let mut rows: Vec<_> = lines.iter().filter(is_said).cloned().collect();
    rows.iter_mut()
        .for_each(|row| row["entrypoint"] = "clerse".into());
    rows
}

fn command(id: &str, state: &str) -> Value {
    json!({"type": "command_lifecycle", "command_uuid": id, "state": state,
        "session_id": SESSION})
}

fn line(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

fn begins(id: &str) -> Vec<Value> {
    vec![
        command(id, "queued"),
        command(id, "started"),
        line(init_line()),
    ]
}

fn answered(id: &str, text: &str) -> Vec<Value> {
    let mut lines = begins(id);
    lines.extend([assistant_text_line(text), result_line(text)].map(line));
    lines.push(command(id, "completed"));
    lines
}

impl Chat {
    fn has_file(&self, rows: &[Value]) {
        let rows = rows
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>();
        let projects = self.env.dir.path().join("transcripts");
        crate::sessions::write_session(&projects, &self.env.proj(), SESSION, &rows);
    }

    async fn begun(answers: &Value, rows: &[Value]) -> Self {
        let mut chat = Self::new(answers).await;
        chat.has_file(rows);
        chat.c.turn(chat.root, "hi").await;
        chat.switched(true).await;
        chat
    }

    async fn new_reply(&mut self) -> i64 {
        let created = |e: &Event| match e {
            Event::NodeCreated { node } if node.role == Role::Assistant => Some(node.id),
            _ => None,
        };
        let event = self.c.wait_event(|e| created(e).is_some()).await;
        created(&event).unwrap()
    }

    async fn line(&mut self) -> Vec<Node> {
        let nodes = self.c.nodes(self.project).await;
        nodes.into_iter().skip(2).collect()
    }

    fn said_to_asks(&self) -> Vec<Value> {
        let log = self.env.log();
        let lines = log.lines().filter_map(|l| l.strip_prefix("stdin "));
        let lines = lines.map(|l| serde_json::from_str::<Value>(l).unwrap());
        lines
            .filter(|v| v["type"] == "control_response")
            .map(|v| v["response"].clone())
            .collect()
    }

    fn interrupts(&self) -> usize {
        self.env.log().matches(r#""subtype":"interrupt""#).count()
    }
}

fn said(nodes: &[Node]) -> Vec<(Role, &str)> {
    let said = nodes.iter().map(|n| (n.role, n.content.text.as_str()));
    said.collect()
}

#[tokio::test]
async fn the_recorded_messages_from_the_phone_stand_in_the_chat_once_each() {
    let lines = recorded();
    let of = |id: &str| lines.iter().position(|line| line["command_uuid"] == id);
    let (first, second) = (of(FIRST).unwrap(), of(SECOND).unwrap());
    let mut rows = vec![typed(FIRST, "Hi")];
    rows.extend(said_from(&lines[first..second]));
    rows.push(typed(SECOND, "Make hello.txt"));
    rows.extend(said_from(&from_the_phone()[second - first..]));
    for at in 1..rows.len() {
        rows[at]["parentUuid"] = rows[at - 1]["uuid"].clone();
    }
    let mut chat = Chat::begun(&then(&from_the_phone()), &rows).await;
    for _ in 0..2 {
        let reply = chat.new_reply().await;
        chat.c.finished(reply).await;
    }
    for restarted in [false, true] {
        if restarted {
            chat.env.restart().await;
            chat.c = chat.env.client().await;
            let project = json!({"project_id": chat.project});
            chat.c.call("events.subscribe", project).await;
        }
        let line = chat.line().await;
        let [first, hi, second, ran] = &line[..] else {
            panic!("{:?}", said(&line));
        };
        assert_eq!(first.content.text, "Hi");
        assert!(hi.content.text.starts_with("Hi! What can I help"));
        assert_eq!(second.content.text, "Make hello.txt");
        assert!(ran.content.text.starts_with("I ran `touch hello.txt`"));
        for (above, node) in line.iter().zip(&line[1..]) {
            assert_eq!(node.parent_id, Some(above.id));
        }
        assert!(line.iter().all(|n| n.status == NodeStatus::Done));
        assert!(line.iter().all(|n| !n.content.woken));
    }
    assert_eq!(chat.interrupts(), 0);

    let last = chat.line().await[3].id;
    chat.c.turn(last, "go on").await;
    let resumed = format!("--resume {SESSION}");
    assert!(chat.env.log().contains(&resumed), "{}", chat.env.log());
    assert_eq!(chat.line().await.len(), 6, "nothing is read a second time");
}

#[tokio::test]
async fn an_unasked_turn_in_a_connected_chat_is_ended() {
    let lines = [init_line(), assistant_text_line("mine"), result_line("")].map(line);
    let mut chat = Chat::begun(&then(&lines), &[]).await;
    until("the turn is ended", || chat.interrupts() == 1).await;
    assert_eq!(said(&chat.line().await), [] as [(Role, &str); 0]);
}

#[tokio::test]
async fn an_answer_shows_also_when_the_words_or_the_picture_are_not_in_the_file() {
    let picture =
        json!([{"type": "text", "text": "See"}, {"type": "image", "source": {"type": "url"}}]);
    let whole = json!([{"type": "image", "source": {
        "type": "base64", "media_type": "image/png", "data": "aGk="}}]);
    for (rows, text, pictures) in [
        (vec![], NOT_READ, 0),
        (vec![typed(FIRST, picture)], "See\n\n[image]", 0),
        (vec![typed(FIRST, whole)], "", 1),
    ] {
        let mut chat = Chat::begun(&then(&answered(FIRST, "Here")), &rows).await;
        let reply = chat.new_reply().await;
        chat.c.finished(reply).await;
        let line = chat.line().await;
        assert_eq!(said(&line), [(Role::User, text), (Role::Assistant, "Here")]);
        assert_eq!(line[0].content.attachments.len(), pictures);
    }
}

#[tokio::test]
async fn a_message_of_another_program_is_ended_and_does_not_show() {
    let mut row = typed(FIRST, "Do this");
    row["origin"] = json!({"kind": "peer"});
    let mut chat = Chat::begun(&then(&begins(FIRST)), &[row]).await;
    until("the turn is ended", || chat.interrupts() == 1).await;
    assert_eq!(said(&chat.line().await), [] as [(Role, &str); 0]);
}

#[tokio::test]
async fn stop_ends_an_answer_to_the_phone_and_the_chat_goes_on() {
    let mut lines = begins(FIRST);
    lines.push(line(assistant_text_line("1, 2")));
    let mut answers = then(&lines);
    answers["interrupt"] = json!([{"type": "result", "subtype": "error_during_execution",
        "is_error": true, "terminal_reason": "aborted_streaming", "session_id": SESSION}]);
    let mut chat = Chat::begun(&answers, &[typed(FIRST, "Count to 1000")]).await;
    let reply = chat.new_reply().await;
    chat.c.call("turn.cancel", json!({"node_id": reply})).await;
    chat.c.finished(reply).await;
    let line = chat.line().await;
    assert_eq!(line[0].content.text, "Count to 1000");
    assert_eq!(line[1].content.end, Some(EndReason::Cancelled));
    chat.c.turn(reply, "go on").await;
    assert_eq!((spawns(&chat.env), chat.interrupts()), (1, 1));
}

#[tokio::test]
async fn a_message_here_waits_for_the_answer_to_the_phone() {
    let mut chat = Chat::begun(&then(&begins(FIRST)), &[typed(FIRST, "Hi")]).await;
    let reply = chat.new_reply().await;
    let send = json!({"node_id": reply, "prompt": "and here", "goes_on": true});
    let refused = chat.c.try_ask("turn.send", send).await.unwrap_err();
    assert_eq!(refused.0, "busy", "{refused:?}");
    let wipe = json!({"node_id": chat.root});
    let refused = chat.c.try_ask("chat.wipe", wipe).await.unwrap_err();
    assert_eq!(refused.0, "busy", "{refused:?}");
}

#[tokio::test]
async fn a_chat_is_neither_wiped_nor_cleared_while_a_message_from_the_phone_is_taken() {
    let mut taken = begins(FIRST)[..2].to_vec();
    taken.push(bridge("reconnecting"));
    let mut chat = Chat::begun(&then(&taken), &[typed(FIRST, "Hi")]).await;
    chat.hears("lost").await;
    let node = json!({"node_id": chat.root});
    for method in ["chat.wipe", "chat.clear"] {
        let refused = chat.c.try_ask(method, node.clone()).await.unwrap_err();
        assert_eq!(refused.0, "busy", "{method}: {refused:?}");
    }
    assert_eq!(chat.asked(), [json!(true)], "it stays on");
}

#[tokio::test]
async fn a_message_of_ours_has_an_id_only_while_the_phone_can_write_too() {
    let (mut chat, reply) = Chat::connected().await;
    chat.c.turn(reply, "with an id").await;
    let log = chat.env.log();
    let sent = |text: &str| {
        let lines = log.lines().filter_map(|l| l.strip_prefix("stdin "));
        let lines = lines.map(|l| serde_json::from_str::<Value>(l).unwrap());
        let mut lines = lines.filter(|v| v["type"] == "user");
        lines.find(|v| v["message"]["content"] == text).unwrap()
    };
    assert_eq!(sent("hi")["uuid"], Value::Null);
    let id = sent("with an id")["uuid"].as_str().unwrap().to_owned();
    let parts: Vec<_> = id.split('-').map(str::len).collect();
    assert_eq!(parts, [8, 4, 4, 4, 12], "{id}");
}

#[tokio::test]
async fn two_connected_chats_keep_their_messages_apart() {
    let mut chat = Chat::new(&then(&answered(FIRST, "To one"))).await;
    chat.has_file(&[typed(FIRST, "One"), typed(SECOND, "Two")]);
    let one = chat.root;
    let project = json!({"project_id": chat.project});
    let two = chat.c.call("branch.create", project).await["id"].as_i64();
    let two = two.unwrap();
    for (root, id, answer) in [(one, FIRST, "To one"), (two, SECOND, "To two")] {
        chat.answers(&then(&answered(id, answer)));
        chat.root = root;
        chat.c.turn(root, "hi").await;
        chat.switched(true).await;
        let reply = chat.new_reply().await;
        chat.c.finished(reply).await;
    }
    let nodes = chat.c.nodes(chat.project).await;
    let line = |answer: &str| {
        let mut texts = vec![];
        let mut at = nodes.iter().find(|n| n.content.text == answer);
        while let Some(node) = at {
            texts.push(node.content.text.as_str());
            at = nodes.iter().find(|n| Some(n.id) == node.parent_id);
        }
        texts
    };
    assert_eq!(line("To one")[..3], ["To one", "One", "ok"]);
    assert_eq!(line("To two")[..3], ["To two", "Two", "ok"]);
}

#[tokio::test]
async fn a_message_that_a_dying_process_leaves_is_told_and_brings_nothing_back() {
    let dies = [command(FIRST, "queued"), json!({"exit": "gone"})];
    let mut chat = Chat::begun(&then(&dies), &[typed(FIRST, "secret words")]).await;
    let is_told = |e: &Event| match serde_json::to_string(e) {
        Ok(text) => text.contains("A message from your phone got no answer"),
        Err(_) => false,
    };
    chat.c.wait_event(is_told).await;
    assert_eq!(said(&chat.line().await), [] as [(Role, &str); 0]);
    assert_eq!(spawns(&chat.env), 1);
}

#[tokio::test]
async fn a_permission_answered_on_the_phone_goes_and_says_so_and_makes_no_rule() {
    let rows = [typed(FIRST, "Hi"), typed(SECOND, "Make hello.txt")];
    let mut chat = Chat::begun(&then(&from_the_phone()), &rows).await;
    let ask = chat.c.control_request().await;
    let resolved = |e: &Event| matches!(e, Event::PermissionResolved { .. });
    let event = serde_json::to_value(chat.c.wait_event(resolved).await).unwrap();
    assert_eq!(event["request_id"], ask.request_id);
    assert_eq!(event["allowed"], false);
    assert_eq!(event["reason"], "answered on your phone");
    assert_eq!(event["outcome"], "unknown");
    chat.c.finished(ask.node_id).await;

    let nodes = chat.c.nodes(chat.project).await;
    assert_eq!(perm_of(&nodes).outcome, PermissionOutcome::Unknown);
    let late = json!({"request_id": ask.request_id, "decision": "allow_always"});
    let late = chat.c.try_ask("permission.respond", late).await;
    assert_eq!(late.unwrap_err().0, "not_found");
    assert_eq!(
        chat.c.call("inbox.list", json!({})).await["pending"],
        json!([])
    );
    assert_eq!(chat.c.call("allow_rule.list", json!({})).await, json!([]));
    assert_eq!(chat.said_to_asks(), [] as [Value; 0]);
}

impl Chat {
    async fn connected_then(later: &[String]) -> (Self, i64) {
        let first = [init_line(), assistant_text_line("ok"), result_line("ok")];
        let mut chat = Self::with(&first, later, &works()).await;
        let reply = chat.c.turn(chat.root, "hi").await;
        chat.switched(true).await;
        chat.hears("connected").await;
        (chat, reply)
    }
}

#[tokio::test]
async fn a_permission_answered_here_is_answered_once_in_a_connected_chat() {
    let lines = recorded();
    let ours = lines.iter().rposition(|line| line["subtype"] == "init");
    let over = lines.iter().rposition(|line| line["type"] == "result");
    let lines = &lines[ours.unwrap()..=over.unwrap()];
    let later: Vec<_> = lines.iter().map(Value::to_string).collect();
    let (mut chat, reply) = Chat::connected_then(&later).await;
    chat.c.start(reply, "Make hello2.txt").await.unwrap();
    let ask = chat.c.control_request().await;
    let allow = json!({"request_id": ask.request_id, "decision": "allow"});
    chat.c.call("permission.respond", allow).await;
    assert_eq!(chat.c.resolved().await, (true, "allowed".into()));
    chat.c.finished(ask.node_id).await;

    let nodes = chat.c.nodes(chat.project).await;
    assert_eq!(perm_of(&nodes).outcome, PermissionOutcome::Allowed);
    let said = chat.said_to_asks();
    let [said] = &said[..] else {
        panic!("one line: {said:?}");
    };
    assert_eq!(said["request_id"], "00000000-0000-4000-8000-000000000039");
    assert_eq!(said["response"]["behavior"], "allow");
    assert_eq!(chat.c.call("allow_rule.list", json!({})).await, json!([]));
}

#[tokio::test]
async fn a_stop_in_a_connected_chat_is_no_answer_from_the_phone() {
    let mut ask = line(ask_line("q"));
    ask["request"]["tool_use_id"] = "t1".into();
    let later = [init_line(), tool_use_line("t1"), ask.to_string()];
    let (mut chat, reply) = Chat::connected_then(&later).await;
    chat.c.start(reply, "go on").await.unwrap();
    let ask = chat.c.control_request().await;
    let stop = json!({"node_id": ask.node_id});
    chat.c.call("turn.cancel", stop).await;
    assert_eq!(chat.c.resolved().await, (false, "turn cancelled".into()));
    chat.c.finished(ask.node_id).await;
    let nodes = chat.c.nodes(chat.project).await;
    assert_eq!(perm_of(&nodes).outcome, PermissionOutcome::Cancelled);
}
