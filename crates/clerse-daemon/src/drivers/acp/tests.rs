//! The pure layers on the real recording (`dev/fixtures/agy/`), on messages made after the protocol,
//! and on broken input. The process side is in `process_tests.rs`.

use super::connection::{AskNumber, Message, Said};
use super::limits::windows;
use super::translate::{
    Ask, AskKind, Event, FailureKind, ToolEnd, ToolKind, ToolOutcome, ToolStart, Translator,
    TurnEnd,
};
use super::wire::*;
use clerse_protocol::FileChange;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

fn recorded() -> Vec<Value> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/agy/startup.jsonl"
    );
    let text = std::fs::read_to_string(path).unwrap();
    (text.lines())
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|l| l["dir"] == "recv")
        .map(|mut l| l["msg"].take())
        .collect()
}

#[test]
fn limits_as_agy_says_them() {
    let recorded = include_str!("../../../../../dev/fixtures/agy/usage.json");
    let all = windows(&serde_json::from_str(recorded).unwrap()).unwrap();
    let said: Vec<_> = (all.iter())
        .map(|w| {
            (
                &w.id[..],
                &w.label[..],
                w.group.as_deref().unwrap(),
                w.resets_at.is_some(),
            )
        })
        .collect();
    let (gemini, others) = ("Gemini Models", "Claude and GPT models");
    assert_eq!(
        said,
        [
            ("gemini-weekly", "This week", gemini, true),
            ("gemini-5h", "Current session", gemini, true),
            ("3p-weekly", "This week", others, true),
            ("3p-5h", "Current session", others, false),
        ]
    );
    assert_eq!(all[1].used, 0.0);
    // Unknown is left out, not 0 %, and another shape is no answer.
    let bucket = json!({ "id": "x", "window": "monthly", "name": "Monthly", "reset_time": "soon" });
    let mut known = bucket.clone();
    known["remaining_fraction"] = json!(0.25);
    let groups = json!([{ "buckets": [bucket, known] }]);
    let all = windows(&json!({ "command": { "data": { "groups": groups } } })).unwrap();
    assert_eq!(all.len(), 1);
    let w = &all[0];
    assert_eq!(
        (&w.label[..], &w.group, w.used, w.resets_at),
        ("Monthly", &None, 0.75, None)
    );
    assert_eq!(windows(&json!({ "response": "no" })), None);
}

fn parse(message: &Value) -> Incoming {
    parse_line(message.to_string().as_bytes())
}

/// A session's translator, fed with messages as the agent writes them.
struct Chat {
    translator: Translator,
    in_turn: bool,
}

impl Chat {
    fn new() -> Self {
        Self {
            translator: Translator::new(&Settings::default()),
            in_turn: true,
        }
    }

    fn push(&mut self, message: Message) -> Vec<Event> {
        let mut out = VecDeque::new();
        let in_turn = self.in_turn;
        self.translator.push(Said { in_turn, message }, &mut out);
        out.retain(|e| !matches!(e, Event::TurnStart { .. }));
        out.into()
    }

    fn update(&mut self, kind: &str, mut update: Value) -> Vec<Event> {
        update["sessionUpdate"] = json!(kind);
        let params = json!({ "sessionId": "s", "update": update });
        match parse(&json!({ "method": "session/update", "params": params })) {
            Incoming::Update { update, .. } => self.push(Message::Update(update)),
            other => panic!("{other:?}"),
        }
    }

    fn text(&mut self, id: Option<&str>, text: &str) -> Vec<Event> {
        let content = json!({ "type": "text", "text": text });
        let update = json!({ "messageId": id, "content": content });
        self.update("agent_message_chunk", update)
    }

    fn asks(&mut self, request: &AgentRequest) -> Ask {
        let number = AskNumber::next();
        let events = self.push(Message::Ask(number, request.clone()));
        let ask = events.into_iter().find_map(|e| match e {
            Event::Ask(ask) => Some(ask),
            _ => None,
        });
        ask.expect("an ask")
    }

