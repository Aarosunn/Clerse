use crate::harness::*;
use crate::messages::{from_another_chat, heard, inbox, sent_as};
use crate::spawned::{HOLD, Mcp, calls, chat, until};
use clerse_protocol::{
    ChatInbox, ChatOpening, OpeningOutcome, PermissionMode, PermissionRequest, Writer,
};
use serde_json::{Value, json};

pub(crate) const TO: i64 = 2;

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

pub(crate) struct Asked {
    pub(crate) env: Env,
    pub(crate) c: Client,
    pub(crate) card: Vec<String>,
    pub(crate) opens: Option<ChatOpening>,
    request: String,
    call: (&'static str, Value),
    process: usize,
}

impl Asked {
    pub(crate) async fn new(
        tool: &'static str,
        input: Value,
        in_the_first_reply: bool,
        before_the_call: impl AsyncFnOnce(&Env, &mut Client),
    ) -> Asked {
        let (env, mut c, mut from) = two_chats(&[init_line(), result_line("done")]).await;
        if !in_the_first_reply {
            from = c.turn(from, "first").await;
        }
        let lines = [
            init_line(),
            ask_line("before"),
            call_of(tool, "t1", &input),
            asks_of(tool, "t1", &input),
        ];
        std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
        let with = json!({"node_id": from, "prompt": "go", "model": "opus"});
        c.call("turn.send", with).await;
        let before = c.control_request().await;
        before_the_call(&env, &mut c).await;
        allow(&mut c, &before.request_id).await;
        let PermissionRequest {
            details,
            opens,
            request_id,
            ..
        } = c.control_request().await;
        Asked {
            env,
            c,
            card: details,
            opens,
            request: request_id,
            call: (tool, input),
            process: usize::from(!in_the_first_reply),
        }
    }

