use super::command::{Launch, Tested};
use super::connection::{Connection, Error, Limits, Message, ThreadEnd};
use super::session::Session;
use super::shared::Connections;
use super::translate::{Event, TurnEnd};
use super::wire::{Access, Answer, Input, Open, ThreadOptions, TurnStart};
use crate::App;
use crate::data::store::Store;
use crate::drivers::{Folders, Origin, Purpose, Question, Setup, ask_once};
use crate::features::accounts::Cli;
use clerse_protocol::{Driver, ToolKind};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);
const NEW: Open = Open::New { ephemeral: false };

/// Cargo names it only to the integration tests of this package:
/// https://doc.rust-lang.org/cargo/reference/environment-variables.html#environment-variables-cargo-sets-for-crates
fn fake_codex() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let mut places = test.ancestors().map(|d| d.join("clerse-fake-codex"));
    (places.find(|bin| bin.is_file())).expect("`cargo build -p clerse-daemon` makes it")
}

struct Fake {
    dir: tempfile::TempDir,
    launch: Launch,
}

impl Fake {
    fn new(fixture: &str, env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::new(fake_codex(), dir.path());
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../dev/fixtures/codex/{fixture}.jsonl"));
        launch.env = vec![
            ("FAKE_CODEX_FIXTURE".into(), fixture.into()),
            ("FAKE_CODEX_LOG".into(), dir.path().join("log").into()),
        ];
        launch
            .env
            .extend(env.iter().map(|(k, v)| (k.into(), v.into())));
        Self { dir, launch }
    }

    fn script(entries: &[Value]) -> Self {
        let mut fake = Self::new("approvals-edit", &[]);
        let path = fake.dir.path().join("script.jsonl");
        let lines: String = entries.iter().map(|e| format!("{e}\n")).collect();
        std::fs::write(&path, lines).unwrap();
        (fake.launch.env).push(("FAKE_CODEX_FIXTURE".into(), path.into()));
        fake
    }

    async fn open(&self, limits: Limits) -> Arc<Connection> {
        Arc::new(Connection::open(&self.launch, limits).await.unwrap())
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }

    async fn logged(&self, text: &str) {
        let until = Instant::now() + LIMIT;
        while !self.log().contains(text) {
            assert!(Instant::now() < until, "no {text:?} in:\n{}", self.log());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn options() -> ThreadOptions {
    ThreadOptions {
        cwd: PathBuf::from("/tmp"),
        also_in: vec![],
        model: Some("gpt-6-luna".into()),
        effort: Some("low".into()),
        access: Access::Auto,
        config: Default::default(),
    }
}

fn say(thread_id: &str) -> TurnStart {
    TurnStart {
        thread_id: thread_id.into(),
        input: vec![Input::Text { text: "hi".into() }],
        model: None,
        effort: None,
        context: None,
    }
}

async fn next(session: &mut Session) -> Event {
    timeout(LIMIT, session.next())
        .await
        .expect("an event")
        .unwrap()
}

async fn turn(
    connection: &Arc<Connection>,
    session: &mut Session,
    answers: &[Answer],
) -> Vec<Event> {
    let mut answers = answers.iter();
    let mut seen = Vec::new();
    loop {
        let event = next(session).await;
        if let Event::Ask(ask) = &event {
            let answer = answers.next().expect("an answer for each ask");
            let say = || session.answer(connection, ask.id, answer.clone());
            say().await.unwrap();
            let again = say().await;
            assert_eq!(again, Err(Error::AskGone));
        }
        let ended = matches!(event, Event::TurnEnd { .. });
        seen.push(event);
        if ended {
            return seen;
        }
    }
}

fn text(events: &[Event]) -> String {
    (events.iter())
        .filter_map(|e| match e {
            Event::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn turns_asks_and_answers_go_through_a_process() {
    let fake = Fake::new("approvals-edit", &[]);
    let connection = fake.open(Limits::default()).await;
    let limits = connection.limits().unwrap();
    assert!(
        connection.limits().is_none(),
        "one follows them, for all chats"
    );
    let (opened, mut session) = Session::open(&connection, &NEW, &options()).await.unwrap();
    assert_eq!(opened.access, Some(Access::Auto));
    let mut said = Vec::new();
    for answers in [&[][..], &[], &[Answer::Allow], &[Answer::Deny]] {
        connection
            .start_turn(&say(&opened.thread_id))
            .await
            .unwrap();
        said.push(text(&turn(&connection, &mut session, answers).await));
    }
    assert_eq!(said, ["PINEAPPLE", "notes.txt", "done", "Refused."]);
    assert_eq!(limits.borrow().len(), 2, "pushed during the turns");

    drop(session);
    Arc::into_inner(connection).unwrap().close().await;
    let log = fake.log();
    assert!(log.ends_with("exit\n"), "it was not killed: {log}");
}

#[tokio::test]
async fn keys_in_our_environment_do_not_reach_codex() {
    let keys = [
        "OPENAI_API_KEY",
        "OPENAI_BASE_URL",
        "CODEX_ACCESS_TOKEN",
        "CLERSE_SOCKET",
    ];
    let kept = ["CODEX_CA_CERTIFICATE", "CODEX_SQLITE_HOME"];
    let in_a_child = "CLERSE_TEST_WITH_KEYS";
    if std::env::var_os(in_a_child).is_none() {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args([
            "--exact",
            "drivers::codex::process_tests::keys_in_our_environment_do_not_reach_codex",
        ]);
        let set = keys.iter().chain(&kept).map(|k| (k, "from-the-test"));
        let output = again.envs(set).env(in_a_child, "1").output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    let fake = Fake::new("approvals-edit", &[]);
    drop(fake.open(Limits::default()).await);
    let log = fake.log();
    let env = log.lines().find(|l| l.starts_with("env")).unwrap();
    assert_eq!(env, format!("env {}", kept.join(" ")));
}

#[tokio::test]
async fn an_ask_waits_for_the_user_however_long() {
    let fake = Fake::new("approvals-edit", &[]);
    let limits = Limits {
        request: Duration::from_millis(300),
        stall: Duration::from_millis(50),
        ..Limits::default()
    };
    let connection = fake.open(limits).await;
    let (opened, mut session) = Session::open(&connection, &NEW, &options()).await.unwrap();
    for _ in 0..2 {
        connection
            .start_turn(&say(&opened.thread_id))
            .await
            .unwrap();
        turn(&connection, &mut session, &[]).await;
    }
    connection
        .start_turn(&say(&opened.thread_id))
        .await
        .unwrap();
    while !matches!(next(&mut session).await, Event::Ask(_)) {}
    let quiet = timeout(Duration::from_millis(700), session.next()).await;
    assert!(quiet.is_err(), "{quiet:?}");
    assert!(!fake.log().contains("\"decision\""));
    drop(session);
    fake.logged("no chat has this thread open").await;
}

#[tokio::test]
async fn a_new_chat_never_starts_with_a_writable_sandbox() {
    for access in [Access::Auto, Access::Bypass, Access::Aside] {
        let fake = Fake::new("approvals-edit", &[]);
        let connection = fake.open(Limits::default()).await;
        assert!(connection.pid().is_some() && connection.ended().is_none());
        let options = ThreadOptions {
            access,
            ..options()
        };
        let opened = Session::open(&connection, &NEW, &options).await;
        let log = fake.log();
        let sent = |method: &str| {
            let line = log.lines().find(|l| l.contains(method))?;
            serde_json::from_str::<Value>(line.strip_prefix("stdin ")?).ok()
        };
        let start = sent("\"thread/start\"").unwrap();
        assert_eq!(start["params"]["sandbox"], "read-only");
        // The recorded reply names `workspace-write`, which is more than an `Aside` may have.
        if access == Access::Aside {
            assert!(matches!(opened.err(), Some(Error::OtherRights(_))));
            continue;
        }
        assert_eq!(opened.unwrap().0.access, Some(access));
        assert!(sent("\"thread/settings/update\"").is_some());
    }
}

#[tokio::test]
async fn other_rights_than_asked_for_open_no_chat() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = path.join("../../dev/fixtures/codex/approvals-edit.jsonl");
    let recording = std::fs::read_to_string(path).unwrap();
    let mut script: Vec<Value> = (recording.lines())
        .map(|l| serde_json::from_str(l).unwrap())
        .take_while(|e: &Value| e["msg"]["method"] != "turn/start")
        .collect();
    let started = script
        .iter()
        .find(|e| e["msg"]["id"] == 2 && e["dir"] == "recv");
    let thread = started.unwrap()["msg"]["result"]["thread"]["id"].clone();
    let settings = json!({
        "cwd": "/tmp",
        "environments": [{ "cwd": "/tmp", "runtimeWorkspaceRoots": ["/tmp"] }],
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "sandboxPolicy": { "type": "workspaceWrite", "writableRoots": [], "networkAccess": true },
    });
    let updated = json!({ "threadId": thread, "threadSettings": settings });
    for (dir, msg) in [
        (
            "send",
            json!({ "id": 90, "method": "thread/settings/update" }),
        ),
        ("recv", json!({ "id": 90, "result": {} })),
        (
            "recv",
            json!({ "method": "thread/settings/updated", "params": updated }),
        ),
    ] {
        script.push(json!({ "dir": dir, "msg": msg }));
    }
    let fake = Fake::script(&script);
    let connection = fake.open(Limits::default()).await;
    let opened = Session::open(&connection, &NEW, &options()).await;
    let differs = vec!["the network is open".to_owned()];
    assert_eq!(opened.err(), Some(Error::OtherRights(differs)));
    fake.logged("thread/unsubscribe").await;
    assert!(!fake.log().contains("turn/start"));
}

#[tokio::test]
async fn a_chat_that_marks_its_folder_as_trusted_is_given_up() {
    let trust = |folders: &[&str]| {
        let projects: serde_json::Map<_, _> = (folders.iter())
            .map(|f| (f.to_string(), json!({ "trust_level": "trusted" })))
            .collect();
        json!({ "config": { "projects": projects } })
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = path.join("../../dev/fixtures/codex/approvals-edit.jsonl");
    let recording = std::fs::read_to_string(path).unwrap();
    for (before, after) in [(&["/a"][..], &["/a", "/tmp"][..]), (&["/tmp"], &["/tmp"])] {
        let mut script: Vec<Value> = (recording.lines())
            .map(|l| serde_json::from_str(l).unwrap())
            .take_while(|e: &Value| e["msg"]["method"] != "turn/start")
            .collect();
        for (id, folders) in [(90, before), (91, after)] {
            let ask = json!({ "id": id, "method": "config/read" });
            script.push(json!({ "dir": "send", "msg": ask }));
            let reply = json!({ "id": id, "result": trust(folders) });
            script.push(json!({ "dir": "recv", "msg": reply }));
        }
        let fake = Fake::script(&script);
        let connection = fake.open(Limits::default()).await;
        let opened = Session::open(&connection, &NEW, &options()).await;
        if before == after {
            assert!(opened.is_ok());
            continue;
        }
        let why = vec!["it now trusts /tmp in your Codex settings".to_owned()];
        assert_eq!(opened.err(), Some(Error::OtherRights(why)));
        fake.logged("thread/unsubscribe").await;
        assert!(!fake.log().contains("turn/start"));
    }
}

#[tokio::test]
async fn two_threads_share_a_process_and_a_child_goes_to_its_parent() {
    let fake = Fake::new("subagent-question", &[]);
    let connection = fake.open(Limits::default()).await;
    let options = options();
    let open = || Session::open(&connection, &NEW, &options);
    let (first, mut parent) = open().await.unwrap();
    let (second, mut asker) = open().await.unwrap();
    assert_ne!(first.thread_id, second.thread_id);
    connection
        .start_turn(&say(&second.thread_id))
        .await
        .unwrap();
    connection.start_turn(&say(&first.thread_id)).await.unwrap();
    let events = turn(&connection, &mut parent, &[]).await;
    assert_eq!(text(&events), "The directory contains `notes.txt`.");
    assert!(events.iter().any(|e| matches!(e, Event::Child { event, .. }
        if matches!(**event, Event::ToolEnd(_)))));
    let events = turn(&connection, &mut asker, &[]).await;
    assert!(events.iter().any(|e| matches!(e, Event::ToolStart(t)
        if t.kind == ToolKind::Question)));
    assert!(!events.iter().any(|e| matches!(e, Event::Child { .. })));
}

#[tokio::test]
async fn an_interrupt_ends_the_turn_and_stops_its_command() {
    let fake = Fake::new("interrupt-steer", &[]);
    let connection = fake.open(Limits::default()).await;
    let (opened, mut session) = Session::open(&connection, &NEW, &options()).await.unwrap();
    let thread = &opened.thread_id;
    let id = connection.start_turn(&say(thread)).await.unwrap();
    while !matches!(next(&mut session).await, Event::ToolStart(_)) {}
    connection.interrupt(thread, &id).await.unwrap();
    let events = turn(&connection, &mut session, &[]).await;
    assert!(matches!(
        events.last(),
        Some(Event::TurnEnd {
            end: TurnEnd::Interrupted,
            ..
        })
    ));
    fake.logged("backgroundTerminals/terminate").await;
    assert!(fake.log().contains("\"processId\":\"29024\""));
    let id = connection.start_turn(&say(thread)).await.unwrap();
    while !matches!(next(&mut session).await, Event::ToolStart(_)) {}
    let more = [Input::Text { text: "TWO".into() }];
    connection.steer(thread, &id, &more).await.unwrap();
    assert_eq!(text(&turn(&connection, &mut session, &[]).await), "ONE TWO");
}

#[tokio::test]
async fn a_stop_ends_an_approved_command_even_if_the_chat_closes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = path.join("../../dev/fixtures/codex/approvals-edit.jsonl");
    let recording = std::fs::read_to_string(path).unwrap();
    let recording: Vec<Value> = (recording.lines())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let turns: Vec<_> = (0..recording.len())
        .filter(|n| recording[*n]["msg"]["method"] == "turn/start")
        .collect();
    let resolved = (turns[2]..recording.len())
        .find(|n| recording[*n]["msg"]["method"] == "serverRequest/resolved")
        .unwrap();
    let mut script = recording[..turns[0]].to_vec();
    script.extend_from_slice(&recording[turns[2]..=resolved]);
    let find = |method: &str| {
        let entry = script.iter().find(|e| e["msg"]["method"] == method);
        entry.unwrap()["msg"]["params"].clone()
    };
    let ask = find("item/commandExecution/requestApproval");
    let turn_id = ask["turnId"].as_str().unwrap().to_owned();
    let end =
        json!({ "threadId": ask["threadId"], "turn": { "id": turn_id, "status": "interrupted" } });
    let listed = json!([
        { "itemId": "older", "processId": "11" },
        { "itemId": ask["itemId"], "processId": "49248" },
    ]);
    for (dir, msg) in [
        ("send", json!({ "id": 90, "method": "turn/interrupt" })),
        ("recv", json!({ "id": 90, "result": {} })),
        ("recv", json!({ "method": "turn/completed", "params": end })),
        (
            "send",
            json!({ "id": 91, "method": "thread/backgroundTerminals/list" }),
        ),
        (
            "recv",
            json!({ "id": 91, "result": { "data": listed, "nextCursor": null } }),
        ),
    ] {
        script.push(json!({ "dir": dir, "msg": msg }));
    }

    let fake = Fake::script(&script);
    let connection = fake.open(Limits::default()).await;
    let (opened, mut session) = Session::open(&connection, &NEW, &options()).await.unwrap();
    let thread = &opened.thread_id;
    connection.start_turn(&say(thread)).await.unwrap();
    let ask = loop {
        if let Event::Ask(ask) = next(&mut session).await {
            break ask.id;
        }
    };
    session
        .answer(&connection, ask, Answer::Allow)
        .await
        .unwrap();
    while !matches!(next(&mut session).await, Event::AskGone(_)) {}
    let (stopped, ()) = tokio::join!(connection.interrupt(thread, &turn_id), async {
        drop(session);
    });
    stopped.unwrap();
    fake.logged("backgroundTerminals/terminate").await;
    Arc::into_inner(connection).unwrap().close().await;
    let log = fake.log();
    let ended: Vec<_> = log.lines().filter(|l| l.contains("/terminate")).collect();
    assert!(ended.len() == 1 && ended[0].contains("49248"), "{ended:#?}");
    assert!(!log.contains("backgroundTerminals/clean"));
}

#[tokio::test]
async fn a_dead_process_ends_every_wait() {
    let fake = Fake::new("approvals-edit", &[("FAKE_CODEX_EXIT_ON", "turn/start")]);
    let connection = fake.open(Limits::default()).await;
    let (opened, mut session) = Session::open(&connection, &NEW, &options()).await.unwrap();
    let started = connection.start_turn(&say(&opened.thread_id)).await;
    let Err(Error::Closed(exit)) = started else {
        panic!("{started:?}");
    };
    assert_eq!(exit.status, "exit status: 7");
    assert!(exit.stderr_tail.contains("told to exit") && !exit.asked);
    assert_eq!(connection.ended().as_ref(), Some(&exit));
    let end = timeout(LIMIT, async {
        loop {
            if let Err(end) = session.next().await {
                return end;
            }
        }
    });
    assert_eq!(end.await.unwrap(), ThreadEnd::Closed(exit));
    let later = connection.read_limits().await;
    assert!(matches!(later, Err(Error::Closed(_))), "{later:?}");
}

#[tokio::test]
async fn a_silent_process_times_out_and_can_be_killed() {
    let fake = Fake::new(
        "interrupt-steer",
        &[("FAKE_CODEX_SILENT", "turn/interrupt")],
    );
    let limits = Limits {
        stop: Duration::from_millis(200),
        ..Limits::default()
    };
    let connection = fake.open(limits).await;
    let (opened, mut session) = Session::open(&connection, &NEW, &options()).await.unwrap();
    let id = connection
        .start_turn(&say(&opened.thread_id))
        .await
        .unwrap();
    let stopped = connection.interrupt(&opened.thread_id, &id).await;
    let method = "turn/interrupt";
    assert_eq!(stopped, Err(Error::TimedOut { method }));
    connection.kill();
    let end = timeout(LIMIT, async {
        loop {
            if let Err(end) = session.next().await {
                return end;
            }
        }
    });
    let ThreadEnd::Closed(exit) = end.await.unwrap() else {
        panic!("not closed");
    };
    assert!(exit.asked && exit.status.contains("signal: 9"), "{exit:?}");
}

#[tokio::test]
async fn a_crash_ends_the_command_that_ran() {
    let mut fake = Fake::new("interrupt-steer", &[]);
    let (cli, said) = (
        fake.dir.path().join("codex.sh"),
        fake.dir.path().join("pid"),
    );
    let script = format!(
        "#!/bin/sh\nsetsid sleep 600 >/dev/null 2>&1 </dev/null &\necho $! > '{}'\nexec '{}' \"$@\"\n",
        said.display(),
        fake_codex().display()
    );
    std::fs::write(&cli, script).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    fake.launch.bin = cli;
    let connection = fake.open(Limits::default()).await;
    let (opened, mut session) = Session::open(&connection, &NEW, &options()).await.unwrap();
    let turn = say(&opened.thread_id);
    connection.start_turn(&turn).await.unwrap();
    while !matches!(next(&mut session).await, Event::ToolStart(_)) {}
    tokio::time::sleep(Duration::from_millis(500)).await;
    let codex = connection.pid().unwrap().to_string();
    let kill = std::process::Command::new("kill")
        .args(["-9", &codex])
        .status();
    assert!(kill.unwrap().success());
    let pid = std::fs::read_to_string(said).unwrap();
    gone(pid.trim().parse().unwrap()).await;
}

#[tokio::test]
async fn what_the_process_started_ends_with_it() {
    for kill in [false, true] {
        let mut fake = Fake::new("approvals-edit", &[]);
        let (cli, said) = (
            fake.dir.path().join("codex.sh"),
            fake.dir.path().join("pid"),
        );
        let script = format!(
            "#!/bin/sh\nsetsid sleep 600 >/dev/null 2>&1 </dev/null &\necho $! > '{}'\nexec '{}' \"$@\"\n",
            said.display(),
            fake_codex().display()
        );
        std::fs::write(&cli, script).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        fake.launch.bin = cli;
        let connection = fake.open(Limits::default()).await;
        if kill {
            connection.kill();
        } else {
            Arc::into_inner(connection).unwrap().close().await;
        }
        let pid = std::fs::read_to_string(said).unwrap();
        let stat = format!("/proc/{}/stat", pid.trim());
        let gone = || std::fs::read_to_string(&stat).map_or(true, |s| s.contains(") Z "));
        let until = Instant::now() + LIMIT;
        while !gone() {
            assert!(Instant::now() < until, "it lives on, killed: {kill}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[tokio::test]
async fn a_chat_that_stops_reading_does_not_block_the_others() {
    let fake = Fake::new("subagent-question", &[]);
    let limits = Limits {
        stall: Duration::from_millis(100),
        queue: 2,
        ..Limits::default()
    };
    let connection = fake.open(limits).await;
    let options = options();
    let open = || connection.open_thread(&NEW, &options);
    let (first, mut stuck) = open().await.unwrap();
    let (second, mut reading) = open().await.unwrap();
    connection.start_turn(&say(&first.thread_id)).await.unwrap();
    connection
        .start_turn(&say(&second.thread_id))
        .await
        .unwrap();
    let mut seen = 0;
    while let Ok(Ok(routed)) = timeout(Duration::from_secs(2), reading.next()).await {
        assert_eq!(routed.thread_id, second.thread_id);
        seen += usize::from(matches!(routed.message, Message::Event(_)));
    }
    assert!(seen > 5, "only {seen}");
    let mut kept = 0;
    let end = loop {
        match timeout(LIMIT, stuck.next()).await.unwrap() {
            Ok(_) => kept += 1,
            Err(end) => break end,
        }
    };
    assert_eq!((kept, end), (2, ThreadEnd::TooSlow));
}

#[tokio::test]
async fn models_limits_forks_and_refusals() {
    let fake = Fake::new("models-limits", &[]);
    let connection = fake.open(Limits::default()).await;
    let models = connection.models().await.unwrap();
    assert_eq!(models.len(), 9);
    assert!(models[0].is_default && models[0].model == "gpt-6.3-astra");
    let efforts = &models[0].supported_reasoning_efforts;
    assert!(efforts.iter().any(|e| e.name == "ultra"));
    let windows = connection.read_limits().await.unwrap();
    let minutes: Vec<_> = windows.iter().map(|w| w.minutes).collect();
    assert_eq!(minutes, [Some(300), Some(10080)]);
    let refused = connection.compact("t").await;
    assert!(matches!(refused, Err(Error::Refused { .. })), "{refused:?}");

    let fake = Fake::new("fork", &[]);
    let connection = fake.open(Limits::default()).await;
    let from = Open::Fork {
        thread_id: "00000000-0000-0000-0000-000000000001".into(),
        last_turn_id: Some("00000000-0000-0000-0000-000000000002".into()),
        ephemeral: true,
        moves: false,
    };
    let aside = ThreadOptions {
        access: Access::Aside,
        ..options()
    };
    let (opened, mut session) = Session::open(&connection, &from, &aside).await.unwrap();
    assert_eq!(opened.access, Some(Access::Aside));
    connection
        .start_turn(&say(&opened.thread_id))
        .await
        .unwrap();
    let said = text(&turn(&connection, &mut session, &[]).await);
    assert!(said.starts_with("PINEAPPLE"), "{said}");
}

#[tokio::test]
async fn the_version_and_a_missing_binary() {
    let fake = Fake::new("fork", &[]);
    let version = fake.launch.version(LIMIT).await.unwrap();
    assert_eq!(version.tested(), Tested::Yes);
    let missing = Launch::new("/nonexistent/codex", "/");
    assert!(missing.version(LIMIT).await.is_err());
    let opened = Connection::open(&missing, Limits::default()).await;
    assert!(matches!(opened.err(), Some(Error::Spawn(_))));
}

async fn gone(pid: u32) {
    let stat = format!("/proc/{pid}/stat");
    let until = Instant::now() + LIMIT;
    while std::fs::read_to_string(&stat).is_ok_and(|s| !s.contains(") Z ")) {
        assert!(Instant::now() < until, "{pid} still runs");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn starts(fake: &Fake) -> usize {
    fake.log().matches("argv app-server").count()
}

#[tokio::test]
async fn one_process_for_two_chats_of_an_account() {
    let fake = Fake::new("approvals-edit", &[]);
    let shared = Connections::default();
    let get = || shared.get(&fake.launch, Limits::default());
    let (one, two) = tokio::join!(get(), get());
    assert!(Arc::ptr_eq(&one.unwrap(), &two.unwrap()));
    assert_eq!(starts(&fake), 1);

    let mut other = fake.launch.clone();
    other.home = Some(fake.dir.path().join("home"));
    let first = get().await.unwrap();
    let second = shared.get(&other, Limits::default()).await.unwrap();
    assert_ne!(first.pid(), second.pid());
}

#[tokio::test]
async fn a_dead_process_is_replaced() {
    let fake = Fake::new("approvals-edit", &[]);
    let shared = Connections::default();
    let dead = shared.get(&fake.launch, Limits::default()).await.unwrap();
    dead.kill();
    let until = Instant::now() + LIMIT;
    while dead.ended().is_none() {
        assert!(Instant::now() < until, "it still runs");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let new = shared.get(&fake.launch, Limits::default()).await.unwrap();
    assert!(!Arc::ptr_eq(&dead, &new));
    assert_eq!((new.ended(), starts(&fake)), (None, 2));
}

#[tokio::test]
async fn the_process_ends_with_its_last_chat() {
    let fake = Fake::new("approvals-edit", &[]);
    let shared = Connections::default();
    let get = || shared.get(&fake.launch, Limits::default());
    let (one, two) = (get().await.unwrap(), get().await.unwrap());
    let pid = one.pid().unwrap();
    drop(one);
    assert_eq!(get().await.unwrap().pid(), Some(pid));
    drop(two);
    gone(pid).await;
    assert_ne!(get().await.unwrap().pid(), Some(pid));
}

#[tokio::test]
async fn an_error_names_a_version_we_have_not_tested() {
    let fake = Fake::new("approvals-edit", &[("FAKE_CODEX_EXIT_ON", "initialize")]);
    let shared = Connections::default();
    let failed = |launch: Launch| {
        let shared = &shared;
        async move {
            let error = shared.get(&launch, Limits::default()).await.err().unwrap();
            shared.explain(&launch.bin, &error)
        }
    };
    let tested = failed(fake.launch.clone()).await;
    assert!(!tested.contains("not tested"), "{tested}");

    let bin = fake.dir.path().join("codex");
    let script = "#!/bin/sh\n[ \"$1\" = --version ] && echo codex-cli 0.181.0\nexit 3\n";
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let untested = failed(Launch::new(&bin, fake.dir.path())).await;
    let doubt = "Codex 0.181.0 was not tested with this Clerse (0.179)";
    assert!(untested.ends_with(doubt), "{untested}");
}

#[tokio::test]
async fn a_codex_that_ends_is_logged_without_its_last_words() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("c.db")).unwrap());
    let bin = dir.path().join("codex");
    std::fs::write(&bin, "#!/bin/sh\necho Quittenbaum >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cli = Cli {
        account: 2,
        driver: Driver::Codex,
        bin,
        config_dir: None,
    };
    let setup = Setup {
        cli: cli.clone(),
        folders: Folders::unread(dir.path()),
        model: None,
        effort: None,
        purpose: Purpose::Question,
        chat_key: String::new(),
        agent_tools: None,
        figures: false,
        own_settings: false,
    };
    let logged = |line: &str| {
        let said = crate::log::take_said();
        assert!(said.iter().any(|l| l == line), "{said:?}");
        assert!(!said.concat().contains("Quittenbaum"), "{said:?}");
    };
    crate::log::take_said();
    assert_eq!(super::usage(&app, &cli).await, None);
    logged("clerse-daemon: Codex ended (exit status: 1)");
    super::learn_models(&app, &cli).await;
    logged("clerse-daemon: Codex ended (exit status: 1)");
    let models = ask_once(&app, &setup, &Origin::New, Question::Models).await;
    assert_eq!(models, None);
    logged("clerse-daemon: nobody to ask: Codex: Crashed: Codex ended (exit status: 1)");

    let mut missing = setup;
    missing.cli.bin = dir.path().join("none");
    let models = ask_once(&app, &missing, &Origin::New, Question::Models).await;
    assert_eq!(models, None);
    let bin = missing.cli.bin.display();
    logged(&format!(
        "clerse-daemon: nobody to ask: Codex: SpawnFailed: cannot start Codex: {bin}: No such file \
         or directory (os error 2)"
    ));
}
