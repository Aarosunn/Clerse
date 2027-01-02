use super::command::Launch;
use super::connection::{Connection, Error, Limits, SessionEnd};
use super::session::Session;
use super::shared::Connections;
use super::translate::{Event, TurnEnd};
use super::wire::{Access, Answer, Open, SessionOptions};
use crate::App;
use crate::communication::agent_socket::Server;
use crate::control::permissions::{No, Say, Verdict};
use crate::data::store::Store;
use crate::drivers::event::DriverEvent;
use crate::drivers::{Folders, Origin, Prompt, PromptText, Purpose, Session as _, Setup};
use crate::features::accounts::Cli;
use clerse_protocol::{Driver, PermissionMode};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);
const STARTUP: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../dev/fixtures/agy/startup.jsonl"
);
const ONE: &str = "00000000-0000-0000-0000-000000000628";

/// Cargo names it only to the integration tests of this package:
/// https://doc.rust-lang.org/cargo/reference/environment-variables.html#environment-variables-cargo-sets-for-crates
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
    fn new(more: &[Value], env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut script = std::fs::read_to_string(STARTUP).unwrap();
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
        also_in: Vec::new(),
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
    connection
        .prompt(session.session_id(), &["hi"])
        .await
        .unwrap();
}

async fn next(session: &mut Session) -> Event {
    timeout(LIMIT, session.next())
        .await
        .expect("an event")
        .unwrap()
}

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
            recv(json!({ "method": "session/request_permission", "params": ask, "id": 3 })),
            send(json!({ "id": 3, "result": yes })),
            text(ONE, "Done."),
            ended(3, "end_turn"),
        ],
        &[
            ("GEMINI_API_KEY", "set after the scrub"),
            ("AGY_CLI_DISABLE_AUTO_UPDATE", "1"),
            ("AGY_CLI_AUTO_COMPACT_OVERRIDE", "1"),
        ],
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
    let env = "env AGY_CLI_AUTO_COMPACT_OVERRIDE AGY_CLI_DISABLE_AUTO_UPDATE GEMINI_API_KEY";
    assert!(log.starts_with(&format!("argv acp\n{env}\n")), "{log}");
    assert!(log.ends_with("exit\n"), "its stdin was closed: {log}");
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
    let recording = std::fs::read_to_string(STARTUP).unwrap();
    let mut opened = (recording.lines())
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["msg"].take())
        .find(|msg| msg["result"]["sessionId"] == ONE)
        .unwrap();
    opened["result"]["sessionId"] = json!("two");
    opened["id"] = json!(3);
    let fake = Fake::new(
        &[
            send(json!({ "method": "session/new", "params": {}, "id": 3 })),
            recv(opened),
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
    let mut two = start(&connection, Open::New).await;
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
    let sent = connection.prompt(ONE, &["hi"]).await;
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
    tokio::time::sleep(Duration::from_millis(100)).await;
    let said = session.answer(&connection, id, Answer::Allow).await;
    assert_eq!(said, Err(Error::WrongAnswer));
}

fn runs(dir: &Path, script: &str) -> Cli {
    let bin = dir.join("agy");
    std::fs::write(&bin, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    Cli {
        account: 3,
        driver: Driver::Antigravity,
        bin,
        config_dir: None,
    }
}

#[tokio::test]
async fn an_earlier_message_that_failed_is_warned_of_without_the_words_of_agy() {
    let tool = json!({ "toolCallId": "t", "title": "ls", "kind": "execute" });
    let options = json!([{ "optionId": "no", "name": "Reject", "kind": "reject_once" }]);
    let ask = json!({ "sessionId": ONE, "toolCall": tool, "options": options });
    let no = json!({ "outcome": { "outcome": "selected", "optionId": "no" } });
    let failed = json!({ "code": -32603, "message": "Quittenbaum",
        "data": { "details": "Quittenbaum" } });
    let fake = Fake::new(
        &[
            prompt(ONE, 3),
            recv(json!({ "id": 90, "method": "session/request_permission", "params": ask })),
            send(json!({ "id": 90, "result": no })),
            prompt(ONE, 4),
            recv(json!({ "id": 3, "error": failed })),
        ],
        &[],
    );
    let dir = fake.dir.path();
    let app = App::for_test(Store::open(&dir.join("c.db")).unwrap());
    let script = dir.join("script.jsonl");
    let (script, agy) = (script.display(), fake_acp());
    let agy = agy.display();
    let setup = Setup {
        cli: runs(
            dir,
            &format!("FAKE_ACP_FIXTURE='{script}' exec '{agy}' \"$@\""),
        ),
        folders: Folders::unread(dir),
        model: None,
        effort: None,
        purpose: Purpose::Chat {
            mode: PermissionMode::Auto,
        },
        chat_key: String::new(),
        agent_tools: None,
        figures: false,
        own_settings: false,
    };
    let opened = super::AcpSession::open(&app, &setup, &Origin::New).await;
    let mut chat = opened.map_err(|e| format!("{e:?}")).unwrap();
    let hi = Prompt {
        text: PromptText::own("hi"),
        attachments: vec![],
    };
    assert!(chat.send(&hi, &setup).is_ok());
    let warned = async {
        loop {
            match chat.next().await.unwrap() {
                DriverEvent::Ask(ask) => {
                    let no = Say::Deny(No::Because("no".into()));
                    chat.answer(Verdict::for_test(ask.id, no));
                }
                DriverEvent::Warning(text) => return text,
                _ => {}
            }
        }
    };
    let warned = timeout(LIMIT, warned).await.expect("a warning");
    assert_eq!(warned, "Antigravity: an earlier message failed: Other");
}

#[tokio::test]
async fn an_agy_that_ends_is_logged_without_its_last_words() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("c.db")).unwrap());
    let cli = runs(dir.path(), "echo Quittenbaum >&2; exit 1");
    crate::log::take_said();
    super::learn_models(&app, &cli).await;
    let line = "clerse-daemon: the models of Antigravity are not known: Antigravity ended \
        (exit status: 1)";
    assert_eq!(crate::log::take_said(), [line]);
}

