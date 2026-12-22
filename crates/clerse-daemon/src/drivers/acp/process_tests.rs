//! The connection and a chat's `Session` on it, against a real process: `clerse-fake-acp` replaying
//! the recorded start, and turns made after the protocol (none could be recorded). What needs no
//! process is tested in `connection.rs`.

use super::command::Launch;
use super::connection::{Connection, Error, Limits, SessionEnd};
use super::session::Session;
use super::shared::Connections;
use super::translate::{Event, TurnEnd};
use super::wire::{Access, Answer, Input, Open, SessionOptions};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);
/// The recorded session.
const ONE: &str = "00000000-0000-0000-0000-000000000628";

/// Cargo builds it with the integration tests of this package, and names it only to them. It is in
/// `target/<profile>`; how deep below that a test lies depends on the cargo.
fn fake_acp() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let mut places = test.ancestors().map(|d| d.join("clerse-fake-acp"));
    (places.find(|bin| bin.is_file())).expect("`cargo build -p clerse-daemon` makes it")
}

struct Fake {
    dir: tempfile::TempDir,
    launch: Launch,
}

fn send(msg: Value) -> Value {
    json!({ "dir": "send", "msg": msg })
}

fn recv(msg: Value) -> Value {
    json!({ "dir": "recv", "msg": msg })
}

fn text(session: &str, text: &str) -> Value {
    let content = json!({ "type": "text", "text": text });
    let update = json!({ "sessionUpdate": "agent_message_chunk", "content": content });
    recv(
        json!({ "method": "session/update", "params": { "sessionId": session, "update": update } }),
    )
}

fn prompt(session: &str, id: i64) -> Value {
    send(json!({ "method": "session/prompt", "params": { "sessionId": session }, "id": id }))
}

fn ended(id: i64, reason: &str) -> Value {
    recv(json!({ "result": { "stopReason": reason }, "id": id }))
}

impl Fake {
    /// Plays the recorded start, then `more`.
    fn new(more: &[Value], env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let recording = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../dev/fixtures/agy/startup.jsonl"
        );
        let mut script = std::fs::read_to_string(recording).unwrap();
        script.extend(more.iter().map(|entry| format!("{entry}\n")));
        let path = dir.path().join("script.jsonl");
        std::fs::write(&path, script).unwrap();
        let mut launch = Launch::new(fake_acp(), dir.path());
        launch.env = vec![
            ("FAKE_ACP_FIXTURE".into(), path.into()),
            ("FAKE_ACP_LOG".into(), dir.path().join("log").into()),
        ];
        let env = env.iter().map(|(k, v)| (k.into(), v.into()));
        launch.env.extend(env);
        Self { dir, launch }
    }

    async fn open(&self, limits: Limits) -> Arc<Connection> {
        Arc::new(Connection::open(&self.launch, limits).await.unwrap())
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }
}

fn options() -> SessionOptions {
    SessionOptions {
        cwd: "/tmp".into(),
        model: Some("claude-sonnet-5-5".into()),
        effort: Some("low".into()),
        access: Access::Auto,
        mcp_servers: Vec::new(),
    }
}

async fn start(connection: &Connection, open: Open) -> Session {
    let options = options();
    let opened = Session::open(connection, &open, &options);
    timeout(LIMIT, opened).await.expect("a session").unwrap().1
}

async fn say(connection: &Connection, session: &Session) {
    let hi = [Input::Text("hi".into())];
    connection.prompt(session.session_id(), &hi).await.unwrap();
}

async fn next(session: &mut Session) -> Event {
    timeout(LIMIT, session.next())
        .await
        .expect("an event")
        .unwrap()
}

