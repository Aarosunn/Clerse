use super::super::connection::tests::{Played, SOON, done, play, settings_of, turn};
use super::super::connection::{Exit, Limits};
use super::super::wire::Granted;
use super::super::wire::{Open, ThreadOptions};
use super::*;
use crate::control::permissions::AWAY;
use crate::data::store::Store;
use crate::drivers::{Folders, NotOpen, Origin, PromptText};
use crate::features::folder::Folder;
use clerse_protocol::{Allow, AttachmentInput, Driver};
use clerse_protocol::{ShellStatus, TaskStatus, ToolKind, ToolStop};
use serde_json::json;
use tokio::time::timeout;

fn setup(mode: PermissionMode) -> Setup {
    Setup {
        cli: Cli {
            account: 2,
            driver: Driver::Codex,
            bin: "codex".into(),
            config_dir: None,
        },
        folders: Folders::unread("/p".as_ref()),
        model: None,
        effort: None,
        purpose: Purpose::Chat { mode },
        chat_key: String::new(),
        agent_tools: None,
        figures: false,
        own_settings: true,
    }
}

struct Chat {
    _dir: tempfile::TempDir,
    codex: Played,
    session: CodexSession,
    setup: Setup,
    other: Users,
}

async fn chat(limits: Limits) -> Chat {
    chat_with_queue(limits, 8).await
}

async fn chat_with_queue(limits: Limits, queue: usize) -> Chat {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("c.db")).unwrap());
    let mut codex = play(limits, queue);
    let granted = Granted {
        access: Access::Auto,
        cwd: json!("/p"),
        also_in: vec![],
    };
    let thread = Thread::new(codex.opens("t").await, granted);
    let setup = setup(PermissionMode::Auto);
    let connection = codex.connection.clone();
    let other = connection.users.clone();
    let model = Some("m".into());
    let session = CodexSession::new(&app, &setup, connection, thread, model);
    Chat {
        _dir: dir,
        codex,
        session,
        setup,
        other,
    }
}

impl Chat {
    fn send(&mut self, text: &str) -> Result<(), NotSent> {
        let prompt = Prompt {
            text: PromptText::own(text),
            attachments: vec![],
        };
        self.session.send(&prompt, &self.setup)
    }

    async fn next(&mut self) -> DriverEvent {
        let event = timeout(SOON, self.session.next()).await;
        event.expect("an event").unwrap()
    }

    async fn runs(&mut self, id: &str) {
        self.send("hi").unwrap();
        let reply = json!({ "result": { "turn": { "id": id } } });
        self.codex.serves("turn/start", reply).await;
        self.codex.tells("turn/started", "t", turn(id, "")).await;
        let session_id = "t".to_owned();
        assert_eq!(self.next().await, DriverEvent::Opened { session_id });
        assert_eq!(self.next().await, DriverEvent::Model("m".into()));
        self.session.read_all();
    }

    async fn ask(&mut self) -> crate::drivers::event::Ask {
        match self.next().await {
            DriverEvent::Ask(ask) => ask,
            other => panic!("{other:?}"),
        }
    }

    async fn yes_not_said(&mut self, asked: AskId) -> &'static str {
        match self.next().await {
            DriverEvent::YesNotSaid { ask, told_no, why } => {
                assert_eq!((ask, why.contains("it was told no")), (asked, told_no));
                if told_no { "told no" } else { "gone" }
            }
            other => panic!("{other:?}"),
        }
    }

    fn deny(&mut self, ask: AskId, no: No) {
        self.session.answer(Verdict::for_test(ask, Say::Deny(no)));
    }

    async fn now_has(&self, thread: &str, settings: Value) {
        let params = json!({ "threadSettings": settings });
        let method = "thread/settings/updated";
        self.codex.tells(method, thread, params).await;
    }

    async fn is_given_up(&mut self) {
        let gone = timeout(SOON, self.session.next()).await.expect("an end");
        let gone = gone.unwrap_err();
        assert!(gone.message.contains("rights"), "{gone:?}");
        assert!(self.send("more").is_err());
    }

    async fn asks_two(&mut self, id: i64) -> crate::drivers::event::Ask {
        let options = json!([{ "label": "A", "description": "" }]);
        let q = |id| json!({ "id": id, "question": "Which?", "header": "H", "options": options });
        let params = json!({ "threadId": "t", "turnId": "x", "itemId": "i",
            "isBlocking": true, "questions": [q("a"), q("b")] });
        let method = "item/tool/requestUserInput";
        let ask = json!({ "id": id, "method": method, "params": params });
        self.codex.says(ask).await;
        let DriverEvent::ToolStart(call) = self.next().await else {
            panic!("the question is not in the reply");
        };
        let ask = self.ask().await;
        assert_eq!((call.id, call.kind), ("i".into(), ToolKind::Question));
        assert_eq!(
            (call.input, Some("i")),
            (ask.input.clone(), ask.tool_id.as_deref())
        );
        ask
    }

    async fn resolved(&mut self, id: i64) -> crate::drivers::event::ToolEnd {
        let resolved = json!({ "requestId": id });
        let method = "serverRequest/resolved";
        self.codex.tells(method, "t", resolved).await;
        match self.next().await {
            DriverEvent::ToolEnd(end) => end,
            other => panic!("{other:?}"),
        }
    }

    fn allow(&mut self, ask: AskId) {
        let say = Say::Allow { input: None };
        self.session.answer(Verdict::for_test(ask, say));
    }

    async fn ends(&mut self) -> TurnEnd {
        match self.next().await {
            DriverEvent::TurnEnd(end) => end,
            other => panic!("{other:?}"),
        }
    }
}

const LIST: &str = "thread/backgroundTerminals/list";
const TERMINATE: &str = "thread/backgroundTerminals/terminate";

impl Chat {
    async fn leaves_one(&mut self) -> std::path::PathBuf {
        self.runs("x").await;
        let item = json!({ "type": "commandExecution", "id": "c", "command": "make",
            "processId": "7" });
        let started = json!({ "item": item });
        self.codex.tells("item/started", "t", started).await;
        self.wrote("one\n").await;
        let end = turn("x", "completed");
        self.codex.tells("turn/completed", "t", end).await;
        let mut file = None;
        loop {
            match self.next().await {
                DriverEvent::Background(BackgroundLine::Started { task, shell }) => {
                    assert_eq!(
                        (task.as_str(), shell),
                        ("c", Some(("c".into(), "make".into())))
                    );
                }
                DriverEvent::Background(BackgroundLine::Output { path, ours, .. }) => {
                    assert!(ours);
                    file = Some(path);
                }
                DriverEvent::TurnEnd(_) => return file.expect("before the turn's end"),
                _ => {}
            }
        }
    }

    async fn wrote(&self, text: &str) {
        let delta = json!({ "itemId": "c", "turnId": "x", "delta": text });
        let method = "item/commandExecution/outputDelta";
        self.codex.tells(method, "t", delta).await;
    }

    async fn over(&self, code: i64) {
        let item = json!({ "type": "commandExecution", "id": "c", "status": "failed",
            "exitCode": code });
        let ended = json!({ "item": item });
        self.codex.tells("item/completed", "t", ended).await;
    }

    async fn hears(&mut self, replies: Vec<(&str, Value)>) -> BackgroundLine {
        let codex = &mut self.codex;
        let session = &mut self.session;
        let answers = async {
            for (method, reply) in replies {
                codex.serves(method, reply).await;
            }
            std::future::pending::<()>().await;
        };
        let line = async {
            loop {
                if let DriverEvent::Background(line) = session.next().await.unwrap() {
                    return line;
                }
            }
        };
        tokio::select! {
            line = timeout(LOOK_EVERY * 8, line) => line.expect("a line"),
            () = answers => unreachable!(),
        }
    }
}

fn ended(status: ShellStatus, exit_code: Option<i32>) -> BackgroundLine {
    BackgroundLine::Ended {
        task: "c".into(),
        status,
        exit_code,
        output: None,
    }
}

fn listed(ids: &[&str]) -> (&'static str, Value) {
    let entries = ids
        .iter()
        .map(|id| json!({ "itemId": id, "processId": "7" }));
    let data: Vec<_> = entries.collect();
    (
        LIST,
        json!({ "result": { "data": data, "nextCursor": null } }),
    )
}