#[tokio::test]
async fn a_signed_out_agy_is_logged_with_the_command_that_helps() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("c.db")).unwrap());
    let refusal = r#"{"id":1,"error":{"code":-32000,"message":"Quittenbaum"}}"#;
    let cli = runs(dir.path(), &format!("read line; echo '{refusal}'; cat"));
    crate::log::take_said();
    super::learn_models(&app, &cli).await;
    let run = crate::features::accounts::sign_in_line(&app, &cli);
    let line = format!(
        "clerse-daemon: the models of Antigravity are not known: Antigravity is signed out. Run \
         `{run}` in a terminal and sign in there"
    );
    assert_eq!(crate::log::take_said(), [line]);
}

#[tokio::test]
async fn an_agy_in_another_mode_is_logged_without_the_name_it_gave() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("c.db")).unwrap());
    let agent = json!({ "protocolVersion": 1, "agentInfo": { "version": "1.6.0" },
        "agentCapabilities": {} });
    let mode = json!({ "id": "mode", "category": "mode", "currentValue": "Quittenbaum" });
    let options = json!([mode]);
    let settings = json!({ "sessionId": ONE, "configOptions": options });
    let replies = [agent, settings.clone(), settings.clone(), settings];
    let replies: String = (1..)
        .zip(replies)
        .map(|(id, result)| {
            format!(
                "read line; echo '{}'\n",
                json!({ "id": id, "result": result })
            )
        })
        .collect();
    let cli = runs(dir.path(), &format!("{replies}cat"));
    crate::log::take_said();
    super::learn_models(&app, &cli).await;
    let line = "clerse-daemon: the models of Antigravity are not known: Antigravity runs in \
        another mode than asked";
    assert_eq!(crate::log::take_said(), [line]);
}

fn told_keys(dir: &Path, at: &str, then: &str) -> (Arc<App>, Setup) {
    let can = json!({ "protocolVersion": 1, "agentInfo": { "version": "1.6.0" },
        "agentCapabilities": { "sessionCapabilities": { "fork": {}, "close": {} } } });
    let mode = json!({ "id": "mode", "category": "mode", "currentValue": "auto" });
    let mut app = App::for_test(Store::open(&dir.join("c.db")).unwrap());
    Arc::get_mut(&mut app).unwrap().agent_server = Some(Server {
        program: "clerse-daemon".into(),
        socket: "agents.sock".into(),
    });
    let script = format!(
        r#"while read -r line; do
            id=$(echo "$line" | grep -oE '"id":[0-9]+' | head -n 1)
            method=$(echo "$line" | grep -oE 'initialize|session/[a-z_]+' | head -n 1)
            echo "$method" >>'{0}.all'
            case "$method" in
                initialize) echo "{{$id,\"result\":"'{can}}}'; continue ;;
                session/new | session/fork)
                    key=$(echo "$line" | grep -oE '[0-9a-f]{{64}}')
                    echo "$key" >>'{0}' ;;
            esac
            keys=$(tr '\n' ' ' <'{0}')
            if [ "$method$(grep -c "^$method\$" '{0}.all')" = {at} ]; then {then}; fi
            session=$(grep -c . '{0}')
            echo "{{$id,\"result\":{{\"sessionId\":\"s$session\",\"configOptions\":"'[{mode}]}}}}'
        done"#,
        dir.join("key").display()
    );
    let setup = Setup {
        cli: runs(dir, &script),
        folders: Folders::unread(dir),
        model: Some("m".into()),
        effort: None,
        purpose: Purpose::Chat {
            mode: PermissionMode::Auto,
        },
        chat_key: String::new(),
        agent_tools: Some(vec![]),
        figures: false,
        own_settings: false,
    };
    (app, setup)
}