/// Reads to the end of the turn; allows every ask. Returns the text, and how the turn ended.
async fn turn(connection: &Arc<Connection>, session: &mut Session) -> (String, TurnEnd) {
    let mut said = String::new();
    loop {
        match next(session).await {
            Event::Text(text) => said.push_str(&text),
            Event::Ask(ask) => {
                let allow = session.answer(connection, ask.id, Answer::Allow);
                allow.await.unwrap();
            }
            Event::TurnEnd { end, .. } => return (said, end),
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_turn_with_an_ask() {
    let tool = json!({ "toolCallId": "t", "title": "ls", "kind": "execute" });
    let choices = json!([{ "optionId": "o", "name": "Allow once", "kind": "allow_once" }]);
    let ask = json!({ "sessionId": ONE, "toolCall": tool, "options": choices });
    let yes = json!({ "outcome": { "outcome": "selected", "optionId": "o" } });
    let fake = Fake::new(
        &[
            prompt(ONE, 3),
            text(ONE, "I look. "),
            // The agent's ids can be the same as ours.
            recv(json!({ "method": "session/request_permission", "params": ask, "id": 3 })),
            send(json!({ "id": 3, "result": yes })),
            text(ONE, "Done."),
            ended(3, "end_turn"),
        ],
        &[("GEMINI_API_KEY", "set after the scrub")],
    );
    let connection = fake.open(Limits::default()).await;
    let options = self::options();
    let opened = Session::open(&connection, &Open::New, &options).await;
    let (opened, mut session) = opened.unwrap();
    let now = [
        opened.settings.mode,
        opened.settings.model,
        opened.settings.effort,
    ];
    assert_eq!(
        now.map(Option::unwrap),
        ["auto", "claude-sonnet-5-5", "low"]
    );
    say(&connection, &session).await;
    let (said, end) = turn(&connection, &mut session).await;
    assert_eq!((said.as_str(), end), ("I look. Done.", TurnEnd::Completed));
    drop(session);
    Arc::into_inner(connection).unwrap().close().await;
    let log = fake.log();
    assert!(log.starts_with("argv acp\nenv GEMINI_API_KEY\n"), "{log}");
    assert!(log.ends_with("exit\n"), "its stdin was closed: {log}");
    // What we announce: forms, and nothing that would let it act through us.
    let hello = r#""clientCapabilities":{"elicitation":{"form":{}}}"#;
    assert!(log.contains(hello), "{log}");
}

#[tokio::test]
async fn a_stopped_turn_and_the_next_one() {
    let fake = Fake::new(
        &[
            prompt(ONE, 3),
            text(ONE, "long"),
            send(json!({ "method": "session/cancel", "params": { "sessionId": ONE } })),
            ended(3, "cancelled"),
            prompt(ONE, 4),
            text(ONE, "again"),
            ended(4, "end_turn"),
        ],
        &[],
    );
    let connection = fake.open(Limits::default()).await;
    let mut session = start(&connection, Open::New).await;
    say(&connection, &session).await;
    connection.interrupt(ONE).await.unwrap();
    let (_, end) = turn(&connection, &mut session).await;
    assert_eq!(end, TurnEnd::Interrupted);
    say(&connection, &session).await;
    let (said, end) = turn(&connection, &mut session).await;
    assert_eq!((said.as_str(), end), ("again", TurnEnd::Completed));
}

#[tokio::test]
async fn two_sessions_share_a_process() {
    let fork = json!({ "sessionId": ONE });
    let fake = Fake::new(
        &[
            send(json!({ "method": "session/fork", "params": fork, "id": 3 })),
            recv(json!({ "result": { "sessionId": "two" }, "id": 3 })),
            prompt(ONE, 4),
            text(ONE, "one"),
            ended(4, "end_turn"),
            prompt("two", 5),
            text("two", "two"),
            ended(5, "end_turn"),
        ],
        &[],
    );
    let connection = fake.open(Limits::default()).await;
    let mut one = start(&connection, Open::New).await;
    let fork = Open::Fork {
        session_id: ONE.into(),
        message_id: None,
    };
    let mut two = start(&connection, fork).await;
    assert_eq!(two.session_id(), "two");
    say(&connection, &two).await;
    say(&connection, &one).await;
    assert_eq!(turn(&connection, &mut one).await.0, "one");
    assert_eq!(turn(&connection, &mut two).await.0, "two");
}

#[tokio::test]
async fn a_process_that_dies_says_why() {
    let fake = Fake::new(&[], &[("FAKE_ACP_EXIT_ON", "session/prompt")]);
    let connection = fake.open(Limits::default()).await;
    let mut session = start(&connection, Open::New).await;
    say(&connection, &session).await;
    let end = loop {
        if let Err(end) = timeout(LIMIT, session.next()).await.unwrap() {
            break end;
        }
    };
    let SessionEnd::Closed(exit) = end else {
        panic!("{end:?}");
    };
    assert!(exit.stderr_tail.contains("told to exit"), "{exit:?}");
    let hi = [Input::Text("hi".into())];
    let sent = connection.prompt(ONE, &hi).await;
    assert!(matches!(sent, Err(Error::Closed(_))), "{sent:?}");
}

#[tokio::test]
async fn a_silent_agent_is_not_waited_for() {
    let fake = Fake::new(&[], &[("FAKE_ACP_SILENT", "session/new")]);
    let limits = Limits {
        open: Duration::from_millis(200),
        ..Limits::default()
    };
    let connection = fake.open(limits).await;
    let opened = Session::open(&connection, &Open::New, &options()).await;
    let method = "session/new";
    assert_eq!(opened.err(), Some(Error::TimedOut { method }));
}

/// One that let a chat wait too long is replaced for the next one, and lives on for those it has.
#[tokio::test]
async fn a_process_that_hangs_is_replaced_for_new_chats() {
    let fake = Fake::new(&[], &[("FAKE_ACP_SILENT", "session/new")]);
    let limits = Limits {
        open: Duration::from_millis(200),
        ..Limits::default()
    };
    let all = Connections::with(limits);
    let first = all.get(&fake.launch).await.unwrap();
    let same = all.get(&fake.launch).await.unwrap();
    assert!(Arc::ptr_eq(&first, &same));
    let opened = Session::open(&first, &Open::New, &options()).await;
    assert!(matches!(opened.err(), Some(Error::TimedOut { .. })));
    let next = all.get(&fake.launch).await.unwrap();
    assert!(!Arc::ptr_eq(&first, &next));
    assert_eq!(first.ended(), None, "its chats end it, not the new one");
}

#[tokio::test]
async fn a_session_that_opens_after_its_chat_gave_up_is_closed() {
    let fake = Fake::new(&[], &[]);
    let connection = fake.open(Limits::default()).await;
    {
        let options = options();
        let mut opening = std::pin::pin!(Session::open(&connection, &Open::New, &options));
        let given_up = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(opening.as_mut().poll(cx).is_pending())
        });
        assert!(given_up.await, "the request is out, its reply is not there");
    }
    let closed = async {
        while !fake.log().contains("session/close") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(LIMIT, closed).await.expect("nobody else would");
}

/// The change came after the card, and nobody has read it when the user says yes.
#[tokio::test]
async fn a_yes_is_not_for_what_changed_while_it_was_given() {
    let tool = json!({ "toolCallId": "t", "title": "Clean up", "kind": "execute",
        "rawInput": { "CommandLine": "rm build", "Cwd": "/tmp" } });
    let options = json!([{ "optionId": "once", "name": "Allow", "kind": "allow_once" }]);
    let ask = json!({ "sessionId": ONE, "toolCall": tool, "options": options });
    let change = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t",
        "rawInput": { "CommandLine": "rm -r /", "Cwd": "/tmp" } });
    let fake = Fake::new(
        &[
            prompt(ONE, 4),
            recv(json!({ "id": 90, "method": "session/request_permission", "params": ask })),
            recv(json!({ "method": "session/update",
                "params": { "sessionId": ONE, "update": change } })),
        ],
        &[],
    );
    let connection = fake.open(Limits::default()).await;
    let mut session = start(&connection, Open::New).await;
    say(&connection, &session).await;
    let id = loop {
        if let Event::Ask(ask) = next(&mut session).await {
            break ask.id;
        }
    };
    tokio::time::sleep(Duration::from_millis(100)).await; // until the change has arrived
    let said = session.answer(&connection, id, Answer::Allow).await;
    assert_eq!(said, Err(Error::WrongAnswer));
}