#[tokio::test]
async fn a_command_left_running_is_a_shell_through_the_next_turn() {
    let mut chat = chat(Limits::default()).await;
    let file = chat.leaves_one().await;
    chat.wrote("two\n").await;
    chat.over(3).await;
    chat.send("more").unwrap();
    let line = chat.next().await;
    let failed = ended(ShellStatus::Failed, Some(3));
    assert_eq!(line, DriverEvent::Background(failed));
    assert_eq!(std::fs::read_to_string(file).unwrap(), "one\ntwo\n");
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_one_command_or_says_that_it_did_not() {
    let asked = || (TERMINATE, json!({ "result": { "terminated": true } }));
    let refusal = json!({ "error": { "code": -32601, "message": "?" } });
    let stopped = ShellStatus::Stopped;
    for (replies, says, then) in [
        (vec![asked(), listed(&[])], None, stopped),
        (
            vec![asked(), listed(&["c"])],
            Some("it still runs"),
            stopped,
        ),
        (
            vec![(TERMINATE, refusal.clone())],
            Some("cannot end a single command"),
            stopped,
        ),
        (
            vec![asked(), (LIST, refusal)],
            Some("may still run"),
            ShellStatus::Unknown,
        ),
    ] {
        let mut chat = chat(Limits::default()).await;
        chat.leaves_one().await;
        chat.session.stop_task("c");
        match (chat.hears(replies).await, says) {
            (line, None) => assert_eq!(line, ended(ShellStatus::Stopped, None)),
            (BackgroundLine::NotEnded { why, .. }, Some(says)) => {
                assert!(why.contains(says), "{why}");
                chat.session.stop_task("c");
                let sent = chat.hears(vec![asked(), listed(&[])]);
                assert_eq!(sent.await, ended(then, None));
            }
            other => panic!("{other:?}"),
        }
    }
    // Codex says its end by itself (recorded: exit code 143).
    let mut chat = chat(Limits::default()).await;
    chat.leaves_one().await;
    chat.session.stop_task("c");
    chat.over(143).await;
    let line = chat.hears(vec![asked()]).await;
    assert_eq!(line, ended(ShellStatus::Stopped, None));
}

#[tokio::test(start_paused = true)]
async fn a_chat_nobody_goes_on_with_ends_what_it_left_running() {
    let asked = (TERMINATE, json!({ "result": { "terminated": true } }));
    let refused = (
        TERMINATE,
        json!({ "error": { "code": -32600, "message": "no" } }),
    );
    for (replies, ends) in [(vec![asked, listed(&[])], true), (vec![refused], false)] {
        let mut chat = chat(Limits::default()).await;
        assert!(!chat.session.leaves());
        chat.leaves_one().await;
        assert!(chat.session.leaves());
        let (codex, session) = (&mut chat.codex, &mut chat.session);
        let (lines, ()) = tokio::join!(session.end_left(), async {
            for (method, reply) in replies {
                codex.serves(method, reply).await;
            }
        });
        match &lines[..] {
            [line] if ends => assert_eq!(*line, ended(ShellStatus::Stopped, None)),
            [BackgroundLine::NotEnded { why, .. }] if !ends => {
                assert!(why.contains("may still run"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(session.leaves(), !ends);
    }
    let mut chat = chat(Limits::default()).await;
    chat.leaves_one().await;
    assert_eq!(chat.session.end_left().await, []);
    assert!(chat.session.leaves());
}

#[tokio::test]
async fn a_command_that_a_stop_could_not_end_is_left_running() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let item = json!({ "type": "commandExecution", "id": "c", "command": "make",
        "processId": "7" });
    let started = json!({ "item": item });
    chat.codex.tells("item/started", "t", started).await;
    chat.session.interrupt();
    chat.codex.serves("turn/interrupt", done()).await;
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    while !matches!(chat.next().await, DriverEvent::TurnEnd(_)) {}
    let (codex, session) = (&mut chat.codex, &mut chat.session);
    let (lines, ()) = tokio::join!(session.end_left(), async {
        for _ in 0..2 {
            let no = json!({ "error": { "code": -32600, "message": "no" } });
            codex.serves(TERMINATE, no).await;
        }
    });
    let is = (lines.first(), lines.last());
    assert!(
        matches!(
            is,
            (
                Some(BackgroundLine::Started { .. }),
                Some(BackgroundLine::NotEnded { .. })
            )
        ),
        "{lines:?}"
    );
    assert!(session.leaves());
}

#[tokio::test]
async fn the_recorded_commands_end_as_they_did() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../dev/fixtures/codex/background-terminals.jsonl");
    let text = std::fs::read_to_string(file).unwrap();
    let mut lines = text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap());
    let start = lines.next().unwrap()["msg"].take();
    assert_eq!(start["method"], "turn/start");
    let recorded = start["params"]["threadId"].as_str().unwrap().to_owned();
    let mut chat = chat(Limits::default()).await;
    chat.send("hi").unwrap();

    let mut files = HashMap::new();
    let mut names: HashMap<String, String> = HashMap::new();
    let mut ends = HashMap::new();
    for mut line in lines.take_while(|l| l["msg"]["method"] != "thread/unsubscribe") {
        let mut msg = line["msg"].take();
        if line["dir"] == "send" {
            if msg["method"] == TERMINATE {
                let id = names["stop"].clone();
                chat.session.stop_task(&id);
            }
            continue;
        }
        if msg["params"]["threadId"] == *recorded {
            msg["params"]["threadId"] = json!("t");
        }
        if msg["result"]["turn"].is_object() {
            chat.codex.serves("turn/start", msg).await;
        } else if msg["result"]["terminated"].is_boolean() {
            let next = chat.session.next();
            let sent = tokio::select! {
                event = next => panic!("{event:?}"),
                sent = chat.codex.serves(TERMINATE, msg) => sent,
            };
            assert_eq!(sent["threadId"], "t");
        } else if msg["method"].is_string() && msg["method"] != "thread/started" {
            chat.codex.says(msg).await;
        }
        while let Ok(event) = timeout(Duration::from_millis(1), chat.session.next()).await {
            match event.unwrap() {
                DriverEvent::Background(BackgroundLine::Started { task, shell }) => {
                    let name = shell.unwrap().1[2..6].to_owned();
                    names.insert(name, task);
                }
                DriverEvent::Background(BackgroundLine::Output { task, path, .. }) => {
                    files.insert(task, path);
                }
                DriverEvent::Background(BackgroundLine::Ended {
                    task,
                    status,
                    exit_code,
                    ..
                }) => {
                    ends.insert(task, (status, exit_code));
                }
                DriverEvent::Background(line) => panic!("{line:?}"),
                _ => {}
            }
        }
    }
    let end = |name: &str| ends.get(&names[name]).copied();
    assert_eq!(end("ends"), Some((ShellStatus::Failed, Some(3))));
    assert_eq!(end("stop"), Some((ShellStatus::Stopped, None)));
    assert_eq!(end("left"), None, "it still runs");
    let wrote = |name: &str| std::fs::read_to_string(&files[&names[name]]).unwrap();
    let lines = |name: &str, from: i32, to: i32| -> String {
        (from..=to).map(|i| format!("{name} {i}\n")).collect()
    };
    assert_eq!(wrote("ends"), lines("ends", 1, 20));
    assert_eq!(wrote("stop"), lines("stop", 1, 22));
    assert!(wrote("left").starts_with("left 2\n"));
}

#[tokio::test]
async fn an_exit_code_of_its_own_stands_after_a_stop() {
    for (code, end) in [
        (3, ended(ShellStatus::Failed, Some(3))),
        (0, ended(ShellStatus::Done, Some(0))),
        (-1, ended(ShellStatus::Stopped, None)),
    ] {
        let mut chat = chat(Limits::default()).await;
        chat.leaves_one().await;
        chat.session.stop_task("c");
        chat.over(code).await;
        let asked = (TERMINATE, json!({ "result": { "terminated": false } }));
        assert_eq!(chat.hears(vec![asked]).await, end, "{code}");
    }
    let mut chat = chat(Limits::default()).await;
    chat.leaves_one().await;
    chat.over(-1).await;
    assert_eq!(chat.hears(vec![]).await, ended(ShellStatus::Failed, None));
}

#[tokio::test(start_paused = true)]
async fn a_command_that_codex_lists_no_more_is_over() {
    let mut chat = chat(Limits::default()).await;
    chat.leaves_one().await;
    let looks = vec![
        listed(&["c"]),
        listed(&[]),
        listed(&["c"]),
        listed(&[]),
        listed(&[]),
    ];
    let line = chat.hears(looks).await;
    assert_eq!(line, ended(ShellStatus::Unknown, None));
    chat.codex.is_quiet().await;
}

#[tokio::test]
async fn what_a_side_question_leaves_running_is_no_shell_and_ends_with_it() {
    let mut chat = chat(Limits::default()).await;
    chat.session.is_chat = false;
    chat.runs("x").await;
    let item = json!({ "type": "commandExecution", "id": "c", "processId": "7" });
    let started = json!({ "item": item });
    chat.codex.tells("item/started", "t", started).await;
    let end = turn("x", "completed");
    chat.codex.tells("turn/completed", "t", end).await;
    loop {
        match chat.next().await {
            DriverEvent::Background(line) => panic!("{line:?}"),
            DriverEvent::TurnEnd(_) => break,
            _ => {}
        }
    }
    drop(chat.session);
    let ended = json!({ "result": { "terminated": true } });
    let sent = chat.codex.serves(TERMINATE, ended).await;
    assert_eq!(sent["processId"], "7");
}

fn decision(id: i64, says: &str) -> Value {
    json!({ "id": id, "result": { "decision": says } })
}

fn failed_because(end: &TurnEnd) -> &str {
    match &end.end {
        End::Failed { message, .. } => message,
        other => panic!("{other:?}"),
    }
}

fn log_of(end: &TurnEnd) -> Option<&str> {
    match &end.end {
        End::Failed { log, .. } => log.as_deref(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn only_the_mode_of_a_chat_gives_more_than_reading() {
    let chat = |mode| access(&Purpose::Chat { mode });
    assert_eq!(chat(PermissionMode::Auto), Access::Auto);
    assert_eq!(chat(PermissionMode::Bypass), Access::Bypass);
    assert_eq!(access(&Purpose::Aside), Access::Aside);
    assert_eq!(access(&Purpose::Describe), Access::Aside);
}

#[test]
fn a_thread_takes_only_turns_of_its_login_folder_and_mode() {
    let auto = setup(PermissionMode::Auto);
    let but = |change: fn(&mut Setup)| {
        let mut wanted = auto.clone();
        change(&mut wanted);
        crate::drivers::fits(&auto, &wanted)
    };
    assert!(but(|_| {}));
    assert!(
        but(|s| s.model = Some("n".into())),
        "it goes with the message"
    );
    assert!(but(|s| s.effort = Some("low".into())));
    assert!(!but(|s| s.purpose = setup(PermissionMode::Bypass).purpose));
    assert!(!but(|s| s.purpose = Purpose::Aside));
    assert!(!but(|s| s.folders = Folders::unread("/q".as_ref())));
    assert!(!but(|s| s.cli.config_dir = Some("/other".into())));
    assert!(!but(|s| s.cli.account = 3));
    assert!(!but(|s| s.agent_tools = Some(vec![])));
    let mut named = auto.clone();
    named.model = Some("n".into());
    assert!(!CodexSession::fits(&named, &auto), "Codex would keep it");
}

#[tokio::test]
async fn an_unconfirmed_message_is_not_sent_twice() {
    let limits = Limits {
        request: Duration::from_millis(100),
        ..Limits::default()
    };
    let mut chat = chat(limits).await;
    chat.send("delete it").unwrap();
    assert_eq!(chat.codex.sent().await["method"], "turn/start");
    let end = chat.ends().await;
    assert!(failed_because(&end).contains("it may still run it"));
    assert_eq!(end.session_id, None);
    assert!(chat.send("again").is_err(), "nothing goes there any more");
    chat.codex.is_quiet().await;
    drop(chat.session);
    chat.codex.tells("turn/started", "t", turn("x", "")).await;
    let stopped = chat.codex.serves("turn/interrupt", done()).await;
    assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
}

#[tokio::test]
async fn a_refused_message_fails_its_turn_and_the_next_one_goes_out() {
    let mut chat = chat(Limits::default()).await;
    chat.send("hi").unwrap();
    let no = json!({ "error": { "code": -32600, "message": "not now" } });
    chat.codex.serves("turn/start", no).await;
    let end = chat.ends().await;
    assert!(failed_because(&end).contains("not now"), "{end:?}");
    chat.runs("x").await;
}

#[tokio::test]
async fn an_ask_is_answered_once_and_only_while_it_is_open() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.codex.asks(5, "t").await;
    let ask = chat.ask().await;
    assert_eq!(
        (ask.allow, &ask.input["command"]),
        (Allow::Always, &json!("ls"))
    );
    chat.allow(ask.id);
    chat.allow(ask.id);
    chat.session.refuse(ask.id, "no");
    let end = turn("x", "completed");
    assert_eq!(chat.codex.sent().await, decision(5, "accept"));
    assert_eq!(chat.yes_not_said(ask.id).await, "gone");
    let resolved = json!({ "requestId": 5 });
    chat.codex
        .tells("serverRequest/resolved", "t", resolved)
        .await;
    chat.codex.asks(6, "t").await;
    let resolved = json!({ "requestId": 6 });
    chat.codex
        .tells("serverRequest/resolved", "t", resolved)
        .await;
    let ask = chat.ask().await;
    assert_eq!(chat.next().await, DriverEvent::AskGone(ask.id));
    chat.allow(ask.id);
    assert_eq!(chat.yes_not_said(ask.id).await, "gone");
    chat.codex.tells("turn/completed", "t", end).await;
    assert_eq!(chat.next().await, DriverEvent::ResumeAt("x".into()));
    assert_eq!(chat.ends().await.end, End::Completed);
    chat.codex.is_quiet().await;
    chat.codex.asks(7, "t").await;
    chat.codex
        .tells("warning", "t", json!({ "message": "m" }))
        .await;
    assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
    assert_eq!(chat.codex.sent().await, decision(7, "decline"));
}

#[tokio::test]
async fn an_edit_that_no_card_showed_in_full_is_told_no() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let method = "item/fileChange/requestApproval";
    let params = json!({ "threadId": "t", "itemId": "unknown", "grantRoot": "/q" });
    let ask = json!({ "id": 5, "method": method, "params": params });
    chat.codex.says(ask).await;
    let ask = chat.ask().await;
    assert_eq!((ask.kind, ask.allow), (ToolKind::Edit, Allow::No));
    chat.allow(ask.id);
    assert_eq!(chat.codex.sent().await, decision(5, "decline"));
    assert_eq!(chat.yes_not_said(ask.id).await, "told no");
    chat.codex.is_quiet().await;
}

#[tokio::test]
async fn a_yes_that_waits_to_be_sent_is_only_for_what_was_shown() {
    let changes = |line: &str| {
        let diff = format!("@@ -1 +1 @@\n-a\n+{line}\n");
        json!([{ "path": "/q/x", "kind": { "type": "update" }, "diff": diff }])
    };
    let updated = |line| {
        let params = json!({ "itemId": "e", "changes": changes(line) });
        ("item/fileChange/patchUpdated", params)
    };
    let item = json!({ "type": "fileChange", "id": "e", "changes": changes("b") });
    let over = ("item/completed", json!({ "item": item }));
    let places = [1, 8];
    let cases = [
        (updated("b"), Some("accept")),
        (updated("evil"), None),
        (over, Some("decline")),
    ];
    for (places, (meanwhile, heard)) in
        (places.iter()).flat_map(|n| cases.iter().map(move |case| (*n, case.clone())))
    {
        let mut chat = chat_with_queue(Limits::default(), places).await;
        chat.runs("x").await;
        let started = json!({ "item": item });
        chat.codex.tells("item/started", "t", started).await;
        let method = "item/fileChange/requestApproval";
        let params = json!({ "threadId": "t", "itemId": "e" });
        let ask = json!({ "id": 5, "method": method, "params": params });
        chat.codex.says(ask).await;
        assert!(matches!(chat.next().await, DriverEvent::ToolStart(_)));
        let ask = chat.ask().await;
        assert_eq!(ask.allow, Allow::Always);
        let connection = chat.codex.connection.clone();
        tokio::spawn(async move { connection.models().await });
        tokio::task::yield_now().await;
        chat.allow(ask.id);
        tokio::task::yield_now().await;
        let (method, params) = meanwhile;
        chat.codex.tells(method, "t", params).await;
        assert_eq!(chat.codex.sent().await["method"], "model/list");
        if let Some(heard) = heard {
            assert_eq!(chat.codex.sent().await, decision(5, heard));
        }
        chat.codex.is_quiet().await;
        if heard == Some("accept") {
            let more = timeout(Duration::from_millis(50), chat.session.next()).await;
            assert!(more.is_err(), "{more:?}");
            continue;
        }
        let told = if heard.is_some() { "told no" } else { "gone" };
        assert_eq!(chat.yes_not_said(ask.id).await, told);
        if heard.is_none() {
            let again = chat.ask().await;
            assert_eq!(again.files[0].hunks[0].lines, ["-a", "+evil"]);
            assert_eq!((again.allow, again.tool_id), (ask.allow, ask.tool_id));
            chat.allow(again.id);
            assert_eq!(chat.codex.sent().await, decision(5, "accept"));
        }
    }
}

#[tokio::test]
async fn a_no_finds_its_way_past_a_full_queue() {
    let limits = Limits {
        request: Duration::from_millis(50),
        ..Limits::default()
    };
    let mut chat = chat_with_queue(limits, 1).await;
    chat.runs("x").await;
    for (id, yes) in [(5, false), (6, true)] {
        chat.codex.asks(id, "t").await;
        let ask = chat.ask().await.id;
        let connection = chat.codex.connection.clone();
        tokio::spawn(async move { connection.models().await });
        tokio::task::yield_now().await;
        if yes {
            chat.allow(ask);
            assert_eq!(chat.yes_not_said(ask).await, "told no");
        } else {
            chat.deny(ask, No::Plain);
        }
        assert_eq!(chat.codex.beside().await, decision(id, "decline"));
        assert_eq!(chat.codex.sent().await["method"], "model/list");
    }
}

#[tokio::test]
async fn words_for_a_user_who_is_away_are_no_yes() {
    let limits = Limits {
        request: Duration::from_millis(50),
        ..Limits::default()
    };
    let mut chat = chat_with_queue(limits, 1).await;
    chat.runs("x").await;
    let ask = chat.asks_two(5).await.id;
    let connection = chat.codex.connection.clone();
    tokio::spawn(async move { connection.models().await });
    tokio::task::yield_now().await;
    chat.deny(ask, No::Away);
    let next = chat.next().await;
    assert!(
        matches!(&next, DriverEvent::Warning(why) if why.contains("told no")),
        "{next:?}"
    );
    let none = json!({ "id": 5, "result": { "answers": {} } });
    assert_eq!(chat.codex.beside().await, none);
    assert_eq!(chat.codex.sent().await["method"], "model/list");
    let mut chat = chat_with_queue(Limits::default(), 1).await;
    chat.runs("x").await;
    let ask = chat.asks_two(6).await.id;
    let connection = chat.codex.connection.clone();
    tokio::spawn(async move { connection.models().await });
    tokio::task::yield_now().await;
    chat.deny(ask, No::Away);
    tokio::task::yield_now().await;
    let end = chat.resolved(6).await;
    assert_eq!(
        (end.stopped, &end.output[..]),
        (Some(ToolStop::DuringRun), "")
    );
    assert_eq!(chat.codex.sent().await["method"], "model/list");
    chat.codex.is_quiet().await;
    let more = timeout(Duration::from_millis(100), chat.session.next()).await;
    assert!(more.is_err(), "{more:?}");
}

#[tokio::test]
async fn an_edit_that_changes_is_asked_again() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let changes = |line: &str| json!([{ "path": "/q/x", "kind": { "type": "add" }, "diff": format!("{line}\n") }]);
    let item = json!({ "type": "fileChange", "id": "e", "changes": changes("a") });
    let started = json!({ "item": item });
    chat.codex.tells("item/started", "t", started).await;
    let method = "item/fileChange/requestApproval";
    let params = json!({ "threadId": "t", "itemId": "e" });
    let ask = json!({ "id": 5, "method": method, "params": params });
    chat.codex.says(ask).await;
    assert!(matches!(chat.next().await, DriverEvent::ToolStart(_)));
    let mut shown = chat.ask().await;
    for line in ["b", "c"] {
        let params = json!({ "itemId": "e", "changes": changes(line) });
        chat.codex
            .tells("item/fileChange/patchUpdated", "t", params)
            .await;
        assert_eq!(chat.next().await, DriverEvent::AskGone(shown.id));
        chat.allow(shown.id);
        assert_eq!(chat.yes_not_said(shown.id).await, "gone");
        shown = chat.ask().await;
        assert_eq!(shown.files[0].hunks[0].lines, [format!("+{line}")]);
    }
    chat.codex.is_quiet().await;
    chat.allow(shown.id);
    assert_eq!(chat.codex.sent().await, decision(5, "accept"));
    let params = json!({ "itemId": "e", "changes": changes("d") });
    chat.codex
        .tells("item/fileChange/patchUpdated", "t", params)
        .await;
    chat.codex
        .tells("warning", "t", json!({ "message": "m" }))
        .await;
    assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
    chat.codex.is_quiet().await;
}

#[tokio::test]
async fn codex_is_not_told_to_do_something_else_than_it_asked() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.codex.asks(5, "t").await;
    let ask = chat.ask().await.id;
    let input = Some(json!({ "command": "pwd" }));
    chat.session
        .answer(Verdict::for_test(ask, Say::Allow { input }));
    assert_eq!(chat.codex.sent().await, decision(5, "decline"));
    assert_eq!(chat.yes_not_said(ask).await, "told no");
}

#[tokio::test]
async fn a_question_gets_what_the_user_picked_or_a_no() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let none = json!({ "answers": {} });
    let two = json!({ "a": { "answers": ["A"] }, "b": { "answers": ["A"] } });
    let answers = |answers: Value| Say::Allow {
        input: Some(json!({ "answers": answers })),
    };
    for (say, heard, warned, kept) in [
        (
            answers(json!({ "Which?": "A", "Which? (2)": "A" })),
            json!({ "answers": two }),
            false,
            r#""Which?"="A", "Which? (2)"="A""#,
        ),
        (
            answers(json!({ "Which?": "A" })),
            none.clone(),
            true,
            "declined",
        ),
        (Say::Allow { input: None }, none.clone(), true, "declined"),
        (Say::Deny(No::Unanswered), none.clone(), false, "declined"),
        (
            Say::Deny(No::Away),
            json!({ "answers": {
                "a": { "answers": [AWAY] }, "b": { "answers": [AWAY] } } }),
            false,
            AWAY,
        ),
    ] {
        let ask = chat.asks_two(5).await;
        assert_eq!(ask.allow, Allow::Once);
        chat.session.answer(Verdict::for_test(ask.id, say));
        if warned {
            assert_eq!(chat.yes_not_said(ask.id).await, "told no");
        }
        let sent = chat.codex.sent().await;
        assert_eq!(sent, json!({ "id": 5, "result": heard }));
        chat.codex.is_quiet().await;
        let end = chat.resolved(5).await;
        assert_eq!((end.id, &end.output[..]), ("i".into(), kept));
        assert_eq!(end.is_error, kept == "declined");
    }
}