fn keys_told(dir: &Path) -> Vec<String> {
    let keys = std::fs::read_to_string(dir.join("key")).unwrap();
    let keys: Vec<_> = keys.lines().map(str::to_owned).collect();
    assert!(!keys.is_empty() && keys.iter().all(|key| key.len() == 64));
    keys
}

async fn all_it_tells(chat: &mut super::AcpSession, setup: &Setup) -> String {
    let hi = Prompt {
        text: PromptText::own("hi"),
        attachments: vec![],
    };
    assert!(chat.send(&hi, setup).is_ok());
    let mut told = String::new();
    loop {
        match chat.next().await {
            Ok(event @ DriverEvent::TurnEnd(_)) => return format!("{told}{event:?}"),
            Ok(event) => told += &format!("{event:?}"),
            Err(gone) => return format!("{told}{gone:?}"),
        }
    }
}

#[tokio::test]
async fn an_error_that_quotes_the_key_is_told_without_it() {
    let refuses = r#"echo "{$id,\"error\":{\"code\":-32602,\"message\":\"bad $key\"}}"; continue"#;
    let dies = r#"echo "bad $key" >&2; exit 1"#;
    let copy = Origin::Fork {
        session_id: ONE.into(),
        at: None,
        moves: true,
    };
    let (new, model_for_the_message) = (&Origin::New, "session/set_config_option2");
    for (origin, at, then) in [
        (new, "session/new1", refuses),
        (&copy, "session/fork1", refuses),
        (new, "session/new1", dies),
        (new, model_for_the_message, refuses),
        (new, "session/prompt1", refuses),
        (new, "session/prompt1", dies),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (app, setup) = told_keys(dir.path(), at, then);
        crate::log::take_said();
        let told = async {
            match super::AcpSession::open(&app, &setup, origin).await {
                Ok(mut chat) => all_it_tells(&mut chat, &setup).await,
                Err(why) => format!("{why:?}"),
            }
        };
        let told = timeout(LIMIT, told).await.expect("an error");
        let key = &keys_told(dir.path())[0];
        assert!(told.contains("bad"), "{at}: {told}");
        let said = format!("{told} {:?}", crate::log::take_said());
        assert!(!said.contains(key), "{at}: {said}");
    }
}

#[tokio::test]
async fn a_chat_hears_no_key_in_an_output_nor_that_of_a_closed_chat() {
    let content = json!([{ "type": "content", "content": { "type": "text", "text": "bad KEYS" } }]);
    let failed = json!({ "sessionUpdate": "tool_call", "toolCallId": "t", "title": "clerse",
        "kind": "other", "status": "failed", "content": content, "rawOutput": "bad KEYS" });
    let failed = json!({ "jsonrpc": "2.0", "method": "session/update",
        "params": { "sessionId": "s2", "update": failed } });
    let output = format!(r#"echo '{failed}' | sed "s/KEYS/$keys/g"; continue"#);
    for (then, tells) in [
        (&output[..], "ToolEnd"),
        (r#"echo "bad $keys" >&2; exit 1"#, "Gone"),
        (r#"echo "$key bad$(printf %02014d 0)" >&2; exit 1"#, "Gone"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (app, setup) = told_keys(dir.path(), "session/prompt1", then);
        let told = async {
            let open = || super::AcpSession::open(&app, &setup, &Origin::New);
            let mut closed = open().await.unwrap();
            let mut chat = open().await.unwrap();
            closed.kill();
            drop(closed);
            if tells == "Gone" {
                return all_it_tells(&mut chat, &setup).await;
            }
            let hi = Prompt {
                text: PromptText::own("hi"),
                attachments: vec![],
            };
            assert!(chat.send(&hi, &setup).is_ok());
            loop {
                if let event @ DriverEvent::ToolEnd(_) = chat.next().await.unwrap() {
                    return format!("{event:?}");
                }
            }
        };
        let told = timeout(LIMIT, told).await.expect("its words");
        let keys = keys_told(dir.path());
        assert_eq!(keys.len(), 2, "one process has both chats");
        assert!(told.contains(tells) && told.contains("bad"), "{told}");
        assert!(!keys.iter().any(|key| told.contains(&key[56..])), "{told}");
    }
}

#[tokio::test]
async fn an_antigravity_conversation_that_clerse_ended_says_so_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let (app, setup) = told_keys(dir.path(), "never", ":");
    let mut chat = (super::AcpSession::open(&app, &setup, &Origin::New).await).unwrap();
    chat.kill();
    let gone = chat.next().await.unwrap_err();
    let log = "Crashed: this Antigravity conversation was ended";
    assert_eq!(gone.for_log(), log);
}