    fn ends(&mut self, reply: Result<Value, RpcError>, stopped: bool) -> Vec<Event> {
        self.push(Message::PromptEnd {
            reply,
            stopped,
            last: true,
        })
    }
}

fn request(method: &str, mut params: Value) -> AgentRequest {
    params["sessionId"] = json!("s");
    match parse(&json!({ "method": method, "params": params, "id": 1 })) {
        Incoming::Request { request, .. } => request,
        other => panic!("{other:?}"),
    }
}

fn option(kind: &str) -> Value {
    json!({ "optionId": kind, "name": kind, "kind": kind })
}

fn permission(tool: Value) -> AgentRequest {
    let options = ["allow_always", "allow_once", "reject_once"].map(option);
    request(
        "session/request_permission",
        json!({ "toolCall": tool, "options": options }),
    )
}

fn edit(old: &str, new: &str) -> Value {
    json!({
        "toolCallId": "e", "title": "Edit a.txt", "kind": "edit",
        "content": [{ "type": "diff", "path": "/p/a.txt", "oldText": old, "newText": new }],
    })
}

fn start(events: &[Event]) -> &ToolStart {
    let start = events.iter().find_map(|e| match e {
        Event::ToolStart(start) => Some(start),
        _ => None,
    });
    start.expect("a start")
}

fn end(events: &[Event]) -> &ToolEnd {
    let end = events.iter().find_map(|e| match e {
        Event::ToolEnd(end) => Some(end),
        _ => None,
    });
    end.expect("an end")
}