#[tokio::test]
async fn a_deny_with_words_steers_them_in() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    for (no, text) in [
        (
            No::Because("use pnpm".into()),
            "The user said no to that: use pnpm",
        ),
        (
            No::PutOff,
            "The user put off that: go on without it for now",
        ),
    ] {
        chat.codex.asks(5, "t").await;
        let ask = chat.ask().await.id;
        chat.deny(ask, no);
        assert!(
            timeout(Duration::from_millis(20), chat.session.next())
                .await
                .is_err()
        );
        assert_eq!(chat.codex.sent().await, decision(5, "decline"));
        let reply = json!({ "result": { "turnId": "x" } });
        let steer = chat.codex.serves("turn/steer", reply).await;
        assert_eq!(
            (&steer["threadId"], &steer["expectedTurnId"]),
            (&json!("t"), &json!("x"))
        );
        assert_eq!(steer["input"][0]["text"], text);
        assert_eq!(steer["input"].as_array().unwrap().len(), 1);
    }
    chat.codex.asks(6, "t").await;
    let ask = chat.ask().await.id;
    chat.deny(ask, No::Because("no".into()));
    assert!(
        timeout(Duration::from_millis(20), chat.session.next())
            .await
            .is_err()
    );
    assert_eq!(chat.codex.sent().await, decision(6, "decline"));
    let refused = json!({ "error": { "code": -32600, "message": "no active turn" } });
    chat.codex.serves("turn/steer", refused).await;
    assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
    chat.codex.is_quiet().await;
}

