//! The Codex connection against `clerse-fake-codex` replaying real recordings.

use clerse_daemon::codex::command::{Launch, Tested};
use clerse_daemon::codex::connection::{Connection, Error, Limits, Message, ThreadEnd};
use clerse_daemon::codex::session::Session;
use clerse_daemon::codex::translate::{AskId, Event, TurnEnd};
use clerse_daemon::codex::wire::{Access, Answer, Input, Open, ThreadOptions, TurnStart};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);

struct Fake {
    dir: tempfile::TempDir,
    launch: Launch,
}

impl Fake {
    fn new(fixture: &str, env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::new(env!("CARGO_BIN_EXE_clerse-fake-codex"));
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

    async fn open(&self, limits: Limits) -> Arc<Connection> {
        Arc::new(Connection::open(&self.launch, limits).await.unwrap())
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }

    /// Waits until the log has `text`.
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
        access: None,
    }
}

async fn next(session: &mut Session) -> Event {
    timeout(LIMIT, session.next())
        .await
        .expect("an event")
        .unwrap()
}

/// Reads to the end of the turn; answers every ask with `answers`, in order.
async fn turn(connection: &Connection, session: &mut Session, answers: &[Answer]) -> Vec<Event> {
    let mut answers = answers.iter();
    let mut seen = Vec::new();
    loop {
        let event = next(session).await;
        if let Event::Ask(ask) = &event
            && let AskId::Request(id) = &ask.id
        {
            let answer = answers.next().expect("an answer for each ask");
            connection.answer(id, answer).await.unwrap();
            assert_eq!(connection.answer(id, answer).await, Err(Error::AskGone));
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
    let (opened, mut session) = Session::open(connection.clone(), &Open::New, &options())
        .await
        .unwrap();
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
    let windows = connection.limits().borrow().clone();
    assert_eq!(windows.len(), 2, "pushed during the turns");

    drop(session);
    Arc::into_inner(connection).unwrap().close().await;
    let log = fake.log();
    assert!(log.ends_with("exit\n"), "it was not killed: {log}");
    let env = log.lines().find(|l| l.starts_with("env")).unwrap();
    assert!(
        !env.contains("CLERSE_") && !env.contains("OPENAI_"),
        "{env}"
    );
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
    let (opened, mut session) = Session::open(connection.clone(), &Open::New, &options())
        .await
        .unwrap();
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
    // Longer than every limit: nothing answers in the user's place.
    let quiet = timeout(Duration::from_millis(700), session.next()).await;
    assert!(quiet.is_err(), "{quiet:?}");
    assert!(!fake.log().contains("\"decision\""));
    // Closing the chat refuses it, with an error and not with a decision.
    drop(session);
    fake.logged("no chat has this thread open").await;
}

#[tokio::test]
async fn two_threads_share_a_process_and_a_child_goes_to_its_parent() {
    let fake = Fake::new("subagent-question", &[]);
    let connection = fake.open(Limits::default()).await;
    let options = options();
    let open = || Session::open(connection.clone(), &Open::New, &options);
    let (first, mut parent) = open().await.unwrap();
    let (second, mut asker) = open().await.unwrap();
    assert_ne!(first.thread_id, second.thread_id);
    // The later thread's turn first.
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
    assert!(events.iter().any(|e| matches!(e, Event::Ask(_))));
    assert!(!events.iter().any(|e| matches!(e, Event::Child { .. })));
}

#[tokio::test]
async fn an_interrupt_ends_the_turn_and_stops_its_command() {
    let fake = Fake::new("interrupt-steer", &[]);
    let connection = fake.open(Limits::default()).await;
    let (opened, mut session) = Session::open(connection.clone(), &Open::New, &options())
        .await
        .unwrap();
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
    // The thread goes on, and takes a message in the middle of a turn.
    let id = connection.start_turn(&say(thread)).await.unwrap();
    while !matches!(next(&mut session).await, Event::ToolStart(_)) {}
    let more = [Input::Text { text: "TWO".into() }];
    connection.steer(thread, &id, &more).await.unwrap();
    assert_eq!(text(&turn(&connection, &mut session, &[]).await), "ONE TWO");
}

#[tokio::test]
async fn a_dead_process_ends_every_wait() {
    let fake = Fake::new("approvals-edit", &[("FAKE_CODEX_EXIT_ON", "turn/start")]);
    let connection = fake.open(Limits::default()).await;
    let (opened, mut session) = Session::open(connection.clone(), &Open::New, &options())
        .await
        .unwrap();
    let started = connection.start_turn(&say(&opened.thread_id)).await;
    let Err(Error::Closed(exit)) = started else {
        panic!("{started:?}");
    };
    assert_eq!(exit.status, "exit status: 7");
    assert!(exit.stderr_tail.contains("told to exit") && !exit.asked);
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
    let (opened, mut session) = Session::open(connection.clone(), &Open::New, &options())
        .await
        .unwrap();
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
async fn a_chat_that_stops_reading_does_not_block_the_others() {
    let fake = Fake::new("subagent-question", &[]);
    let limits = Limits {
        stall: Duration::from_millis(100),
        queue: 2,
        ..Limits::default()
    };
    let connection = fake.open(limits).await;
    let options = options();
    let open = || connection.open_thread(&Open::New, &options);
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
    // It gets what was waiting, then why there is no more.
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
    };
    let aside = ThreadOptions {
        access: Access::Aside,
        ..options()
    };
    let (opened, mut session) = Session::open(connection.clone(), &from, &aside)
        .await
        .unwrap();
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
    let missing = Launch::new("/nonexistent/codex");
    assert!(missing.version(LIMIT).await.is_err());
    let opened = Connection::open(&missing, Limits::default()).await;
    assert!(matches!(opened.err(), Some(Error::Spawn(_))));
}