fn turn_end(events: &[Event]) -> &TurnEnd {
    match events.last() {
        Some(Event::TurnEnd { end, .. }) => end,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_recording_is_understood() {
    let messages = recorded();
    let agent = Agent::parse(&messages[0]["result"]).unwrap();
    assert_eq!(
        (agent.name.as_str(), agent.version.as_str()),
        ("Antigravity ACP Server", "1.6.0")
    );
    assert!(agent.images && agent.embedded && agent.resume && agent.fork && agent.close);
    assert!(agent.forks_at_message());

    let opened = &messages[1]["result"];
    assert!(Open::New.opened(opened).is_some());
    let settings = Settings::parse(opened);
    let now = [&settings.mode, &settings.model, &settings.effort];
    let now = now.map(|s| s.as_deref().unwrap());
    assert_eq!(now, ["default", "gemini-4-neon", "high"]);
    assert_eq!(settings.models.len(), 8);
    let efforts = |id: &str| {
        let model = settings.models.iter().find(|m| m.id == id).unwrap();
        let mut efforts = model.efforts.clone();
        efforts.sort();
        efforts
    };
    assert_eq!(efforts("claude-opus-5-5"), ["high", "low", "medium"]);
    assert_eq!(efforts("gemini-4-neon"), ["high", "low", "medium", "xhigh"]);
    // Not an effort: `gemini-pro-orchestrator-neon` is a model of its own.
    assert_eq!(efforts("gemini-pro-orchestrator"), [""; 0]);

    // Outside a turn: neither is work, and an empty context is no news.
    let mut chat = Chat::new();
    chat.in_turn = false;
    let updates = messages[2..].iter().map(parse);
    let events: Vec<_> = updates
        .flat_map(|incoming| match incoming {
            Incoming::Update { update, .. } => chat.push(Message::Update(update)),
            other => panic!("{other:?}"),
        })
        .collect();
    let [Event::Commands(commands)] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((commands.len(), commands[1].name.as_str()), (14, "compact"));
}

#[test]
fn the_recording_names_nobody() {
    let text = recorded().iter().map(Value::to_string).collect::<String>();
    for word in ["/home/", "@", "tier\":{"] {
        assert!(!text.contains(word), "{word}");
    }
}

#[test]
fn requests_have_the_shape_of_the_protocol() {
    let options = SessionOptions {
        cwd: "/p".into(),
        model: None,
        effort: None,
        access: Access::Auto,
        mcp_servers: Vec::new(),
    };
    let fork = Open::Fork {
        session_id: "s".into(),
        message_id: Some("m".into()),
    };
    let (method, params) = fork.request(&options);
    assert_eq!(method, "session/fork");
    let at = json!({ "jetbrains": { "air": { "fork": { "messageId": "m" } } } });
    let expected = json!({ "sessionId": "s", "cwd": "/p", "mcpServers": [], "_meta": at });
    assert_eq!(params, expected);
    let resume = Open::Resume {
        session_id: "s".into(),
    };
    assert_eq!(resume.request(&options).0, "session/resume");
    assert_eq!(resume.opened(&json!({})).as_deref(), Some("s"));
    assert_eq!(fork.opened(&json!({})), None);
    let image = Input::Image {
        mime: "image/png".into(),
        data: "AA==".into(),
    };
    assert_eq!(
        prompt("s", &[Input::Text("hi".into()), image]),
        json!({ "sessionId": "s", "prompt": [
            { "type": "text", "text": "hi" },
            { "type": "image", "mimeType": "image/png", "data": "AA==" },
        ] })
    );
}

#[test]
fn texts_and_thoughts_come_in_pieces() {
    let mut chat = Chat::new();
    let mut events = chat.text(Some("1"), "a");
    events.extend(chat.text(Some("1"), "b"));
    let thought = json!({ "content": { "type": "text", "text": "hm" } });
    events.extend(chat.update("agent_thought_chunk", thought));
    events.extend(chat.text(Some("2"), "c"));
    events.extend(chat.ends(Ok(json!({ "stopReason": "end_turn" })), false));
    let text = |t: &str| Event::Text(t.into());
    let tokens = None;
    let duration_ms = None;
    let expected = [
        Event::TextStart,
        text("a"),
        text("b"),
        Event::BlockEnd,
        Event::Thinking("hm".into()),
        Event::BlockEnd,
        Event::TextStart,
        text("c"),
        Event::BlockEnd,
        // Where a fork can start.
        Event::ResumeAt("2".into()),
        Event::TurnEnd {
            end: TurnEnd::Completed,
            tokens,
            duration_ms,
        },
    ];
    assert_eq!(events, expected);
}

#[test]
fn a_tool_call_is_put_together_from_its_updates() {
    let mut chat = Chat::new();
    let call =
        json!({ "toolCallId": "t", "title": "Run ls", "kind": "execute", "status": "pending" });
    assert_eq!(chat.update("tool_call", call), []);
    let input = json!({ "toolCallId": "t", "status": "in_progress",
        "rawInput": { "CommandLine": "ls", "Cwd": "/p" } });
    let events = chat.update("tool_call_update", input);
    let row = start(&events);
    assert_eq!((row.kind, row.name.as_str()), (ToolKind::Command, "Run ls"));
    assert_eq!(row.input["command"], "ls");
    let output = |text: &str| {
        let content = json!({ "type": "content", "content": { "type": "text", "text": text } });
        json!({ "toolCallId": "t", "status": "in_progress", "content": [content] })
    };
    // Each update has all of the output so far.
    let live = |text: &str| Event::ToolOutput {
        id: "t".into(),
        text: text.into(),
    };
    assert_eq!(
        chat.update("tool_call_update", output("a\n")),
        [live("a\n")]
    );
    assert_eq!(chat.update("tool_call_update", output("a\nb")), [live("b")]);
    let done = json!({ "toolCallId": "t", "status": "failed", "rawOutput": { "exitCode": 2 } });
    let events = chat.update("tool_call_update", done.clone());
    let row = end(&events);
    assert_eq!(row.outcome, ToolOutcome::Failed);
    assert_eq!((row.output.as_str(), row.exit_code), ("a\nb", Some(2)));
    // Said again: no second row.
    assert_eq!(chat.update("tool_call_update", done), []);
}

/// PROTOCOL.md, "ToolKind".
#[test]
fn a_calls_input_has_what_its_kind_promises() {
    for (kind, input, key, value) in [
        ("execute", Value::Null, "command", "T"),
        ("read", Value::Null, "file_path", "/p/x"),
        ("edit", Value::Null, "file_path", "/p/x"),
        ("search", json!({ "Query": "q" }), "pattern", "q"),
        ("search", Value::Null, "pattern", "T"),
        ("fetch", json!({ "url": "u" }), "url", "u"),
        ("fetch", Value::Null, "query", "T"),
    ] {
        let call = json!({
            "toolCallId": "t", "title": "T", "kind": kind, "status": "in_progress",
            "locations": [{ "path": "/p/x" }], "rawInput": input,
        });
        let events = Chat::new().update("tool_call", call);
        assert_eq!(start(&events).input[key], value, "{kind}");
    }
}

#[test]
fn only_an_edit_that_was_made_has_changed_files() {
    let done = |status: &str| json!({ "toolCallId": "e", "status": status });
    let mut chat = Chat::new();
    chat.update("tool_call", edit("a\nb\n", "a\nc\n"));
    let events = chat.update("tool_call_update", done("completed"));
    let files = &end(&events).files;
    assert_eq!(files[0].path, "/p/a.txt");
    assert_eq!(files[0].hunks[0].lines, [" a", "-b", "+c"]);
    chat.update("tool_call", edit("a\nb\n", "a\nc\n"));
    let events = chat.update("tool_call_update", done("failed"));
    assert_eq!(end(&events).files, []);
    let mut gone = done("completed");
    gone["kind"] = json!("delete");
    gone["locations"] = json!([{ "path": "/p/b" }]);
    let events = Chat::new().update("tool_call", gone);
    assert_eq!(end(&events).files[0].change, FileChange::Deleted);
}

#[test]
fn an_ask_shows_what_it_allows() {
    let mut chat = Chat::new();
    let ask = chat.asks(&permission(edit("a\n", "b\n")));
    assert!(ask.can_allow);
    assert_eq!(ask.tool_id.as_deref(), Some("e"));
    // Which of the agent's options "Allow" is.
    assert_eq!(ask.details["allow"], "allow_once");
    let AskKind::Edit { files, .. } = &ask.what else {
        panic!("{ask:?}");
    };
    assert_eq!(files[0].hunks.as_ref().unwrap()[0].lines, ["-a", "+b"]);

    // What was said before the ask counts too.
    let call = json!({ "toolCallId": "c", "kind": "execute", "rawInput": { "command": "ls" } });
    chat.update("tool_call", call);
    let ask = chat.asks(&permission(json!({ "toolCallId": "c" })));
    assert!(ask.can_allow);
    let AskKind::Command { command, .. } = &ask.what else {
        panic!("{ask:?}");
    };
    assert_eq!(command.as_deref(), Some("ls"));
}

#[test]
fn an_ask_that_hides_something_can_only_be_denied() {
    let part = |part: Value| {
        let mut tool = edit("a\n", "b\n");
        tool["content"].as_array_mut().unwrap().push(part);
        permission(tool)
    };
    let options = |options: Vec<Value>| {
        let params = json!({ "toolCall": edit("a\n", "b\n"), "options": options });
        request("session/request_permission", params)
    };
    let hiding = [
        // Something we cannot read or show.
        part(json!({ "type": "diff", "path": 1 })),
        part(json!({ "type": "terminal", "terminalId": "x" })),
        permission(json!({ "toolCallId": "x", "title": ["rm"], "kind": "other" })),
        // An edit without its change, a command without its words.
        permission(json!({ "toolCallId": "x", "title": "Edit", "kind": "edit" })),
        permission(edit("a\n", "a\n")),
        permission(json!({ "toolCallId": "x", "kind": "execute" })),
        permission(json!({ "toolCallId": "x" })),
        // No plain "once", or two that differ in what we do not know.
        options(vec![option("allow_always"), option("reject_once")]),
        options(vec![option("allow_once"), option("allow_once")]),
        options(vec![]),
    ];
    for request in hiding {
        let ask = Chat::new().asks(&request);
        assert!(!ask.can_allow, "{ask:?}");
        assert!(request.result(&Answer::Deny).is_some());
    }
}

#[test]
fn a_call_that_changed_after_its_ask_can_no_longer_be_allowed() {
    let restated = json!({ "toolCallId": "e", "status": "pending" });
    let input = json!({ "toolCallId": "e", "rawInput": { "force": true } });
    for (update, may) in [
        (restated, true),
        (edit("a\n", "b\n"), true),
        (edit("a\n", "evil\n"), false),
        (input, false),
        (json!({ "toolCallId": "e", "content": 1 }), false),
        (json!({ "toolCallId": "other", "title": "x" }), true),
    ] {
        let mut chat = Chat::new();
        let ask = chat.asks(&permission(edit("a\n", "b\n")));
        chat.update("tool_call_update", update.clone());
        assert_eq!(chat.translator.can_allow(ask.id), Some(may), "{update}");
    }
}

/// A second ask about the same call shows the user something else than the first one did.
#[test]
fn an_ask_that_changes_its_call_takes_the_yes_from_the_one_before() {
    let with_meta = |meta: Value| {
        let mut tool = edit("a\n", "b\n");
        tool["_meta"] = meta;
        tool
    };
    for (again, may) in [
        (edit("a\n", "b\n"), true),
        (edit("a\n", "evil\n"), false),
        (with_meta(json!({ "sudo": true })), false),
    ] {
        let mut chat = Chat::new();
        let first = chat.asks(&permission(edit("a\n", "b\n")));
        let second = chat.asks(&permission(again.clone()));
        assert_eq!(chat.translator.can_allow(first.id), Some(may), "{again}");
        assert_eq!(chat.translator.can_allow(second.id), Some(true));
    }
    let mut chat = Chat::new();
    let ask = chat.asks(&permission(edit("a\n", "b\n")));
    let change = json!({ "toolCallId": "e", "_meta": { "sudo": true } });
    chat.update("tool_call_update", change);
    assert_eq!(chat.translator.can_allow(ask.id), Some(false));
}

#[test]
fn answers_have_the_shape_of_the_protocol() {
    let ask = permission(edit("a", "b"));
    let chosen = |id: &str| json!({ "outcome": { "outcome": "selected", "optionId": id } });
    assert_eq!(ask.result(&Answer::Allow), Some(chosen("allow_once")));
    assert_eq!(ask.result(&Answer::Deny), Some(chosen("reject_once")));
    // Without a "reject once", never "always".
    let options = ["allow_once", "reject_always"].map(option);
    let params = json!({ "toolCall": edit("a", "b"), "options": options });
    let ask = request("session/request_permission", params);
    let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
    assert_eq!(ask.result(&Answer::Deny), Some(cancelled));
}

#[test]
fn a_form_is_asked_and_filled_in() {
    let schema = json!({
        "type": "object",
        "required": ["db"],
        "properties": {
            "db": { "type": "string", "title": "Database", "oneOf": [
                { "const": "pg", "title": "Postgres" }, { "const": "lite", "title": "SQLite" } ] },
            "more": { "type": "string", "description": "Anything else?" },
            "sure": { "type": "boolean" },
        },
    });
    let form = |schema: Value| {
        let params = json!({ "mode": "form", "message": "Which?", "requestedSchema": schema });
        request("elicitation/create", params)
    };
    let ask = form(schema);
    let shown = Chat::new().asks(&ask);
    assert!(!shown.can_allow, "it needs answers");
    let AskKind::Question(questions) = &shown.what else {
        panic!("{shown:?}");
    };
    assert_eq!(questions[0].question, "Which?");
    let labels: Vec<_> = questions[0].options.iter().map(|o| &o.label).collect();
    assert_eq!(labels, ["Postgres", "SQLite"]);

    let choose = |given: &[(&str, &str)]| {
        let given = given.iter();
        let given = given.map(|(k, v)| (k.to_string(), vec![v.to_string()]));
        ask.result(&Answer::Choices(given.collect::<BTreeMap<_, _>>()))
    };
    let filled = json!({ "action": "accept", "content": { "db": "lite", "sure": true } });
    assert_eq!(choose(&[("db", "SQLite"), ("sure", "Yes")]), Some(filled));
    for wrong in [
        &[("more", "x")][..],                   // the required one is missing
        &[("db", "Oracle")],                    // not an option
        &[("db", "SQLite"), ("other", "x")],    // not a field
        &[("db", "SQLite"), ("sure", "maybe")], // not a yes or no
    ] {
        assert_eq!(choose(wrong), None, "{wrong:?}");
    }
    assert_eq!(
        ask.result(&Answer::Deny),
        Some(json!({ "action": "decline" }))
    );
    // One we cannot read can only be declined; one without fields wants a yes.
    assert!(!Chat::new().asks(&form(json!([]))).can_allow);
    assert!(
        Chat::new()
            .asks(&form(json!({ "type": "object" })))
            .can_allow
    );
}

#[test]
fn the_end_of_a_turn_says_why() {
    let reason = |reason: &str| Ok(json!({ "stopReason": reason }));
    let error = |code: i64| {
        Err(RpcError {
            code,
            message: "no".into(),
            data: json!({ "details": "quota" }),
        })
    };
    let ends = |reply, stopped| turn_end(&Chat::new().ends(reply, stopped)).clone();
    assert_eq!(ends(reason("end_turn"), false), TurnEnd::Completed);
    assert_eq!(ends(reason("cancelled"), false), TurnEnd::Interrupted);
    // Not readable.
    assert_eq!(ends(Ok(Value::Null), false), TurnEnd::Completed);
    assert_eq!(ends(Ok(Value::Null), true), TurnEnd::Interrupted);
    assert_eq!(ends(error(-32603), true), TurnEnd::Interrupted);
    for (reply, kind) in [
        (reason("refusal"), FailureKind::Policy),
        (reason("max_tokens"), FailureKind::Other),
        (error(-32000), FailureKind::SignedOut),
        (error(-32603), FailureKind::Other),
    ] {
        let TurnEnd::Failed(failure) = ends(reply.clone(), false) else {
            panic!("{reply:?}");
        };
        assert_eq!(failure.kind, kind);
        if reply.is_err() {
            assert_eq!(failure.message, "no\nquota");
        }
    }
}

#[test]
fn a_turns_end_closes_what_is_open() {
    let mut chat = Chat::new();
    let ask = chat.asks(&permission(edit("a", "b")));
    let events = chat.ends(Ok(json!({ "stopReason": "cancelled" })), true);
    assert_eq!(end(&events).outcome, ToolOutcome::Stopped);
    assert!(events.contains(&Event::AskGone(ask.id)));
    assert_eq!(chat.translator.can_allow(ask.id), None);
}

#[test]
fn tokens_are_counted_once() {
    let usage = |total: u64, output: u64, thought: u64| {
        Ok(json!({ "stopReason": "end_turn", "usage": {
            "totalTokens": total, "inputTokens": 100, "outputTokens": output,
            "thoughtTokens": thought, "cachedReadTokens": 40 } }))
    };
    let mut chat = Chat::new();
    // The message that was steered, then the one that steered: the second counts all.
    chat.push(Message::PromptEnd {
        reply: usage(110, 10, 0),
        stopped: false,
        last: false,
    });
    let events = chat.ends(usage(125, 20, 5), false);
    let Some(Event::TurnEnd { tokens, .. }) = events.last() else {
        panic!("{events:?}");
    };
    let tokens = tokens.unwrap();
    let counts = [
        tokens.total,
        tokens.input,
        tokens.cached_input,
        tokens.output,
    ];
    assert_eq!(counts, [125, 100, 40, 25]);
}

#[test]
fn work_outside_a_turn_is_one_word() {
    let mut chat = Chat::new();
    chat.in_turn = false;
    assert_eq!(chat.text(None, "I woke up"), [Event::SelfTurn]);
    assert_eq!(chat.text(None, "again"), []);
    assert_eq!(chat.update("tool_call", edit("a", "b")), []);
    // The next turn begins clean.
    chat.in_turn = true;
    let text = Event::Text("hi".into());
    assert_eq!(chat.text(None, "hi"), [Event::TextStart, text]);
}

#[test]
fn a_change_of_mode_is_told() {
    let mut chat = Chat::new();
    let mode = json!({ "currentModeId": "accept-edits" });
    let told = [Event::Mode("accept-edits".into())];
    assert_eq!(chat.update("current_mode_update", mode.clone()), told);
    assert_eq!(chat.update("current_mode_update", mode), []);
    assert!(!Access::Auto.covers("accept-edits"));
}

/// Every part of a message, replaced by something of another type: nothing panics, and the reply
/// to a prompt stays the end of its turn.
#[test]
fn damaged_messages_are_never_fatal() {
    /// `at`: how many parts are left before the one to replace; `None` when that was done.
    fn damage(message: &Value, at: &mut Option<usize>, with: &Value) -> Value {
        match at {
            Some(0) => {
                *at = None;
                return with.clone();
            }
            Some(left) => *left -= 1,
            None => return message.clone(),
        }
        match message {
            Value::Object(fields) => (fields.iter())
                .map(|(k, v)| (k.clone(), damage(v, at, with)))
                .collect(),
            Value::Array(items) => items.iter().map(|v| damage(v, at, with)).collect(),
            other => other.clone(),
        }
    }
    let update = |kind: &str, mut update: Value| {
        update["sessionUpdate"] = json!(kind);
        json!({ "method": "session/update", "params": { "sessionId": "s", "update": update } })
    };
    let mut call = edit("a\n", "b\n");
    call["locations"] = json!([{ "path": "/p/a.txt" }]);
    let ask = json!({ "sessionId": "s", "toolCall": call, "options": [option("allow_once")] });
    let mut messages = recorded();
    messages.extend([
        update("tool_call", call),
        update(
            "plan",
            json!({ "entries": [{ "content": "x", "status": "pending" }] }),
        ),
        update(
            "usage_update",
            json!({ "used": 1, "_meta": { "antigravity": { "turnUsage": { "totalTokens": 1 } } } }),
        ),
        json!({ "method": "session/request_permission", "params": ask, "id": 7 }),
        json!({ "result": { "stopReason": "end_turn", "usage": { "totalTokens": 1 } }, "id": 8 }),
    ]);
    let mut tried = 0;
    for message in &messages {
        for with in [
            json!(null),
            json!(-1),
            json!("x"),
            json!([[]]),
            json!({ "a": 1 }),
        ] {
            for at in 1.. {
                let mut left = Some(at);
                let damaged = damage(message, &mut left, &with);
                if left.is_some() {
                    break; // past the last part
                }
                tried += 1;
                let mut chat = Chat::new();
                match parse(&damaged) {
                    Incoming::Update { update, .. } => {
                        chat.push(Message::Update(update));
                    }
                    Incoming::Request { request, .. } if request.session_id().is_some() => {
                        chat.asks(&request);
                    }
                    Incoming::Reply { result, .. } => {
                        if let Ok(result) = &result {
                            Settings::parse(result);
                            Agent::parse(result);
                        }
                        turn_end(&chat.ends(result, false));
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(tried > 1000, "{tried}");
}