#[tokio::test]
async fn words_with_a_no_wait_until_codex_has_named_the_turn() {
    let mut chat = chat(Limits::default()).await;
    chat.send("hi").unwrap();
    let start = chat.codex.sent().await;
    assert_eq!(start["method"], "turn/start");
    chat.codex.asks(5, "t").await;
    let ask = chat.ask().await.id;
    chat.deny(ask, No::Because("use pnpm".into()));
    assert!(
        timeout(Duration::from_millis(20), chat.session.next())
            .await
            .is_err()
    );
    assert_eq!(chat.codex.sent().await, decision(5, "decline"));
    chat.codex.is_quiet().await;
    let named = json!({ "id": start["id"], "result": { "turn": { "id": "x" } } });
    chat.codex.says(named).await;
    let session_id = "t".to_owned();
    assert_eq!(chat.next().await, DriverEvent::Opened { session_id });
    let reply = json!({ "result": { "turnId": "x" } });
    let steer = chat.codex.serves("turn/steer", reply).await;
    assert_eq!(steer["expectedTurnId"], "x");
    assert_eq!(
        steer["input"][0]["text"],
        "The user said no to that: use pnpm"
    );
}

#[tokio::test]
async fn a_plain_deny_sends_no_steer() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    for no in [No::Plain, No::TimedOut] {
        chat.codex.asks(5, "t").await;
        let ask = chat.ask().await.id;
        chat.deny(ask, no);
        assert!(
            timeout(Duration::from_millis(20), chat.session.next())
                .await
                .is_err()
        );
        assert_eq!(chat.codex.sent().await, decision(5, "decline"));
        chat.codex.is_quiet().await;
    }
}

