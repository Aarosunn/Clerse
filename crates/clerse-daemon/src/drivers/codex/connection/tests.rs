use super::super::session::Session;
use super::super::translate::{Event, Translator};
use super::super::wire::{Access, Granted, Item, Open, ThreadOptions, Turn, parse_line};
use super::*;
use crate::drivers::rpc::inbox::Patience;
use crate::drivers::rpc::inbox::inbox;
use crate::drivers::rpc::link::{self, Lines, Peer};
use crate::drivers::rpc::message::NOT_SERVED;
use crate::drivers::rpc::message::REFUSED;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio::time::timeout;

#[tokio::test]
async fn a_huge_line_is_not_lost_when_it_matters() {
    let mut codex = play(Limits::default(), 8);
    let mut events = codex.opens("t").await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    let long = "x".repeat(500);
    let ask = format!(r#"{{"method":"item/x/requestApproval","id":3,"params":{{"a":"{long}"}}}}"#);
    let text = format!(r#"{{"method":"item/completed","params":{{"threadId":"t","a":"{long}"}}}}"#);
    let end = format!(
        r#"{{"method":"turn/completed","params":{{"threadId":"t","turn":{{"id":"x","items":["{long}"]}}}}}}"#
    );
    let lines = [ask, text, end].join("\n");
    let (mut stdin, stdout) = tokio::io::duplex(64);
    let read = link::read_lines(stdout, 200, codex.connection.shared.clone());
    let write = async move { stdin.write_all(lines.as_bytes()).await.unwrap() };
    tokio::join!(read, write);
    assert_eq!(codex.refusals(), [json!(3)]);
    let started = timeout(SOON, events.next()).await.unwrap().unwrap();
    assert!(matches!(
        started.message,
        Message::Event(ThreadEvent::TurnStarted { .. })
    ));
    let ended = timeout(SOON, events.next()).await.unwrap().unwrap();
    let (end, running) = (Some(Turn::default()), Vec::new());
    assert_eq!(ended.message, Message::TurnOver { end, running });
    assert!(codex.connection.shared.state().turns.is_empty());
}

#[test]
fn the_connection_and_the_translator_have_the_same_turn() {
    let started = |id: &str| ThreadEvent::TurnStarted { turn_id: id.into() };
    let ended = |id: &str| {
        ThreadEvent::TurnCompleted(Turn {
            id: id.into(),
            ..Turn::default()
        })
    };
    let command: Item =
        serde_json::from_value(json!({ "type": "commandExecution", "id": "c" })).unwrap();
    let mut kinds: Vec<_> = ["", "a", "b"]
        .into_iter()
        .flat_map(|id| [started(id), ended(id)])
        .collect();
    kinds.push(ThreadEvent::ItemStarted(command));
    for order in 0..kinds.len().pow(5) {
        let (mut state, mut translator) = (State::default(), Translator::new("t"));
        let mut told = Vec::new();
        for place in 0..5 {
            let event = &kinds[order / kinds.len().pow(place) % kinds.len()];
            told.push(event);
            for message in state.happened("t", event.clone()).messages {
                let thread_id = "t".to_owned();
                translator.push(Routed { thread_id, message }, &mut Default::default());
            }
            let turn = state.turns.get("t").map(|turn| turn.id.as_str());
            let known = translator.turn("t");
            assert_eq!(
                turn.unwrap_or_default(),
                known.unwrap_or_default(),
                "{told:?}"
            );
            assert!(turn.is_some() || known.is_none(), "{told:?}");
        }
    }
}

#[test]
fn the_commands_said_to_run_on_are_the_ones_a_stop_would_end() {
    let line = |method: &str, params: Value| {
        let mut message = json!({ "method": method, "params": params });
        message["params"]["threadId"] = json!("t");
        if method.ends_with("requestApproval") {
            message["id"] = json!(7);
        }
        parse_line(message.to_string().as_bytes())
    };
    let command = |id: &str| {
        let item = json!({ "type": "commandExecution", "id": id, "command": "make" });
        line("item/started", json!({ "item": item }))
    };
    let lines = [
        line("turn/started", json!({ "turn": { "id": "x" } })),
        command("runs"),
        command("asks"),
        line(
            "item/commandExecution/requestApproval",
            json!({ "itemId": "asks", "turnId": "x" }),
        ),
        line(
            "turn/completed",
            json!({ "turn": { "id": "x", "status": "completed" } }),
        ),
    ];
    let (mut state, mut translator) = (State::default(), Translator::new("t"));
    let mut events = VecDeque::new();
    for routed in lines.into_iter().flat_map(|l| state.route(l)) {
        translator.push(routed, &mut events);
    }
    let said: Vec<_> = (events.iter())
        .filter_map(|e| match e {
            Event::LeftRunning { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let left = &state.left_running["t"];
    assert_eq!(said, ["runs"]);
    assert_eq!(
        left.iter().map(|c| &c.item_id).collect::<Vec<_>>(),
        ["runs"]
    );
}

pub(in super::super) struct Played {
    pub connection: Arc<Connection>,
    lines: Lines,
    refused: mpsc::UnboundedReceiver<String>,
}

pub(in super::super) const SOON: Duration = Duration::from_secs(10);

pub(in super::super) fn play(limits: Limits, places: usize) -> Played {
    let (link, written) = Link::new(NAME, false, limits, places);
    let connection = Connection {
        shared: Arc::new(Shared::new(link)),
        process: Running::nothing(),
        users: Users::default(),
    };
    Played {
        connection: Arc::new(connection),
        lines: written.lines,
        refused: written.refusals,
    }
}

impl Played {
    pub(crate) async fn says(&self, message: Value) {
        let line = message.to_string();
        self.connection.shared.receive(line.as_bytes()).await;
    }

    pub(crate) async fn tells(&self, method: &str, thread: &str, mut params: Value) {
        params["threadId"] = json!(thread);
        self.says(json!({ "method": method, "params": params }))
            .await;
    }

    pub(crate) async fn asks(&self, id: i64, thread: &str) {
        let params = json!({ "threadId": thread, "itemId": "i", "command": "ls" });
        let method = "item/commandExecution/requestApproval";
        self.says(json!({ "id": id, "method": method, "params": params }))
            .await;
    }

    pub(crate) async fn sent(&mut self) -> Value {
        let line = timeout(SOON, self.lines.recv()).await.expect("a line");
        serde_json::from_str(&line.unwrap()).unwrap()
    }

    async fn hears(&mut self, answer: impl Future<Output = Result<(), Error>>) -> Value {
        let (said, heard) = tokio::join!(answer, self.sent());
        assert_eq!(said, Ok(()));
        heard
    }

    pub(crate) async fn beside(&mut self) -> Value {
        let line = timeout(SOON, self.refused.recv()).await.expect("a line");
        serde_json::from_str(&line.unwrap()).unwrap()
    }

    pub(crate) async fn serves(&mut self, method: &str, reply: Value) -> Value {
        let sent = self.sent().await;
        assert_eq!(sent["method"], method, "{sent}");
        let mut reply = reply;
        reply["id"] = sent["id"].clone();
        self.says(reply).await;
        sent["params"].clone()
    }

    pub(crate) async fn opens(&mut self, thread: &str) -> ThreadEvents {
        let settings = settings(json!({ "type": "workspaceWrite" }));
        self.opens_as(thread, Access::Auto, settings)
            .await
            .0
            .unwrap()
    }

    async fn opens_as(
        &mut self,
        thread: &str,
        access: Access,
        settings: Value,
    ) -> (Result<ThreadEvents, Error>, Vec<Value>) {
        let options = ThreadOptions {
            cwd: "/p".into(),
            also_in: vec![],
            model: None,
            effort: None,
            access,
            config: Default::default(),
        };
        let shared = &self.connection.shared;
        let new = Open::New { ephemeral: false };
        let open = self.connection.open_thread(&new, &options);
        tokio::pin!(open);
        let mut all = Vec::new();
        loop {
            let line = tokio::select! {
                biased;
                opened = &mut open => return (opened.map(|(_, events)| events), all),
                line = self.lines.recv() => line.unwrap(),
            };
            let sent: Value = serde_json::from_str(&line).unwrap();
            let result = match sent["method"].as_str() {
                Some("thread/start") => json!({ "thread": { "id": thread }, "cwd": "/p" }),
                _ => json!({}),
            };
            let mut lines = vec![json!({ "id": sent["id"], "result": result })];
            if sent["method"] == "thread/settings/update" && !settings.is_null() {
                let params = json!({ "threadId": thread, "threadSettings": settings });
                let method = "thread/settings/updated";
                lines.push(json!({ "method": method, "params": params }));
            }
            if sent["method"] == "thread/start" && access != Access::Aside {
                let settings = settings_of(Access::Aside);
                let params = json!({ "threadId": thread, "threadSettings": settings });
                let method = "thread/settings/updated";
                lines.push(json!({ "method": method, "params": params }));
            }
            for line in lines {
                shared.receive(line.to_string().as_bytes()).await;
            }
            let looks = ["config/read", "mcpServerStatus/list"];
            if !looks.iter().any(|m| sent["method"] == *m) {
                all.push(sent);
            }
        }
    }

    pub(crate) async fn is_quiet(&mut self) {
        let line = timeout(Duration::from_millis(50), self.lines.recv()).await;
        assert!(line.is_err(), "{line:?}");
    }

    pub(crate) fn refusals(&mut self) -> Vec<Value> {
        std::iter::from_fn(|| self.refused.try_recv().ok())
            .map(|l| serde_json::from_str::<Value>(&l).unwrap())
            .inspect(|m| assert!(m["error"]["code"].is_number(), "{m}"))
            .map(|mut m| m["id"].take())
            .collect()
    }
}

pub(in super::super) fn done() -> Value {
    json!({ "result": {} })
}

pub(in super::super) fn settings_of(access: Access) -> Value {
    let (sandbox, approval) = match access {
        Access::Auto => ("workspaceWrite", "on-request"),
        Access::Bypass => ("dangerFullAccess", "never"),
        Access::Aside => ("readOnly", "never"),
    };
    let mut settings = settings(json!({ "type": sandbox }));
    settings["approvalPolicy"] = json!(approval);
    settings
}

fn settings(sandbox: Value) -> Value {
    json!({
        "cwd": "/p",
        "environments": [{ "cwd": "/p", "runtimeWorkspaceRoots": ["/p"] }],
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "sandboxPolicy": sandbox,
    })
}

fn activity(child: &str, kind: &str) -> Value {
    json!({ "item": { "type": "subAgentActivity", "agentThreadId": child, "kind": kind } })
}

async fn ask_of(events: &mut ThreadEvents) -> AskNumber {
    loop {
        let routed = timeout(SOON, events.next()).await.expect("a message");
        if let Message::Ask(ask, _) = routed.unwrap().message {
            return ask;
        }
    }
}

async fn next_end(events: &mut ThreadEvents) -> Message {
    loop {
        let routed = timeout(SOON, events.next()).await.expect("a message");
        match routed.unwrap().message {
            Message::Event(_) => {}
            message => return message,
        }
    }
}

fn command(id: &str, terminal: Option<&str>) -> Value {
    json!({ "item": { "type": "commandExecution", "id": id, "processId": terminal } })
}

pub(in super::super) fn turn(id: &str, status: &str) -> Value {
    json!({ "turn": { "id": id, "status": status } })
}

async fn stopped_turn(codex: &mut Played) -> ThreadEvents {
    let events = codex.opens("t").await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    let old = command("old", Some("1"));
    codex.tells("item/started", "t", old).await;
    codex
        .tells("turn/completed", "t", turn("x", "completed"))
        .await;
    codex.tells("turn/started", "t", turn("y", "")).await;
    let connection = codex.connection.clone();
    let (stopped, asked) = tokio::join!(
        connection.interrupt("t", "y"),
        codex.serves("turn/interrupt", done())
    );
    assert_eq!(stopped, Ok(()));
    assert_eq!(asked, json!({ "threadId": "t", "turnId": "y" }));
    for (id, terminal) in [
        ("approved", None),
        ("named", Some("2")),
        ("over", Some("3")),
    ] {
        codex
            .tells("item/started", "t", command(id, terminal))
            .await;
    }
    codex
        .tells("item/completed", "t", command("over", Some("3")))
        .await;
    codex
        .tells("turn/completed", "t", turn("y", "interrupted"))
        .await;
    events
}

async fn terminated(codex: &mut Played, n: usize) -> Vec<String> {
    let mut ended = Vec::new();
    for _ in 0..n {
        let reply = json!({ "result": { "terminated": true } });
        let method = "thread/backgroundTerminals/terminate";
        let asked = codex.serves(method, reply).await;
        ended.push(asked["processId"].as_str().unwrap().to_owned());
    }
    ended.sort();
    ended
}

#[tokio::test]
async fn a_stop_ends_the_turns_commands_and_no_other() {
    let mut codex = play(Limits::default(), 8);
    let events = stopped_turn(&mut codex).await;
    let list = "thread/backgroundTerminals/list";
    let terminate = "thread/backgroundTerminals/terminate";
    let entry = |item: &str, id: &str| json!({ "itemId": item, "processId": id });
    let page = json!({ "data": [entry("old", "1"), entry("named", "2")], "nextCursor": "c" });
    codex.serves(list, json!({ "result": page })).await;
    let page = json!({ "data": [entry("approved", "9")], "nextCursor": null });
    let asked = codex.serves(list, json!({ "result": page })).await;
    assert_eq!(asked["cursor"], "c");
    let refusal = json!({ "error": { "code": -32600, "message": "no such terminal" } });
    let first = codex.serves(terminate, refusal).await;
    let ended_one = json!({ "result": { "terminated": true } });
    let second = codex.serves(terminate, ended_one).await;
    let mut ended = [first, second].map(|p| p["processId"].as_str().unwrap().to_owned());
    ended.sort();
    assert_eq!(ended, ["2", "9"]);
    codex.is_quiet().await;
    drop(events);
    assert_eq!(terminated(&mut codex, 2).await, ["1", "2"]);
    codex.serves("thread/unsubscribe", done()).await;
    codex.is_quiet().await;
}

#[tokio::test]
async fn a_command_left_running_ends_with_its_chat() {
    let mut codex = play(Limits::default(), 8);
    let events = codex.opens("t").await;
    codex
        .tells("item/started", "t", activity("c", "started"))
        .await;
    for (thread, item, terminal) in [("t", "a", "1"), ("c", "b", "2"), ("t", "over", "3")] {
        let run = command(item, Some(terminal));
        codex.tells("item/started", thread, run).await;
    }
    for thread in ["c", "t"] {
        let end = turn("x", "completed");
        codex.tells("turn/completed", thread, end).await;
    }
    let over = command("over", Some("3"));
    codex.tells("item/completed", "t", over).await;
    codex.tells("turn/started", "t", turn("y", "")).await;
    let run = command("d", Some("4"));
    codex.tells("item/started", "t", run).await;
    codex.is_quiet().await;
    let connection = codex.connection.clone();
    drop(events);
    connection.outlive_commands("t");
    let mut ended = Vec::new();
    for _ in 0..3 {
        let sent = codex.sent().await;
        ended.extend(sent["params"]["processId"].as_str().map(str::to_owned));
        let result = json!({ "terminated": true });
        codex
            .says(json!({ "id": sent["id"], "result": result }))
            .await;
    }
    ended.sort();
    assert_eq!(ended, ["1", "2"]);
    let end = turn("y", "completed");
    codex.tells("turn/completed", "t", end).await;
    assert_eq!(terminated(&mut codex, 1).await, ["4"]);
    codex.serves("thread/unsubscribe", done()).await;
    let only = async {
        while Arc::strong_count(&connection) > 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, only).await.expect("the wait is over");
}

#[tokio::test]
async fn one_command_is_ended_and_no_other() {
    let mut codex = play(Limits::default(), 8);
    let _events = codex.opens("t").await;
    for (item, terminal) in [("a", Some("1")), ("approved", None), ("gone", None)] {
        let run = command(item, terminal);
        codex.tells("item/started", "t", run).await;
    }
    let end = turn("x", "completed");
    codex.tells("turn/completed", "t", end).await;
    let connection = codex.connection.clone();
    let (asked, ended) = tokio::join!(connection.end_command("t", "a"), terminated(&mut codex, 1));
    assert_eq!((asked, ended), (Ok(()), vec!["1".to_owned()]));
    let list = "thread/backgroundTerminals/list";
    let page = json!({ "data": [{ "itemId": "approved", "processId": "9" }] });
    let (asked, ended) = tokio::join!(connection.end_command("t", "approved"), async {
        codex.serves(list, json!({ "result": page })).await;
        terminated(&mut codex, 1).await
    });
    assert_eq!((asked, ended), (Ok(()), vec!["9".to_owned()]));
    let (asked, _) = tokio::join!(
        connection.end_command("t", "gone"),
        codex.serves(list, json!({ "result": page }))
    );
    assert_eq!(asked, Ok(()));
    codex.is_quiet().await;
}

#[tokio::test]
async fn a_codex_that_cannot_end_one_command_ends_all() {
    let list = "thread/backgroundTerminals/list";
    let variant = format!("Invalid request: unknown variant `{list}`, expected one of `x`");
    for (code, message) in [(NOT_SERVED, "?"), (REFUSED, &variant)] {
        let mut codex = play(Limits::default(), 8);
        let mut events = stopped_turn(&mut codex).await;
        let unknown = json!({ "error": { "code": code, "message": message } });
        codex.serves(list, unknown).await;
        let clean = "thread/backgroundTerminals/clean";
        codex.serves(clean, json!({ "result": {} })).await;
        let told = loop {
            match next_end(&mut events).await {
                Message::TurnOver { .. } => {}
                message => break message,
            }
        };
        assert_eq!(told, Message::OthersEnded(1));
    }
}

#[tokio::test]
async fn a_chat_that_does_not_hear_of_a_command_that_runs_on_loses_its_thread() {
    let limits = Limits {
        queue: 3,
        request: Duration::from_millis(200),
        ..Limits::default()
    };
    let mut codex = play(limits, 8);
    let mut events = codex.opens("t").await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    let started = command("c", Some("1"));
    codex.tells("item/started", "t", started).await;
    let end = turn("x", "interrupted");
    codex.tells("turn/completed", "t", end).await;
    let terminate = "thread/backgroundTerminals/terminate";
    let refusal = json!({ "error": { "code": REFUSED, "message": "no" } });
    codex.serves(terminate, refusal).await;
    assert_eq!(terminated(&mut codex, 1).await, ["1"]);
    for _ in 0..3 {
        assert!(events.next().await.is_ok());
    }
    assert_eq!(events.next().await, Err(ThreadEnd::TooSlow));
}

#[tokio::test]
async fn a_list_without_an_end_is_an_error() {
    let mut codex = play(Limits::default(), 8);
    let connection = codex.connection.clone();
    let page = json!({ "result": { "data": [], "nextCursor": "c" } });
    let (listed, ()) = tokio::join!(connection.left_running("t"), async {
        for _ in 0..MAX_PAGES {
            let list = "thread/backgroundTerminals/list";
            codex.serves(list, page.clone()).await;
        }
    });
    assert!(matches!(listed, Err(Error::TooLong { .. })), "{listed:?}");
}

#[tokio::test]
async fn the_chat_hears_of_commands_that_a_stop_did_not_end() {
    let list = "thread/backgroundTerminals/list";
    let terminate = "thread/backgroundTerminals/terminate";
    let mut codex = play(Limits::default(), 8);
    let mut events = codex.opens("t").await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    for (id, terminal) in [
        ("unlisted", None),
        ("refused", Some("1")),
        ("absent", Some("2")),
        ("ended", Some("3")),
        ("late", Some("4")),
    ] {
        let started = command(id, terminal);
        codex.tells("item/started", "t", started).await;
    }
    let end = turn("x", "interrupted");
    codex.tells("turn/completed", "t", end).await;
    codex.serves(list, json!({ "result": [] })).await;
    let refusal = json!({ "error": { "code": REFUSED, "message": "no" } });
    let done = |ended: bool| json!({ "result": { "terminated": ended } });
    codex.serves(terminate, refusal.clone()).await;
    codex.serves(terminate, done(false)).await;
    codex.serves(terminate, done(true)).await;
    let over = command("late", Some("4"));
    codex.tells("item/completed", "t", over).await;
    codex.serves(terminate, refusal).await;
    let ended = next_end(&mut events).await;
    assert!(matches!(ended, Message::TurnOver { .. }), "{ended:?}");
    let ids = ["unlisted", "refused", "absent"].map(str::to_owned);
    let told = next_end(&mut events).await;
    assert_eq!(told, Message::StillRunning(ids.to_vec()));
    assert!(codex.connection.shared.state().stopping.is_empty());
}

#[tokio::test]
async fn a_reply_of_another_shape_is_an_empty_list() {
    let mut codex = play(Limits::default(), 8);
    let shared = codex.connection.shared.clone();
    for reply in [json!([]), json!("x"), Value::Null] {
        let result = json!({ "result": reply });
        let (listed, _) = tokio::join!(
            shared.list("model/list", json!({})),
            codex.serves("model/list", result)
        );
        assert_eq!(listed, Ok(vec![]));
    }
}

async fn ended_by_a_stop(messages: &[(&str, Value)], end: Value) -> Vec<String> {
    let mut codex = play(Limits::default(), 8);
    let _events = codex.opens("t").await;
    for (method, params) in messages {
        codex.tells(method, "t", params.clone()).await;
    }
    let interrupt = codex.connection.shared.clone();
    if let Some(turn) = interrupt.state().turns.get_mut("t") {
        turn.stopped = true;
    }
    codex.tells("turn/completed", "t", end).await;
    let mut ended = Vec::new();
    while let Ok(line) = timeout(Duration::from_millis(100), codex.lines.recv()).await {
        let sent: Value = serde_json::from_str(&line.unwrap()).unwrap();
        ended.push(sent["params"]["processId"].as_str().unwrap().to_owned());
        let reply = json!({ "id": sent["id"], "result": { "terminated": true } });
        codex.says(reply).await;
    }
    ended
}

#[tokio::test]
async fn a_stop_finds_the_commands_of_its_turn_however_it_was_announced() {
    let start = |id: Value| ("turn/started", json!({ "turn": { "id": id } }));
    let run = || ("item/started", command("c", Some("1")));
    let stopped = || turn("x", "interrupted");
    let ended = ["1"];
    let early = [run(), start(json!("x"))];
    assert_eq!(ended_by_a_stop(&early, stopped()).await, ended);
    let twice = [start(json!("x")), run(), start(json!("x"))];
    assert_eq!(ended_by_a_stop(&twice, stopped()).await, ended);
    let unread = [start(json!("x")), run(), start(json!(1))];
    assert_eq!(ended_by_a_stop(&unread, stopped()).await, ended);
    let plain = [start(json!("x")), run()];
    assert_eq!(ended_by_a_stop(&plain, json!({})).await, ended);
    let older = [start(json!("w")), run(), start(json!("x"))];
    assert!(ended_by_a_stop(&older, stopped()).await.is_empty());
}

#[tokio::test]
async fn an_end_with_an_id_we_cannot_read_ends_the_running_turn() {
    let mut codex = play(Limits::default(), 8);
    let _events = codex.opens("t").await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    codex.asks(1, "t").await;
    let older = turn("w", "completed");
    codex.tells("turn/completed", "t", older).await;
    assert!(codex.refusals().is_empty(), "another turn's end");
    let unreadable = json!({ "turn": { "id": {}, "status": "completed" } });
    codex.tells("turn/completed", "t", unreadable).await;
    assert_eq!(codex.refusals(), [json!(1)]);
    assert!(codex.connection.shared.state().turns.is_empty());
    codex.tells("turn/started", "t", turn("y", "")).await;
    codex.asks(2, "t").await;
    codex.tells("turn/started", "t", turn("z", "")).await;
    assert_eq!(codex.refusals(), [json!(2)]);
}

#[tokio::test]
async fn an_edit_that_was_not_shown_cannot_be_allowed() {
    let edit = |diff: Value| {
        let change = json!({ "path": "/x", "kind": { "type": "update" }, "diff": diff });
        json!({ "item": { "type": "fileChange", "id": "e", "changes": [change] } })
    };
    let good = json!("@@ -1 +1 @@\n-a\n+b\n");
    let other = json!("@@ -1 +1 @@\n-a\n+c\n");
    let updated = json!({ "itemId": "e", "changes": edit(other)["item"]["changes"] });
    for (diff, later, allowed) in [
        (Some(good.clone()), None, true),
        (None, None, false),
        (Some(json!({})), None, false),
        (Some(good), Some(updated), false),
    ] {
        let mut codex = play(Limits::default(), 8);
        let granted = Granted {
            access: Access::Auto,
            cwd: json!("/p"),
            also_in: vec![],
        };
        let mut chat = Session::new(codex.opens("t").await, granted);
        if let Some(diff) = &diff {
            codex.tells("item/started", "t", edit(diff.clone())).await;
        }
        let method = "item/fileChange/requestApproval";
        let params = json!({ "threadId": "t", "itemId": "e" });
        codex
            .says(json!({ "id": 5, "method": method, "params": params }))
            .await;
        let ask = loop {
            let event = timeout(SOON, chat.next()).await.expect("an event");
            if let Event::Ask(ask) = event.unwrap() {
                break ask;
            }
        };
        if let Some(later) = later {
            assert!(ask.can_allow);
            let method = "item/fileChange/patchUpdated";
            codex.tells(method, "t", later).await;
            let gone = timeout(SOON, chat.next()).await.unwrap().unwrap();
            assert_eq!(gone, Event::AskGone(ask.id));
            let connection = &codex.connection;
            for answer in [Answer::Allow, Answer::Deny] {
                let old = chat.answer(connection, ask.id, answer).await;
                assert_eq!(old, Err(Error::AskGone));
            }
            let again = timeout(SOON, chat.next()).await.unwrap().unwrap();
            let Event::Ask(again) = again else {
                panic!("{again:?}");
            };
            assert!(again.can_allow && again.what != ask.what);
            continue;
        }
        let ask = ask.id;
        let connection = codex.connection.clone();
        let answered = chat.answer(&connection, ask, Answer::Allow);
        if allowed {
            let heard = codex.hears(answered).await;
            assert_eq!(heard["result"]["decision"], "accept");
            continue;
        }
        assert_eq!(answered.await, Err(Error::WrongAnswer), "{diff:?}");
        assert!(codex.lines.is_empty(), "nothing was sent");
        let connection = &codex.connection;
        let denied = chat.answer(connection, ask, Answer::Deny).await;
        assert_eq!(denied, Ok(()));
        assert_eq!(codex.sent().await["result"]["decision"], "decline");
    }
}

#[test]
fn stuck_chats_together_leave_time_for_a_stop() {
    let limits = Limits::default();
    let begin = Instant::now();
    let mut patience = Patience::new(limits.stall);
    let (mut now, mut held) = (begin, Duration::ZERO);
    while now - begin < limits.stop {
        let wait = patience.left(limits.stall, now).min(limits.stall);
        now += wait;
        held += wait;
        patience.spend(wait, now);
        now += Duration::from_millis(10);
    }
    assert!(held < limits.stop * 7 / 10, "{held:?}");
    now += Duration::from_secs(3600);
    assert_eq!(patience.left(limits.stall, now), limits.stall * 2);
}

#[tokio::test]
async fn many_stuck_chats_hold_the_reader_for_a_short_time_in_all() {
    let limits = Limits {
        stall: Duration::from_millis(200),
        queue: 1,
        ..Limits::default()
    };
    let mut codex = play(limits, 8);
    let mut chats = Vec::new();
    for n in 0..20 {
        chats.push(codex.opens(&n.to_string()).await);
    }
    let since = Instant::now();
    for _ in 0..2 {
        for n in 0..20 {
            let text = json!({ "message": "m" });
            codex.tells("warning", &n.to_string(), text).await;
        }
    }
    assert!(since.elapsed() < Duration::from_secs(2));
    for mut chat in chats {
        assert!(chat.next().await.is_ok());
        assert_eq!(chat.next().await, Err(ThreadEnd::TooSlow));
    }
}

#[tokio::test]
async fn a_chat_that_catches_up_gets_its_time_back() {
    let limits = Limits {
        stall: Duration::from_secs(1),
        queue: 2,
        ..Limits::default()
    };
    let mut codex = play(limits, 8);
    let mut chat = codex.opens("t").await;
    let text = json!({ "message": "m" });
    for _ in 0..3 {
        for _ in 0..2 {
            codex.tells("warning", "t", text.clone()).await;
        }
        let ((), first) = tokio::join!(codex.tells("warning", "t", text.clone()), async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            chat.next().await
        });
        assert!(first.is_ok(), "{first:?}");
        for _ in 0..2 {
            assert!(chat.next().await.is_ok());
        }
    }
}

#[tokio::test]
async fn an_old_card_cannot_answer_another_ask() {
    let mut first = play(Limits::default(), 8);
    let mut events = first.opens("a").await;
    first.asks(0, "a").await;
    let old = ask_of(&mut events).await;
    let mut second = play(Limits::default(), 8);
    let (mut b, _c) = (second.opens("b").await, second.opens("c").await);
    second.asks(0, "b").await;
    let new = ask_of(&mut b).await;
    let gone = Err(Error::AskGone);
    let connection = &second.connection;
    assert_eq!(connection.answer("a", old, &Answer::Allow).await, gone);
    assert_eq!(connection.answer("b", old, &Answer::Allow).await, gone);
    assert_eq!(connection.answer("c", new, &Answer::Allow).await, gone);
    assert!(second.lines.is_empty(), "nothing was approved");
    let connection = second.connection.clone();
    let sent = (second.hears(connection.answer("b", new, &Answer::Allow))).await;
    assert_eq!(connection.answer("b", new, &Answer::Deny).await, gone);
    assert_eq!(sent, json!({ "id": 0, "result": { "decision": "accept" } }));
    let resolved = json!({ "requestId": 0 });
    second.tells("serverRequest/resolved", "b", resolved).await;
    let gone = timeout(SOON, b.next()).await.unwrap().unwrap();
    assert_eq!(gone.message, Message::AskGone(new));
}

#[tokio::test]
async fn a_reopened_chat_gets_the_asks_of_its_old_subagents() {
    let mut codex = play(Limits::default(), 8);
    let events = codex.opens("t").await;
    let started = activity("c1", "started");
    codex.tells("item/started", "t", started).await;
    drop(events);
    codex.asks(1, "c1").await;
    assert_eq!(codex.refusals(), [json!(1)]);
    let mut events = codex.opens("t").await;
    codex.asks(2, "c1").await;
    ask_of(&mut events).await;
    let written_to = activity("c2", "interacted");
    codex.tells("item/completed", "t", written_to).await;
    codex.asks(3, "c2").await;
    ask_of(&mut events).await;
    assert!(codex.refusals().is_empty());
}

#[tokio::test]
async fn a_thread_that_opens_after_its_chat_gave_up_is_unloaded() {
    let options = ThreadOptions {
        cwd: "/p".into(),
        also_in: vec![],
        model: None,
        effort: None,
        access: Access::Auto,
        config: Default::default(),
    };
    let fork = Open::Fork {
        thread_id: "old".into(),
        last_turn_id: None,
        ephemeral: false,
        moves: false,
    };
    let new = Open::New { ephemeral: false };
    for (open, method) in [(new, "thread/start"), (fork, "thread/fork")] {
        let mut codex = play(Limits::default(), 8);
        let _other = codex.opens("other").await;
        let connection = codex.connection.clone();
        let mut opening = Box::pin(connection.open_thread(&open, &options));
        let sent = loop {
            let sent = tokio::select! {
                _ = &mut opening => panic!("it has no reply"),
                sent = codex.sent() => sent,
            };
            if sent["method"] == method {
                break sent;
            }
            assert_eq!(sent["method"], "config/read");
            codex.says(json!({ "id": sent["id"], "result": {} })).await;
        };
        drop(opening);
        let thread = json!({ "thread": { "id": "t" } });
        codex
            .says(json!({ "id": sent["id"], "result": thread }))
            .await;
        let left = codex.serves("thread/unsubscribe", done()).await;
        assert_eq!(left, json!({ "threadId": "t" }));
        let other = json!({ "thread": { "id": "other" } });
        codex.says(json!({ "id": 999, "result": other })).await;
        codex.is_quiet().await;
    }
}

#[tokio::test]
async fn a_closed_chats_turn_is_interrupted() {
    let mut codex = play(Limits::default(), 8);
    let events = codex.opens("t").await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    let started = activity("c", "started");
    codex.tells("item/started", "t", started).await;
    codex.tells("turn/started", "c", turn("y", "")).await;
    codex.is_quiet().await;
    drop(events);
    let mut stopped = Vec::new();
    for _ in 0..2 {
        let sent = codex.serves("turn/interrupt", done()).await;
        stopped.push((sent["threadId"].clone(), sent["turnId"].clone()));
    }
    stopped.sort_by_key(|(thread, _)| thread.to_string());
    let expected = [("c", "y"), ("t", "x")].map(|(t, u)| (json!(t), json!(u)));
    assert_eq!(stopped, expected);
    let run = command("i", Some("1"));
    codex.tells("item/started", "c", run).await;
    let end = turn("x", "interrupted");
    codex.tells("turn/completed", "t", end).await;
    codex.is_quiet().await;
    let end = turn("y", "interrupted");
    codex.tells("turn/completed", "c", end).await;
    let terminate = "thread/backgroundTerminals/terminate";
    let ended = json!({ "result": { "terminated": true } });
    codex.serves(terminate, ended).await;
    let left = codex.serves("thread/unsubscribe", done()).await;
    assert_eq!(left["threadId"], "t");
    codex.is_quiet().await;
}

#[tokio::test]
async fn a_chat_that_reads_too_slowly_leaves_no_turn_behind() {
    let limits = Limits {
        stall: Duration::from_millis(20),
        queue: 1,
        ..Limits::default()
    };
    let mut codex = play(limits, 8);
    let _events = codex.opens("t").await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    let text = json!({ "message": "m" });
    codex.tells("warning", "t", text).await;
    let stopped = codex.serves("turn/interrupt", done()).await;
    assert_eq!(stopped["turnId"], "x");
}

#[tokio::test]
async fn what_a_chat_leaves_unread_is_limited_in_bytes() {
    let limits = Limits {
        stall: Duration::from_millis(20),
        queue_bytes: 1000,
        ..Limits::default()
    };
    let codex = play(limits.clone(), 8);
    let (slot, mut inbox) = inbox(&limits);
    let link = &codex.connection.shared.link;
    for bytes in [400, 600, 5000] {
        link.reads(bytes);
        assert!(slot.deliver(bytes, link).await);
        if bytes != 400 {
            link.reads(1);
            assert!(!slot.deliver(0, link).await, "{bytes} and one more");
            while timeout(Duration::ZERO, inbox.next()).await.is_ok() {}
        }
    }
    drop(inbox);
    assert!(!slot.deliver(0, link).await);
}

#[tokio::test]
async fn a_turn_that_starts_after_its_chat_closed_is_interrupted() {
    let limits = Limits {
        request: Duration::from_millis(50),
        ..Limits::default()
    };
    let mut codex = play(limits, 8);
    let events = codex.opens("t").await;
    let message = TurnStart {
        thread_id: "t".into(),
        input: Vec::new(),
        model: None,
        effort: None,
        context: None,
    };
    let started = codex.connection.start_turn(&message).await;
    assert!(
        matches!(started, Err(Error::TimedOut { .. })),
        "{started:?}"
    );
    assert_eq!(codex.sent().await["method"], "turn/start");
    drop(events);
    codex.is_quiet().await;
    codex.tells("turn/started", "t", turn("x", "")).await;
    let stopped = codex.serves("turn/interrupt", done()).await;
    assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
    let end = turn("x", "interrupted");
    codex.tells("turn/completed", "t", end).await;
    codex.serves("thread/unsubscribe", done()).await;
}

#[tokio::test]
async fn children_stop_with_their_parent() {
    for end in ["completed", "interrupted", "failed"] {
        let mut codex = play(Limits::default(), 8);
        let _events = codex.opens("t").await;
        let _other = codex.opens("o").await;
        for thread in ["t", "o"] {
            codex.tells("turn/started", thread, turn("x", "")).await;
        }
        for child in ["over", "works", "late"] {
            let started = activity(child, "started");
            codex.tells("item/started", "t", started).await;
        }
        for child in ["over", "works"] {
            codex.tells("turn/started", child, turn("y", "")).await;
        }
        let over = turn("y", "completed");
        codex.tells("turn/completed", "over", over).await;
        codex.is_quiet().await;
        codex.tells("turn/completed", "t", turn("x", end)).await;
        let stopped = codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped, json!({ "threadId": "works", "turnId": "y" }));
        codex.tells("turn/started", "late", turn("z", "")).await;
        let stopped = codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped, json!({ "threadId": "late", "turnId": "z" }));
        codex.is_quiet().await;
    }
}

#[tokio::test]
async fn a_new_thread_gets_its_access_after_it_is_open() {
    let write = json!({ "type": "workspaceWrite", "networkAccess": false });
    for (access, sandbox) in [
        (Access::Auto, write.clone()),
        (Access::Bypass, json!({ "type": "dangerFullAccess" })),
    ] {
        let mut codex = play(Limits::default(), 8);
        let mut settings = settings(sandbox.clone());
        if access == Access::Bypass {
            settings["approvalPolicy"] = json!("never");
        }
        let (opened, sent) = codex.opens_as("t", access, settings).await;
        assert!(opened.is_ok());
        let methods = [&sent[0]["method"], &sent[1]["method"]];
        assert_eq!(methods, ["thread/start", "thread/settings/update"]);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["params"]["sandbox"], "read-only");
        assert_eq!(sent[1]["params"]["threadId"], "t");
        let asked = &sent[1]["params"]["sandboxPolicy"];
        assert_eq!(asked["type"], sandbox["type"]);
    }
}

#[tokio::test]
async fn a_thread_that_opens_in_another_folder_gets_no_rights_there() {
    let options = ThreadOptions {
        cwd: "/p".into(),
        also_in: vec![],
        model: None,
        effort: None,
        access: Access::Auto,
        config: Default::default(),
    };
    let fork = |moves| Open::Fork {
        thread_id: "source".into(),
        last_turn_id: None,
        ephemeral: false,
        moves,
    };
    let new = Open::New { ephemeral: false };
    for (open, works_in) in [
        (new, json!("/old")),
        (fork(true), json!("/old")),
        (fork(true), Value::Null),
        (fork(false), json!("/old")),
    ] {
        let mut codex = play(Limits::default(), 8);
        let connection = codex.connection.clone();
        let mut opening = Box::pin(connection.open_thread(&open, &options));
        let error = loop {
            let sent = tokio::select! {
                opened = &mut opening => break opened.map(drop).unwrap_err(),
                sent = codex.sent() => sent,
            };
            let result = match sent["method"].as_str().unwrap() {
                "config/read" => json!({}),
                "thread/start" | "thread/fork" => {
                    let mut reply = settings_of(Access::Auto);
                    reply["sandbox"] = reply["sandboxPolicy"].take();
                    reply["thread"] = json!({ "id": "t" });
                    reply["cwd"] = works_in.clone();
                    reply
                }
                _ => panic!("{sent}"),
            };
            codex
                .says(json!({ "id": sent["id"], "result": result }))
                .await;
        };
        let says = format!("it works in {works_in}");
        assert!(error.to_string().contains(&says), "{open:?}: {error}");
    }
}

#[tokio::test]
async fn a_thread_with_other_rights_is_given_up_before_anything_is_sent() {
    let limits = Limits {
        request: Duration::from_millis(100),
        ..Limits::default()
    };
    let still_closed = settings(json!({ "type": "readOnly" }));
    let open = settings(json!({ "type": "workspaceWrite", "networkAccess": true }));
    let mut elsewhere = settings(json!({ "type": "workspaceWrite" }));
    elsewhere["cwd"] = json!("/old");
    elsewhere["environments"] = json!([{ "cwd": "/old" }]);
    for (settings, says) in [
        (still_closed, "sandbox"),
        (open, "network"),
        (elsewhere, "it works in \"/old\""),
        (json!({}), "sandbox"),
        (Value::Null, "in time"),
    ] {
        let mut codex = play(limits.clone(), 8);
        let (opened, sent) = codex.opens_as("t", Access::Auto, settings).await;
        let error = opened.err().expect("it is given up").to_string();
        assert!(error.contains(says), "{error}");
        assert_eq!(sent.len(), 2);
        codex.serves("thread/unsubscribe", done()).await;
        codex.is_quiet().await;
        let state = codex.connection.shared.state();
        assert!(state.threads.is_empty() && state.settings.is_empty());
    }
}

#[tokio::test]
async fn an_ask_is_never_lost() {
    let limits = Limits {
        request: Duration::from_millis(50),
        ..Limits::default()
    };
    let mut codex = play(limits, 1);
    let mut events = codex.opens("t").await;
    codex.asks(1, "t").await;
    let ask = ask_of(&mut events).await;
    let shared = codex.connection.shared.clone();
    shared.link.send(json!({ "id": "full" })).await.unwrap();
    let answered = codex.connection.answer("t", ask, &Answer::Allow).await;
    assert!(
        matches!(answered, Err(Error::TimedOut { .. })),
        "{answered:?}"
    );
    codex.asks(2, "nobody").await;
    assert_eq!(codex.refusals(), [json!(2)], "although the queue is full");
    assert_eq!(codex.sent().await["id"], "full");
    let connection = codex.connection.clone();
    let heard = codex.hears(connection.answer("t", ask, &Answer::Allow));
    assert_eq!(heard.await["id"], 1);

    let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
    let line = format!(r#"{{"method":"x","id":3,"params":{deep}}}"#);
    shared.receive(line.as_bytes()).await;
    assert_eq!(codex.refusals(), [json!(3)]);
    codex.asks(4, "t").await;
    codex
        .tells("turn/completed", "t", turn("x", "completed"))
        .await;
    assert_eq!(codex.refusals(), [json!(4)]);
    codex.asks(5, "t").await;
    drop(events);
    assert_eq!(codex.refusals(), [json!(5)]);
}

#[tokio::test]
async fn a_yes_that_waited_does_not_follow_a_stop() {
    for places in [1, 8] {
        a_yes_after_a_stop(places).await;
    }
}

async fn a_yes_after_a_stop(places: usize) {
    let mut codex = play(Limits::default(), places);
    let mut events = codex.opens("t").await;
    let started = activity("c", "started");
    codex.tells("item/started", "t", started).await;
    let start = |id: &str| turn(id, "inProgress");
    codex.tells("turn/started", "t", start("x")).await;
    for (id, from) in [(1, "t"), (2, "c")] {
        codex.asks(id, from).await;
        let ask = ask_of(&mut events).await;
        let connection = codex.connection.clone();
        let full = json!({ "id": "full" });
        connection.shared.link.send(full).await.unwrap();
        let mut yes = Box::pin(connection.answer("t", ask, &Answer::Allow));
        let waits = timeout(Duration::from_millis(20), &mut yes).await;
        assert!(waits.is_err(), "Codex does not read");
        let stop = |stopped| {
            let turns = &mut connection.shared.state().turns;
            turns.get_mut("t").unwrap().stopped = stopped;
        };
        stop(true);
        assert_eq!(codex.sent().await["id"], "full");
        let (late, ()) = tokio::join!(timeout(SOON, yes), codex.is_quiet());
        assert_eq!(late.unwrap(), Err(Error::AskGone), "from {from}");
        let no = connection.answer("t", ask, &Answer::Deny).await;
        assert_eq!(no, Ok(()));
        assert_eq!(codex.sent().await["id"], id);
        stop(false);
    }
}

#[tokio::test]
async fn two_asks_with_one_id_are_both_refused() {
    let mut codex = play(Limits::default(), 8);
    let mut events = codex.opens("t").await;
    codex.asks(5, "t").await;
    let first = ask_of(&mut events).await;
    codex.asks(5, "t").await;
    assert_eq!(codex.refusals(), [json!(5), json!(5)]);
    let gone = timeout(SOON, events.next()).await.unwrap().unwrap();
    assert_eq!(gone.message, Message::AskGone(first));
    let late = codex.connection.answer("t", first, &Answer::Allow).await;
    assert_eq!(late, Err(Error::AskGone));
    codex.asks(5, "t").await;
    let next = ask_of(&mut events).await;
    let no = codex.connection.answer("t", next, &Answer::Deny).await;
    assert_eq!(no, Ok(()));
    assert_eq!(codex.sent().await["id"], 5);
    codex.asks(5, "t").await;
    ask_of(&mut events).await;
    assert!(codex.refusals().is_empty());
}

#[tokio::test]
async fn a_server_that_may_still_start_is_not_off() {
    let mut codex = play(Limits::default(), 8);
    for (server, off) in [
        (json!({ "tools": {} }), false),
        (json!({ "tools": {}, "runtimeStatus": "disabled" }), true),
        (json!({ "tools": {}, "runtimeStatus": "starting" }), false),
        (json!({ "tools": {}, "runtimeStatus": "notStarted" }), false),
        (json!({ "tools": {}, "runtimeStatus": { "new": 1 } }), false),
        (json!({ "tools": {}, "toolsError": "x" }), false),
        (json!({ "tools": { "a": {} } }), false),
        (json!({}), false),
    ] {
        let connection = codex.connection.clone();
        let on = connection.servers_on("t");
        let reply = json!({ "result": { "data": [server], "nextCursor": null } });
        let (on, _) = tokio::join!(on, codex.serves("mcpServerStatus/list", reply));
        assert_eq!(on.unwrap().is_empty(), off, "{server}");
    }
}

#[tokio::test]
async fn a_chat_that_reads_slowly_loses_its_place_too() {
    let limits = Limits {
        stall: Duration::from_millis(200),
        queue: 2,
        ..Limits::default()
    };
    let mut codex = play(limits, 8);
    let mut events = codex.opens("t").await;
    let reader = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if let Err(end) = events.next().await {
                return end;
            }
        }
    });
    for _ in 0..100 {
        let text = json!({ "message": "m" });
        codex.tells("warning", "t", text).await;
    }
    let end = timeout(SOON, reader).await.expect("it is dropped").unwrap();
    assert_eq!(end, ThreadEnd::TooSlow);
}

#[tokio::test]
async fn a_codex_that_cannot_say_which_folders_it_trusts_is_logged() {
    let mut codex = play(Limits::default(), 8);
    codex.opens("t").await;
    assert!(!codex.connection.shared.unchecked.is_completed());
    while codex.sent().await["method"] != "thread/unsubscribe" {}

    let connection = codex.connection.clone();
    let opening = tokio::spawn(async move {
        let options = ThreadOptions {
            cwd: "/p".into(),
            also_in: vec![],
            model: None,
            effort: None,
            access: Access::Auto,
            config: Default::default(),
        };
        let new = Open::New { ephemeral: false };
        connection.open_thread(&new, &options).await.map(drop)
    });
    let unknown = json!({ "error": { "code": -32601, "message": "?" } });
    codex.serves("config/read", unknown).await;
    assert_eq!(codex.sent().await["method"], "thread/start", "it goes on");
    assert!(codex.connection.shared.unchecked.is_completed());
    opening.abort();
}