    pub(crate) async fn yes(&mut self) -> Result<Value, String> {
        allow(&mut self.c, &self.request).await;
        let mut mcp = Mcp::start(&self.env.argv(self.process)).await;
        let (tool, input) = &self.call;
        mcp.call(tool, input.clone()).await
    }
}

async fn allow(c: &mut Client, request: &str) {
    let yes = json!({"request_id": request, "decision": "allow"});
    c.call("permission.respond", yes).await;
}

fn words(to: i64, text: &str) -> Value {
    json!({"to": to, "text": text})
}

pub(crate) async fn two_chats(lines: &[String]) -> (Env, Client, i64) {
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

const UNCHANGED: &str = "";
const TOO_MANY_IN_A_ROW: &str =
    "INSERT OR REPLACE INTO inboxes (window_head, in_row) VALUES (1, 10)";
const OF_ANOTHER_CHAT: &str = r#"UPDATE nodes SET content_json =
    json_set(content_json, '$.written_by', json('{"writer": "chat"}')) WHERE role = 'user'"#;
const OF_A_NEWER_CLERSE: &str = "UPDATE accounts SET driver = 'later'";
const UNREADABLE: &str = "UPDATE accounts SET name = x'00'";

const AS_BEFORE: &str = "PRAGMA foreign_keys = OFF;
    DELETE FROM settings WHERE key LIKE 'agents_may_%';
    DELETE FROM messages;
    DELETE FROM inboxes;
    UPDATE accounts SET name = 'Claude', driver = 'claude';
    UPDATE nodes SET deleted_at = NULL, agent_id = NULL,
        content_json = json_remove(content_json, '$.written_by');";

fn switched_off(action: &str) -> String {
    format!("INSERT INTO settings VALUES ('global', 'agents_may_{action}', 'false')")
}

#[tokio::test]
async fn the_card_gives_the_reason_of_the_call() {
    let long = "x".repeat(20_001);
    let text = |text: &str| json!({"text": text});
    let to_nobody = json!({"text": "t", "folder": "/not/there"});
    let is_full = "INSERT INTO inboxes (window_head, paused) VALUES (2, 'stopped');
        WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20)
        INSERT INTO messages (window_head, writer, from_chat, text, created_at, changed_at)
        SELECT 2, 'chat', 99, 'waits', 1, 1 FROM n";
    let takes_none = "INSERT INTO inboxes (window_head, receives) VALUES (2, 0)";
    let is_deleted = "UPDATE nodes SET deleted_at = 1 WHERE id = 2";
    let is_an_agents = "PRAGMA foreign_keys = OFF; UPDATE nodes SET agent_id = 7 WHERE id = 2";
    let [write_off, open_off, branch_off] = ["write", "open", "branch"].map(switched_off);

    let (send, open, branch) = ("send_message", "open_chat", "branch_chat");
    let ours = "only in a reply to the user's own words";
    let cases = [
        (send, words(TO, "t"), &*write_off, "switched this off"),
        (
            send,
            json!({"to": "2", "text": "t"}),
            UNCHANGED,
            "the number of a chat",
        ),
        (send, words(TO, " "), UNCHANGED, "is empty"),
        (send, words(TO, &long), UNCHANGED, "20000 characters"),
        (
            send,
            words(TO, "t"),
            TOO_MANY_IN_A_ROW,
            "10 messages in a row",
        ),
        (send, words(99, "t"), UNCHANGED, "no chat 99"),
        (send, words(TO, "t"), is_deleted, "in a deleted branch"),
        (send, words(TO, "t"), is_an_agents, "belongs to an agent"),
        (send, words(1, "t"), UNCHANGED, "cannot write to itself"),
        (send, words(TO, "t"), takes_none, "switched it off there"),
        (send, words(TO, "t"), is_full, "20 messages of other chats"),
        (open, text("t"), &open_off, "switched this off"),
        (open, to_nobody, UNCHANGED, "no folder /not/there"),
        (open, text("t"), OF_ANOTHER_CHAT, ours),
        (open, text(" "), UNCHANGED, "is empty"),
        (open, text(&long), UNCHANGED, "20000 characters"),
        (open, text("t"), TOO_MANY_IN_A_ROW, "10 messages in a row"),
        (open, text("t"), OF_A_NEWER_CLERSE, "needs a newer Clerse"),
        (open, text("t"), UNREADABLE, "Invalid column type"),
        (branch, text("t"), &branch_off, "switched this off"),
        (branch, text("t"), OF_ANOTHER_CHAT, ours),
        (branch, text(" "), UNCHANGED, "is empty"),
        (branch, text(&long), UNCHANGED, "20000 characters"),
        (branch, text("t"), TOO_MANY_IN_A_ROW, "10 messages in a row"),
        (branch, text("t"), OF_A_NEWER_CLERSE, "needs a newer Clerse"),
        (branch, text("t"), UNREADABLE, "Invalid column type"),
    ];
    let (env, mut c, from) = two_chats(&[init_line(), result_line("done")]).await;
    let first = c.turn(from, "first").await;
    let mut lines = vec![init_line()];
    for (at, (tool, input, ..)) in cases.iter().enumerate() {
        let id = format!("t{at}");
        let asks = asks_of(tool, &id, input);
        lines.extend([
            ask_line(&format!("before {id}")),
            call_of(tool, &id, input),
            asks,
        ]);
    }
    std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
    let with = json!({"node_id": first, "prompt": "go", "model": "opus"});
    c.call("turn.send", with).await;
    until("the second CLI runs", || spawns(&env) == 2).await;
    let mut mcp = Mcp::start(&env.argv(1)).await;
    for (tool, input, change, says) in cases {
        let before = c.control_request().await;
        env.db().run(change);
        allow(&mut c, &before.request_id).await;
        let asked = c.control_request().await;
        assert_eq!(asked.input, input);
        let text = input["text"].as_str().unwrap().to_owned();
        allow(&mut c, &asked.request_id).await;
        let why = mcp.call(tool, input).await.unwrap_err();
        assert!(why.contains(says), "{tool}: {why}");
        let card = (asked.details, asked.opens.map(|o| (o.text, o.outcome)));
        let refused = match tool {
            "send_message" => (vec![format!("it will not be sent: {why}")], None),
            _ => (vec![], Some((text, OpeningOutcome::Nothing { why }))),
        };
        assert_eq!(card, refused, "{tool}: {says}");
        env.db().run(AS_BEFORE);
    }
}

#[tokio::test]
async fn no_card_has_an_empty_account_name() {
    for tool in ["open_chat", "branch_chat"] {
        let change = async |env: &Env, _: &mut Client| env.db().run(UNREADABLE);
        let asked = Asked::new(tool, json!({"text": "t"}), false, change).await;
        let outcome = asked.opens.unwrap().outcome;
        let OpeningOutcome::Nothing { why } = &outcome else {
            panic!("{tool}: {outcome:?}");
        };
        assert!(why.starts_with("Invalid"), "{tool}: {why}");
    }
}

#[tokio::test]
async fn the_card_says_that_a_message_waits_in_a_paused_chat() {
    let change = async |env: &Env, _: &mut Client| env.db().run(PAUSE);
    let mut asked = Asked::new("send_message", words(TO, "t"), true, change).await;
    let says = "it goes to the chat \u{201c}The plan\u{201d}, which is paused: it waits there until \
                you go on";
    assert_eq!(asked.card, [says]);
    let said = asked.yes().await.unwrap();
    let note = "That chat is paused: your message waits until the user goes on there.";
    assert_eq!(
        (&said["state"], &said["note"]),
        (&json!("waiting"), &json!(note))
    );
}

async fn card_and_note(
    to: i64,
    change: impl AsyncFnOnce(&Env, &mut Client),
) -> (Vec<String>, Value, usize) {
    let mut asked = Asked::new("send_message", words(to, "t"), true, change).await;
    let said = asked.yes().await.unwrap();
    let wait = inbox(&mut asked.c, to).await.waiting.len();
    (asked.card, said["note"].clone(), wait)
}

const PAUSE: &str = "INSERT INTO inboxes (window_head, paused) VALUES (2, 'stopped')";

#[tokio::test]
async fn a_message_to_an_archived_chat_says_that_it_waits_until_the_chat_is_back() {
    let archive = json!({"node_id": TO, "state": "archived", "by": "owner"});
    let card = "it goes to the chat \u{201c}The plan\u{201d}, which is archived, or its folder is: \
                it waits there until you bring it back";
    let note = "That chat or its folder is archived: your message waits until the user brings it \
                back.";
    let waits = (vec![card.to_owned()], json!(note), 1);

    let archived = card_and_note(TO, async |_, c| {
        c.call("chat.update", archive.clone()).await;
    });
    assert_eq!(archived.await, waits, "an archived chat");

    let paused_too = card_and_note(TO, async |env, c| {
        env.db().run(PAUSE);
        c.call("chat.update", archive.clone()).await;
    });
    assert_eq!(paused_too.await, waits, "an archived chat that is paused");

    const IN_THE_FOLDER: i64 = 4;
    let in_an_archived_folder = card_and_note(IN_THE_FOLDER, async |env, c| {
        let folder = env.dir.path().join("another");
        std::fs::create_dir(&folder).unwrap();
        let project = c.call("project.add", json!({"path": folder})).await["id"].clone();
        let chat = c.new_chat(project.as_i64().unwrap()).await;
        assert_eq!(chat, IN_THE_FOLDER);
        let named = json!({"node_id": chat, "title": "The plan", "by": "owner"});
        c.call("chat.update", named).await;
        let archive = json!({"project_id": project, "state": "archived"});
        c.call("project.update", archive).await;
    });
    assert_eq!(in_an_archived_folder.await, waits, "an archived folder");
}

#[tokio::test]
async fn a_message_may_wait_where_the_archive_cannot_be_read() {
    let unreadable = "INSERT INTO projects (id, path, name, created_at) VALUES (9, '/9', x'00', 1);
        UPDATE nodes SET project_id = 9 WHERE id = 2";
    let (card, note, wait) = card_and_note(TO, async |env, _| env.db().run(unreadable)).await;
    let says = "it goes to the chat \u{201c}The plan\u{201d}, and whether that is archived could \
                not be read: it may wait there until you bring it back";
    assert_eq!(card, [says]);
    let says = "Whether that chat is archived could not be read: your message may wait until the \
                user brings it back.";
    assert_eq!((note, wait), (json!(says), 1));
}

#[tokio::test]
async fn a_message_to_a_chat_that_is_free_has_no_note() {
    let mut asked = Asked::new("send_message", words(TO, "t"), true, async |_, _| {}).await;
    let says = "it goes to the chat \u{201c}The plan\u{201d}, whose agent answers it";
    assert_eq!(asked.card, [says]);
    let said = asked.yes().await.unwrap();
    let want = json!({"message": said["message"], "chat": TO, "state": "waiting"});
    assert_eq!(said, want);
}

#[tokio::test]
async fn a_stored_message_is_never_reported_as_failed() {
    let nobody_can_read = "CREATE TRIGGER unreadable AFTER INSERT ON messages BEGIN
        INSERT INTO inboxes (window_head, error) VALUES (NEW.window_head, x'00')
        ON CONFLICT (window_head) DO UPDATE SET error = x'00'; END";
    let change = async |env: &Env, _: &mut Client| env.db().run(nobody_can_read);
    let mut asked = Asked::new("send_message", words(TO, "t"), true, change).await;
    let said = asked.yes().await.unwrap();
    let id: i64 = asked.env.db().value("SELECT id FROM messages", []);
    assert_eq!(said, json!({"message": id, "chat": TO, "state": "waiting"}));
}