#[tokio::test]
async fn compact_is_no_message() {
    let mut chat = chat(Limits::default()).await;
    chat.setup.model = Some("other".into());
    chat.send(" /compact ").unwrap();
    let params = chat.codex.serves("thread/compact/start", done()).await;
    assert_eq!(params, json!({ "threadId": "t" }));
    chat.codex.tells("turn/started", "t", turn("c", "")).await;
    let session_id = "t".to_owned();
    assert_eq!(chat.next().await, DriverEvent::Opened { session_id });
    assert_eq!(chat.next().await, DriverEvent::Model("m".into()));
    assert!(chat.send("too early").is_err());
    let end = turn("c", "completed");
    chat.codex.tells("turn/completed", "t", end).await;
    let end = loop {
        match chat.next().await {
            DriverEvent::TurnEnd(end) => break end,
            DriverEvent::ResumeAt(at) => assert_eq!(at, "c"),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(end.end, End::Completed);
    chat.send("/compact now").unwrap();
    let params = chat.codex.serves("turn/start", done()).await;
    assert_eq!(params["input"][0]["text"], "/compact now");
}

#[tokio::test]
async fn a_compaction_that_is_refused_ends_its_turn() {
    let mut chat = chat(Limits::default()).await;
    chat.send("/compact").unwrap();
    let refused = json!({ "error": { "code": -32600, "message": "nothing to compact" } });
    assert!(
        timeout(Duration::from_millis(20), chat.session.next())
            .await
            .is_err()
    );
    chat.codex.serves("thread/compact/start", refused).await;
    let end = chat.ends().await;
    assert!(failed_because(&end).contains("nothing to compact"));
    chat.runs("x").await;
}

#[tokio::test]
async fn the_whole_plan_comes_each_time() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let step = |step, status| json!({ "step": step, "status": status });
    let plan = json!({ "turnId": "x", "explanation": null, "plan": [
        step("look", "completed"), step("write", "inProgress"),
        step("test", "pending"), step("ship", "someday"),
    ]});
    chat.codex.tells("turn/plan/updated", "t", plan).await;
    let DriverEvent::Plan(steps) = chat.next().await else {
        panic!("no plan");
    };
    let steps: Vec<_> = steps.iter().map(|s| (&s.text[..], s.status)).collect();
    use TaskStatus::*;
    assert_eq!(
        steps,
        [
            ("look", Completed),
            ("write", InProgress),
            ("test", Pending),
            ("ship", Pending)
        ]
    );
    let empty = json!({ "turnId": "x", "plan": [] });
    chat.codex.tells("turn/plan/updated", "t", empty).await;
    assert_eq!(chat.next().await, DriverEvent::Plan(vec![]));
}

#[tokio::test]
async fn changed_rights_stop_the_turn() {
    let with = |key: &str, value: Value| {
        let mut settings = settings_of(Access::Auto);
        settings[key] = value;
        settings
    };
    for (settings, says) in [
        (settings_of(Access::Bypass), "dangerFullAccess"),
        (settings_of(Access::Aside), "readOnly"),
        (with("cwd", json!("/")), r#"it works in "/""#),
        (Value::Null, "its sandbox is null"),
        (json!("workspaceWrite"), "its sandbox is null"),
    ] {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        chat.codex.asks(5, "t").await;
        let ask = chat.ask().await.id;
        chat.now_has("t", settings).await;
        let end = chat.ends().await;
        let why = failed_because(&end);
        assert!(
            why.starts_with("Codex changed this chat's rights: "),
            "{why}"
        );
        assert!(why.contains(says), "{why}");
        chat.allow(ask);
        assert_eq!(chat.yes_not_said(ask).await, "gone");
        let stop = chat.codex.serves("turn/interrupt", done()).await;
        assert_eq!(
            (&stop["threadId"], &stop["turnId"]),
            (&json!("t"), &json!("x"))
        );
        assert_eq!(chat.codex.refusals(), [5]);
        chat.is_given_up().await;
    }
}

#[tokio::test]
async fn changed_rights_stop_a_turn_that_only_starts() {
    let mut chat = chat(Limits::default()).await;
    chat.send("hi").unwrap();
    assert_eq!(chat.codex.sent().await["method"], "turn/start");
    chat.now_has("t", settings_of(Access::Bypass)).await;
    assert!(failed_because(&chat.ends().await).contains("rights"));
    chat.codex.tells("turn/started", "t", turn("x", "")).await;
    let stop = chat.codex.serves("turn/interrupt", done()).await;
    assert_eq!(stop["turnId"], "x");
    chat.is_given_up().await;
}

#[tokio::test]
async fn after_changed_rights_nothing_is_sent() {
    let mut chat = chat(Limits::default()).await;
    chat.now_has("t", settings_of(Access::Bypass)).await;
    assert!(chat.send("hi").is_err());
    chat.is_given_up().await;
}

#[tokio::test]
async fn a_reviewer_that_is_not_the_user_stops_the_turn() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let mut settings = settings_of(Access::Auto);
    settings["approvalsReviewer"] = json!("auto_review");
    chat.now_has("t", settings).await;
    let end = chat.ends().await;
    let why = failed_because(&end);
    assert!(why.contains("the user does not decide its asks"), "{why}");
}

#[tokio::test]
async fn the_same_rights_do_nothing() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/codex/");
    for recording in ["subagent-question", "resume-badmodel"] {
        let all = std::fs::read_to_string(format!("{folder}{recording}.jsonl")).unwrap();
        let line = (all.lines()).find(|l| l.contains("thread/settings/updated"));
        let line = line.unwrap().replace("/tmp/clerse-fixture/repo", "/p");
        let mut line: Value = serde_json::from_str(&line).unwrap();
        let settings = line["msg"]["params"]["threadSettings"].take();
        assert!(settings.is_object(), "{recording}");
        chat.now_has("t", settings).await;
    }
    let end = turn("x", "completed");
    chat.codex.tells("turn/completed", "t", end).await;
    while !matches!(chat.next().await, DriverEvent::TurnEnd(e) if e.end == End::Completed) {}
    chat.runs("y").await;
}

#[tokio::test]
async fn a_subagents_rights_are_watched_too() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let child = json!({ "item": { "type": "subAgentActivity", "id": "a",
        "agentThreadId": "c", "kind": "started" } });
    chat.codex.tells("item/started", "t", child).await;
    for less in [Access::Auto, Access::Aside] {
        chat.now_has("c", settings_of(less)).await;
    }
    let quiet = async { while !matches!(chat.next().await, DriverEvent::TurnEnd(_)) {} };
    assert!(timeout(Duration::from_millis(50), quiet).await.is_err());
    chat.now_has("c", settings_of(Access::Bypass)).await;
    assert!(failed_because(&chat.ends().await).contains("dangerFullAccess"));
}

#[tokio::test]
async fn stop_with_an_open_ask_sends_no_answer() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.codex.asks(5, "t").await;
    let ask = chat.ask().await.id;
    chat.session.interrupt();
    chat.allow(ask);
    chat.session.refuse(ask, "stopped");
    chat.codex.asks(6, "t").await;
    chat.codex.serves("turn/interrupt", done()).await;
    chat.codex.is_quiet().await;
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    assert_eq!(chat.yes_not_said(ask).await, "gone");
    assert_eq!(chat.next().await, DriverEvent::AskGone(ask));
    while !matches!(chat.next().await, DriverEvent::TurnEnd(_)) {}
    let mut refused = chat.codex.refusals();
    refused.sort_by_key(Value::as_i64);
    assert_eq!(refused, [5, 6]);
    chat.runs("y").await;
    chat.codex.asks(7, "t").await;
    let ask = chat.ask().await.id;
    chat.allow(ask);
    assert_eq!(chat.codex.sent().await, decision(7, "accept"));
}

#[tokio::test]
async fn a_stop_ends_the_turn_and_keeps_the_thread() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    assert!(matches!(chat.session.interrupt(), Stop::Asked(_)));
    let stopped = chat.codex.serves("turn/interrupt", done()).await;
    assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    assert_eq!(chat.next().await, DriverEvent::ResumeAt("x".into()));
    assert_eq!(chat.ends().await.end, End::Interrupted);
    chat.runs("y").await;
    chat.session.kill();
    let gone = timeout(SOON, chat.session.next()).await.unwrap();
    assert_eq!(gone.unwrap_err().reason, EndReason::Crashed);
    assert!(chat.send("more").is_err());
    assert_eq!(chat.codex.connection.ended(), None, "others live there");
}

#[tokio::test]
async fn a_stop_waits_until_the_turn_runs() {
    let mut chat = chat(Limits::default()).await;
    chat.send("hi").unwrap();
    let sent = chat.codex.sent().await;
    assert!(matches!(chat.session.interrupt(), Stop::Asked(_)));
    chat.codex.is_quiet().await;
    let reply = json!({ "id": sent["id"], "result": { "turn": { "id": "x" } } });
    chat.codex.says(reply).await;
    assert!(matches!(chat.next().await, DriverEvent::Opened { .. }));
    chat.codex.is_quiet().await;
    chat.codex.tells("turn/started", "t", turn("x", "")).await;
    chat.session.read_all();
    let stopped = chat.codex.serves("turn/interrupt", done()).await;
    assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    loop {
        if let DriverEvent::TurnEnd(end) = chat.next().await {
            assert_eq!(end.end, End::Interrupted);
            break;
        }
    }
    chat.codex.is_quiet().await;
    chat.runs("y").await;
    chat.codex.is_quiet().await;
}

#[tokio::test]
async fn an_old_stop_without_a_reply_does_not_end_the_process() {
    let limits = Limits {
        stop: Duration::from_millis(50),
        ..Limits::default()
    };
    let mut chat = chat(limits).await;
    chat.runs("x").await;
    chat.session.interrupt();
    assert_eq!(chat.codex.sent().await["method"], "turn/interrupt");
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    assert_eq!(chat.next().await, DriverEvent::ResumeAt("x".into()));
    assert_eq!(chat.ends().await.end, End::Interrupted);
    chat.runs("y").await;
    let more = timeout(Duration::from_millis(100), chat.session.next()).await;
    assert!(more.is_err(), "of no interest any more: {more:?}");
    chat.session.interrupt();
    chat.codex.serves("turn/interrupt", done()).await;
    chat.session.kill();
    let gone = timeout(SOON, chat.session.next()).await.expect("at once");
    assert_eq!(gone.unwrap_err().reason, EndReason::Crashed);
}

#[tokio::test]
async fn a_stop_that_is_still_on_its_way_arrives_and_ends_one_thread_only() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.session.interrupt();
    tokio::task::yield_now().await;
    chat.session.kill();
    let gone = timeout(SOON, chat.session.next()).await.expect("at once");
    assert_eq!(gone.unwrap_err().reason, EndReason::Crashed);
    drop(chat.session);
    let stopped = chat.codex.serves("turn/interrupt", done()).await;
    assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
}

fn refusal() -> Value {
    json!({ "error": { "code": -32001, "message": "overloaded" } })
}

#[tokio::test]
async fn a_refused_stop_is_asked_again() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.session.interrupt();
    let first = chat.codex.serves("turn/interrupt", refusal()).await;
    assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
    let again = chat.codex.serves("turn/interrupt", done()).await;
    assert_eq!(first, again);
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    assert_eq!(chat.next().await, DriverEvent::ResumeAt("x".into()));
    assert_eq!(chat.ends().await.end, End::Interrupted);
    let more = timeout(Duration::from_millis(1500), chat.codex.sent()).await;
    assert!(more.is_err(), "the turn is over: {more:?}");
}

#[tokio::test]
async fn a_turn_that_did_not_stop_is_said_to_run_and_is_stopped_later() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.session.interrupt();
    chat.codex.serves("turn/interrupt", refusal()).await;
    assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
    chat.session.kill();
    assert!(timeout(SOON, chat.session.next()).await.unwrap().is_err());
    assert!(chat.session.may_run().is_some());
    drop(chat.session);
    for reply in [refusal(), done()] {
        let stopped = chat.codex.serves("turn/interrupt", reply).await;
        assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
    }
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    chat.codex.serves("thread/unsubscribe", done()).await;
}

#[tokio::test]
async fn a_turn_that_ended_in_the_last_moment_did_stop() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.session.interrupt();
    chat.codex.serves("turn/interrupt", done()).await;
    let end = turn("x", "interrupted");
    chat.codex.tells("turn/completed", "t", end).await;
    chat.session.kill();
    assert!(timeout(SOON, chat.session.next()).await.unwrap().is_err());
    assert_eq!(chat.session.may_run(), None);
}

#[tokio::test]
async fn a_stopped_message_that_was_not_confirmed_is_not_said_to_be_stopped() {
    let limits = Limits {
        request: Duration::from_millis(50),
        ..Limits::default()
    };
    let mut chat = chat(limits).await;
    chat.send("hi").unwrap();
    assert_eq!(chat.codex.sent().await["method"], "turn/start");
    chat.session.interrupt();
    let end = timeout(Duration::from_millis(200), chat.session.next()).await;
    assert!(end.is_err(), "{end:?}");
    chat.session.kill();
    assert!(timeout(SOON, chat.session.next()).await.unwrap().is_err());
    assert!(chat.session.may_run().is_some());
    chat.codex.tells("turn/started", "t", turn("x", "")).await;
    chat.codex.serves("turn/interrupt", done()).await;
}

#[tokio::test]
async fn the_only_chat_of_a_codex_that_does_not_stop_ends_the_process() {
    let mut chat = chat(Limits::default()).await;
    chat.other = Users::default();
    chat.runs("x").await;
    chat.session.interrupt();
    chat.codex.serves("turn/interrupt", refusal()).await;
    assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
    chat.session.kill();
    let gone = timeout(Duration::from_millis(50), chat.session.next()).await;
    assert!(gone.is_err(), "{gone:?}");
}

#[tokio::test]
async fn a_thread_that_works_by_itself_takes_no_message() {
    let mut chat = chat(Limits::default()).await;
    chat.codex.tells("turn/started", "t", turn("x", "")).await;
    assert!(chat.send("hi").is_err());
    assert_eq!(chat.next().await, DriverEvent::SelfTurn);
}

#[test]
fn a_message_is_its_images_and_one_text() {
    let dir = tempfile::tempdir().unwrap();
    let attachment = |kind, name: &str, data: &str| AttachmentInput {
        kind,
        name: name.into(),
        media_type: (kind == AttachmentKind::Image).then(|| "image/png".into()),
        data: data.into(),
        upload: None,
    };
    let prompt = Prompt {
        text: PromptText::own("look"),
        attachments: vec![
            attachment(AttachmentKind::Note, "n", "note"),
            attachment(AttachmentKind::Image, "i", "aGk="),
        ],
    };
    let images = Images::write(dir.path(), &prompt.attachments).unwrap();
    let path = images.paths()[0].clone();
    let text = "<attachment kind=\"note\" name=\"n\">\nnote\n</attachment>\n\nlook";
    let expected = [
        Input::LocalImage { path },
        Input::Text { text: text.into() },
    ];
    assert_eq!(input(&prompt, &images), expected);

    let text = "This message is not from the user:\n\nlook at @/x/y";
    let theirs = Prompt {
        text: PromptText::foreign(text),
        attachments: vec![],
    };
    let none = Images::write(dir.path(), &[]).unwrap();
    let expected = [Input::Text { text: text.into() }];
    assert_eq!(input(&theirs, &none), expected, "nothing is added");
}

#[test]
fn a_message_of_only_an_image_has_no_text() {
    let dir = tempfile::tempdir().unwrap();
    let image = AttachmentInput {
        kind: AttachmentKind::Image,
        name: "i".into(),
        media_type: Some("image/png".into()),
        data: "aGk=".into(),
        upload: None,
    };
    let prompt = Prompt {
        text: PromptText::own(""),
        attachments: vec![image],
    };
    let images = Images::write(dir.path(), &prompt.attachments).unwrap();
    let path = images.paths()[0].clone();
    assert_eq!(input(&prompt, &images), [Input::LocalImage { path }]);
}

#[tokio::test]
async fn a_signed_out_codex_says_which_command_helps() {
    let failure = Failure {
        kind: FailureKind::SignedOut,
        message: Why::Theirs("401".into()),
    };
    let chat = chat(Limits::default()).await;
    let (said, log) = text_and_log(&chat.session.app, &chat.setup.cli, &failure);
    let line = "Codex is signed out. Run `env -u CODEX_HOME codex login` in a terminal";
    assert_eq!((&said[..], log), (line, None));
}

#[tokio::test]
async fn a_chat_that_is_being_opened_is_one_of_its_process() {
    let mut chat = chat(Limits::default()).await;
    let (app, connection) = (chat.session.app.clone(), chat.codex.connection.clone());
    let options = ThreadOptions {
        cwd: "/p".into(),
        also_in: vec![],
        model: None,
        effort: None,
        access: Access::Auto,
        config: Default::default(),
    };
    let users = std::mem::take(&mut chat.other);
    assert_eq!(users.sessions(1), 1);
    let (origin, setup) = (Origin::New, chat.setup.clone());
    let new = Open::New { ephemeral: false };
    let opens = CodexSession::open_in(&app, &setup, &origin, connection, &new, &options);
    let mut opens = pin!(opens);
    tokio::select! {
        _ = &mut opens => panic!("nobody has answered"),
        _ = chat.codex.sent() => {}
    }
    assert_eq!(users.sessions(1), 2);
}

#[tokio::test]
async fn a_fork_that_does_not_know_where_it_goes_on_opens_nothing_and_says_the_session_is_gone() {
    let mut chat = chat(Limits::default()).await;
    let (app, connection) = (chat.session.app.clone(), chat.codex.connection.clone());
    let options = ThreadOptions {
        cwd: "/p".into(),
        also_in: vec![],
        model: None,
        effort: None,
        access: Access::Auto,
        config: Default::default(),
    };
    let origin = Origin::Fork {
        session_id: "x".into(),
        at: None,
        moves: false,
    };
    let fork = Open::Fork {
        thread_id: "x".into(),
        last_turn_id: None,
        ephemeral: false,
        moves: false,
    };
    let opened = CodexSession::open_in(&app, &chat.setup, &origin, connection, &fork, &options);
    match opened.await {
        Err(NotOpen::SessionGone(why)) => assert!(why.contains("not known where"), "{why}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("a session opened"),
    }
    chat.codex.is_quiet().await;
}

fn refuses(words: &str) -> Value {
    json!({ "error": { "code": -32001, "message": words } })
}

#[tokio::test]
async fn a_warning_says_its_kind_and_not_the_words_of_codex() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let words = json!({ "message": "Quittenbaum" });
    chat.codex.tells("warning", "t", words).await;
    let warned = DriverEvent::Warning("Codex warned".into());
    assert_eq!(chat.next().await, warned);
    for (info, kind) in [("serverOverloaded", "Overloaded"), ("new", "Other")] {
        let error = json!({ "message": "Quittenbaum", "additionalDetails": "Quittenbaum",
            "codexErrorInfo": info });
        let again = json!({ "willRetry": true, "error": error });
        chat.codex.tells("error", "t", again).await;
        let warned = DriverEvent::Warning(format!("Codex tries again: {kind}"));
        assert_eq!(chat.next().await, warned);
    }
}

#[tokio::test]
async fn what_codex_refused_is_warned_of_without_its_words() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    chat.codex.asks(5, "t").await;
    let ask = chat.ask().await;
    chat.deny(ask.id, No::Because("no".into()));
    assert_eq!(chat.codex.sent().await["id"], 5);
    chat.codex
        .serves("turn/steer", refuses("Quittenbaum"))
        .await;
    let warned = "Codex did not hear why the user said no: the agent refused turn/steer (-32001)";
    assert_eq!(chat.next().await, DriverEvent::Warning(warned.into()));

    chat.session.interrupt();
    let refusal = refuses("Quittenbaum");
    chat.codex.serves("turn/interrupt", refusal).await;
    let warned = "Codex did not take a Stop: the agent refused turn/interrupt (-32001)";
    assert_eq!(chat.next().await, DriverEvent::Warning(warned.into()));
}

#[tokio::test(start_paused = true)]
async fn a_list_of_commands_that_codex_refused_is_warned_of_without_its_words() {
    let mut chat = chat(Limits::default()).await;
    chat.leaves_one().await;
    let served = chat.codex.serves(LIST, refuses("Quittenbaum"));
    let (_, said) = tokio::join!(served, chat.session.next());
    let warned = "Codex did not say which commands still run: the agent refused \
        thread/backgroundTerminals/list (-32001)";
    assert_eq!(said, Ok(DriverEvent::Warning(warned.into())));
}

async fn logged() -> Vec<String> {
    let line = async {
        loop {
            let said = crate::log::take_said();
            if !said.is_empty() {
                return said;
            }
            tokio::task::yield_now().await;
        }
    };
    timeout(SOON, line).await.expect("a line")
}

#[tokio::test]
async fn what_codex_refused_beside_a_chat_is_logged_without_its_words() {
    let mut chat = chat(Limits::default()).await;
    crate::log::take_said();
    let (app, connection) = (chat.session.app.clone(), chat.codex.connection.clone());
    let launch = super::super::command::Launch::new("codex", &app.data_dir);
    let served = chat.codex.serves("model/list", refuses("Quittenbaum"));
    tokio::join!(app.codex.learn_models(&launch, &connection), served);
    let line =
        "clerse-daemon: the models of Codex are not known: Codex refused model/list (-32001)";
    assert_eq!(logged().await, [line]);

    drop(chat.session);
    let refusal = refuses("Quittenbaum");
    chat.codex.serves("thread/unsubscribe", refusal).await;
    let line = "clerse-daemon: warn: codex: unloading a thread: codex refused \
        thread/unsubscribe (-32001)";
    assert_eq!(logged().await, [line]);
}

#[tokio::test]
async fn a_message_that_codex_refused_is_logged_without_its_words() {
    let mut chat = chat(Limits::default()).await;
    chat.send("hi").unwrap();
    chat.codex
        .serves("turn/start", refuses("Quittenbaum"))
        .await;
    crate::log::take_said();
    let end = chat.ends().await;
    assert!(failed_because(&end).contains("Quittenbaum"));
    assert_eq!(log_of(&end), Some("Codex refused turn/start (-32001)"));
    assert_eq!(crate::log::take_said(), [""; 0]);
}

#[tokio::test]
async fn a_message_that_codex_did_not_confirm_is_logged() {
    let limits = Limits {
        request: Duration::from_millis(100),
        ..Limits::default()
    };
    let mut chat = chat(limits).await;
    chat.send("Quittenbaum").unwrap();
    assert_eq!(chat.codex.sent().await["method"], "turn/start");
    crate::log::take_said();
    let end = chat.ends().await;
    let why = "Codex did not confirm the message in time; it may still run it";
    assert_eq!(log_of(&end), Some(why));
    assert_eq!(crate::log::take_said(), [""; 0]);
}

#[tokio::test]
async fn a_codex_that_fails_without_a_reason_is_logged() {
    let silent = "Codex failed and did not say why";
    for (error, shown, log) in [
        (Value::Null, silent, Some(silent)),
        (json!({ "message": "" }), silent, Some(silent)),
        (json!({ "message": "Quittenbaum" }), "Quittenbaum", None),
    ] {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let mut end = turn("x", "failed");
        end["turn"]["error"] = error;
        crate::log::take_said();
        chat.codex.tells("turn/completed", "t", end).await;
        let end = chat.ends().await;
        assert_eq!((failed_because(&end), log_of(&end)), (shown, log));
        assert_eq!(crate::log::take_said(), [""; 0]);
    }
}

#[tokio::test]
async fn changed_rights_are_logged_without_what_codex_sent() {
    let mut settings = settings_of(Access::Auto);
    settings["cwd"] = json!("/Quittenbaum");
    for runs in [true, false] {
        let mut chat = chat(Limits::default()).await;
        if runs {
            chat.runs("x").await;
        }
        crate::log::take_said();
        chat.now_has("t", settings.clone()).await;
        if runs {
            let end = chat.ends().await;
            assert!(failed_because(&end).contains("Quittenbaum"));
            assert_eq!(log_of(&end), Some("Codex changed this chat's rights"));
        }
        let gone = timeout(SOON, chat.session.next()).await.expect("an end");
        let gone = gone.unwrap_err();
        assert!(gone.message.contains("Quittenbaum"), "{gone:?}");
        assert_eq!(gone.for_log(), "CliError: Codex changed this chat's rights");
        assert_eq!(crate::log::take_said(), [""; 0]);
    }
}

#[tokio::test]
async fn a_codex_that_ends_in_a_chat_says_its_status_to_the_log() {
    let mut chat = chat(Limits::default()).await;
    chat.runs("x").await;
    let exit = Exit {
        status: "signal: 9 (SIGKILL)".into(),
        stderr_tail: "Quittenbaum".into(),
        asked: false,
    };
    chat.session.over(ThreadEnd::Closed(exit));
    let gone = chat.session.gone.clone().unwrap();
    assert!(gone.message.contains("Quittenbaum"), "{gone:?}");
    assert_eq!(gone.for_log(), "Crashed: Codex ended (signal: 9 (SIGKILL))");
}

fn beside(works_in: &std::path::Path, others: &[&std::path::Path]) -> Folders {
    Folders {
        others: others.iter().map(|other| Folder::unread(other)).collect(),
        ..Folders::unread(works_in)
    }
}

#[test]
fn each_folder_is_named_once_and_one_that_codex_cannot_be_told_stops_the_start() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let odd = std::ffi::OsStr::from_bytes(b"od\xffd");
    let [works_in, a, gone, odd] =
        ["p".as_ref(), "a".as_ref(), "gone".as_ref(), odd].map(|name| dir.path().join(name));
    for there in [&works_in, &a, &odd] {
        std::fs::create_dir(there).unwrap();
    }
    let named = beside(&works_in, &[&a, &works_in, &a]).also_in(Driver::Codex);
    assert_eq!(named, Ok(vec![a.display().to_string()]));
    for (folder, says) in [(&odd, "is not UTF-8"), (&gone, "gone")] {
        let why = (beside(&works_in, &[&a, folder]).also_in(Driver::Codex)).unwrap_err();
        assert_eq!(why.reason, EndReason::SpawnFailed);
        assert!(why.message.contains(says), "{}", why.message);
    }
}

#[tokio::test]
async fn long_rules_are_cut_where_codex_would_cut_them_and_say_so() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("AGENTS.md");
    let mut chat = chat(Limits::default()).await;
    chat.setup.folders.clerse = Some(Folder::unread(home.path()));
    let most = 32 * 1024;
    let mark = "\n[truncated by clerse]";
    for (rules, told) in [
        ("x".repeat(most), "x".repeat(most)),
        (
            "x".repeat(most + 1),
            format!("{}{mark}", "x".repeat(most - mark.len())),
        ),
        (
            format!("x{}", "é".repeat(most)),
            format!("x{}{mark}", "é".repeat((most - mark.len() - 1) / 2)),
        ),
    ] {
        std::fs::write(&file, rules).unwrap();
        chat.send("hi").unwrap();
        let params = chat.codex.serves("thread/inject_items", done()).await;
        let content = &params["items"][0]["content"];
        assert!(content[0]["text"] == told, "{} bytes", told.len());
        let refused = refuses("no");
        chat.codex.serves("turn/start", refused).await;
        chat.ends().await;
    }
}

#[tokio::test]
async fn rules_that_codex_does_not_answer_for_send_nothing_and_are_told_again() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("AGENTS.md"), "be kind").unwrap();
    let limits = Limits {
        request: Duration::from_millis(100),
        ..Limits::default()
    };
    let mut chat = chat(limits).await;
    chat.setup.folders.clerse = Some(Folder::unread(home.path()));
    chat.send("hi").unwrap();
    let end = chat.ends().await;
    let says = "nothing was sent: Codex did not answer thread/inject_items in time";
    assert!(failed_because(&end).ends_with(says), "{end:?}");
    assert_eq!(chat.codex.sent().await["method"], "thread/inject_items");
    chat.codex.is_quiet().await;
    chat.send("again").unwrap();
    let told = chat.codex.serves("thread/inject_items", done()).await;
    assert_eq!(told["items"][0]["content"][0]["text"], "be kind");
    chat.codex.serves("turn/start", refuses("no")).await;
    chat.ends().await;
    chat.runs("x").await;
}

#[tokio::test]
async fn an_agent_that_compacts_its_own_thread_takes_no_rules_from_the_chat() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("AGENTS.md"), "be kind").unwrap();
    let compaction = json!({ "item": { "type": "contextCompaction", "id": "z" } });
    for (thread, next) in [("c", "turn/start"), ("t", "thread/inject_items")] {
        let mut chat = chat(Limits::default()).await;
        chat.setup.folders.clerse = Some(Folder::unread(home.path()));
        chat.send("hi").unwrap();
        chat.codex.serves("thread/inject_items", done()).await;
        let reply = json!({ "result": { "turn": { "id": "x" } } });
        chat.codex.serves("turn/start", reply).await;
        chat.codex.tells("turn/started", "t", turn("x", "")).await;
        let agent = json!({ "item": { "type": "subAgentActivity", "agentThreadId": "c",
            "kind": "started" } });
        chat.codex.tells("item/started", "t", agent).await;
        let method = "item/completed";
        chat.codex.tells(method, thread, compaction.clone()).await;
        let end = turn("x", "completed");
        chat.codex.tells("turn/completed", "t", end).await;
        while !matches!(chat.next().await, DriverEvent::TurnEnd(_)) {}
        chat.send("again").unwrap();
        assert_eq!(chat.codex.sent().await["method"], next, "of {thread}");
    }
}

#[tokio::test]
async fn what_cannot_be_handed_to_codex_is_logged_without_its_details() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("AGENTS.md")).unwrap();
    let image = AttachmentInput {
        kind: AttachmentKind::Image,
        name: "Quittenbaum".into(),
        media_type: Some("image/png".into()),
        data: "?".into(),
        upload: None,
    };
    for (attachments, why) in [
        (vec![image], "an image could not be handed to Codex"),
        (vec![], "the project's rules cannot be read"),
    ] {
        let mut chat = chat(Limits::default()).await;
        chat.setup.folders.clerse = Some(Folder::unread(home.path()));
        let prompt = Prompt {
            text: PromptText::own("hi"),
            attachments,
        };
        crate::log::take_said();
        chat.session.send(&prompt, &chat.setup).unwrap();
        assert_eq!(log_of(&chat.ends().await), Some(why));
        assert_eq!(crate::log::take_said(), [""; 0]);
    }
}

#[tokio::test]
async fn a_codex_conversation_that_clerse_ended_says_so_in_the_log() {
    let mut chat = chat(Limits::default()).await;
    chat.session.kill();
    let gone = chat.session.next().await.unwrap_err();
    let log = "Crashed: this Codex conversation was ended";
    assert_eq!(gone.for_log(), log);
}
