use super::asks::present;
use super::chat::heard_a_message;
use super::connection::{AskNumber, Message, Said};
use super::limits::windows;
use super::translate::{
    Ask, AskKind, Event, FailureKind, ToolEnd, ToolKind, ToolOutcome, ToolStart, Translator,
    TurnEnd, Why,
};
use super::wire::*;
use crate::App;
use crate::data::store::Store;
use crate::drivers::event::{self, AskId};
use clerse_protocol::{
    Allow, AttachmentKind, AttachmentRef, FileChange, NodeContent, NodeStatus, Replayed, Role,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

fn recorded() -> Vec<Value> {
    received("startup")
}

fn received(recording: &str) -> Vec<Value> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/agy");
    let text = std::fs::read_to_string(format!("{folder}/{recording}.jsonl")).unwrap();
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

struct Chat {
    translator: Translator,
    in_turn: bool,
}

impl Chat {
    fn new() -> Self {
        Self {
            translator: Translator::new(&Settings::default(), true),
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
    assert!(agent.resume && agent.close);
    assert!(agent.fork && agent.additional_directories);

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
    assert_eq!(efforts("gemini-pro-orchestrator"), [""; 0]);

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
        also_in: Vec::new(),
        model: None,
        effort: None,
        access: Access::Auto,
        mcp_servers: Vec::new(),
    };
    let resume = Open::Resume {
        session_id: "s".into(),
    };
    let (method, params) = resume.request(&options);
    assert_eq!(method, "session/resume");
    let expected = json!({ "sessionId": "s", "cwd": "/p", "mcpServers": [] });
    assert_eq!(params, expected);
    assert_eq!(resume.opened(&json!({})).as_deref(), Some("s"));
    assert_eq!(Open::New.opened(&json!({})), None);
    let fork = Open::Fork {
        session_id: "s".into(),
    };
    let options = SessionOptions {
        also_in: vec!["/a".into(), "/b".into()],
        ..options
    };
    let mut expected = json!({ "cwd": "/p", "mcpServers": [],
        "additionalDirectories": ["/a", "/b"] });
    let new = ("session/new", expected.clone());
    assert_eq!(Open::New.request(&options), new);
    expected["sessionId"] = json!("s");
    for (open, method) in [(&fork, "session/fork"), (&resume, "session/resume")] {
        assert_eq!(open.request(&options), (method, expected.clone()));
    }
    let opened = |id: Value| fork.opened(&json!({ "sessionId": id }));
    assert_eq!(opened(json!("copy")).as_deref(), Some("copy"));
    assert_eq!((opened(json!("s")), opened(Value::Null)), (None, None));
    assert_eq!(
        prompt("s", &["hi"]),
        json!({ "sessionId": "s", "prompt": [{ "type": "text", "text": "hi" }] })
    );
}

#[tokio::test]
async fn only_what_agy_took_for_a_command_in_this_session_is_no_message() {
    let says = |text: &str| NodeContent {
        text: text.into(),
        ..NodeContent::default()
    };
    let with_a_note = NodeContent {
        attachments: vec![AttachmentRef {
            id: 1,
            kind: AttachmentKind::Note,
            name: "n".into(),
            media_type: None,
            size: 1,
            view_id: None,
        }],
        ..says("/usage")
    };
    let of_another_chat = NodeContent {
        written_by: serde_json::from_value(json!({ "writer": "chat" })).unwrap(),
        ..says("/usage")
    };
    assert!(of_another_chat.written_by.is_some());
    let replayed = NodeContent {
        replayed: Some(Replayed::default()),
        ..says("ok")
    };
    let command = || (says("/usage"), "s", says("ok"));
    for (turns, heard) in [
        (vec![command()], false),
        (vec![(says("hi"), "s", says("ok"))], true),
        (vec![(says("hi"), "s", says("ok")), command()], true),
        (vec![(says("hi"), "before", says("ok")), command()], false),
        (vec![(with_a_note, "s", says("ok"))], true),
        (vec![(of_another_chat, "s", says("ok"))], true),
        (vec![(says("/usage"), "s", replayed)], true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("c.db")).unwrap();
        let project = store.add_project("/tmp/p", "p").unwrap().id;
        let mut last = None;
        let told = format!("{turns:?}");
        for (message, session, reply) in turns {
            for (role, content) in [(Role::User, message), (Role::Assistant, reply)] {
                let node = store.insert_node(project, last, role, NodeStatus::Done, content);
                let mut node = node.unwrap();
                node.claude_session_id = (role == Role::Assistant).then(|| session.into());
                store.save_node(&node).unwrap();
                last = Some(node.id);
            }
        }
        let app = App::for_test(store);
        assert_eq!(heard_a_message(&app, last.unwrap(), "s"), heard, "{told}");
    }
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
    assert_eq!(chat.update("tool_call_update", done), []);
}

#[test]
fn a_long_output_is_kept_whole_beside_the_short_one() {
    let long = format!("FIRST\n{}LAST", "line\n".repeat(2000));
    for (kind, ends) in [("read", clerse_protocol::CUT_MARK), ("execute", "LAST")] {
        let mut chat = Chat::new();
        let content = json!({ "type": "content", "content": { "type": "text", "text": long } });
        let call = json!({ "toolCallId": "t", "title": "T", "kind": kind, "status": "completed",
            "content": [content] });
        let events = chat.update("tool_call", call);
        let row = end(&events);
        assert!(row.output.len() <= 4096 && row.output.ends_with(ends));
        assert_eq!(row.whole.as_ref(), Some(&long));
    }
}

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
    assert_eq!(ask.details["allow"], "allow_once");
    let AskKind::Edit { files, .. } = &ask.what else {
        panic!("{ask:?}");
    };
    assert_eq!(files[0].hunks.as_ref().unwrap()[0].lines, ["-a", "+b"]);

    let call = json!({ "toolCallId": "c", "kind": "execute", "rawInput": { "command": "ls" } });
    chat.update("tool_call", call);
    let ask = chat.asks(&permission(json!({ "toolCallId": "c" })));
    assert!(ask.can_allow);
    let AskKind::Command { command, .. } = &ask.what else {
        panic!("{ask:?}");
    };
    assert_eq!(command.as_deref(), Some("ls"));
}

fn card(request: &AgentRequest) -> event::Ask {
    present(AskId::next(), Chat::new().asks(request), "/p")
}

fn recorded_calls() -> Vec<Value> {
    let mut calls: Vec<_> = (received("turn").iter_mut())
        .map(|message| message["params"]["update"].take())
        .filter(|update| update["sessionUpdate"] == "tool_call")
        .collect();
    for call in &mut calls {
        call.as_object_mut().unwrap().remove("sessionUpdate");
    }
    calls
}

#[test]
fn a_card_for_a_recorded_call_names_all_of_it_once() {
    let calls = recorded_calls();
    let [write, cat, _] = &calls[..] else {
        panic!("{calls:?}");
    };
    let mut write = write.clone();
    let text = write["rawInput"]["Content"].clone();
    let path = write["rawInput"]["Path"].clone();
    write["content"] = json!([{ "type": "diff", "path": path, "newText": text }]);
    for (call, lines) in [
        (
            &write,
            &[
                "Antigravity says: File ../proj/fruit.txt",
                "Antigravity's name for a yes: allow_once",
                "Overwrite = true",
                "name = \"write_file\"",
            ][..],
        ),
        (
            cat,
            &[
                "Antigravity did not say in which folder",
                "Antigravity's name for a yes: allow_once",
                "WaitMsBeforeAsync = 5000",
                "name = \"run_command\"",
                "toolSummary = \"Read fruit.txt\"",
            ],
        ),
    ] {
        let card = card(&permission(call.clone()));
        let mut details = card.details;
        details.sort();
        assert_eq!(card.allow, Allow::Once);
        assert_eq!(details, lines);
    }
}

#[test]
fn a_card_names_what_is_not_known() {
    let ask = |at: &str, name: &str, value: Value| {
        let mut call = recorded_calls().swap_remove(1);
        call["locations"] = json!([{ "path": "/p/a" }]);
        call["content"] = json!([
            { "type": "diff", "path": "/p/a", "newText": "b\n" },
            { "type": "content", "content": { "type": "text", "text": "words" } },
        ]);
        let mut params = json!({ "toolCall": call, "options": [option("allow_once")] });
        params.pointer_mut(at).unwrap()[name] = value;
        request("session/request_permission", params)
    };
    for (at, name, value, line) in [
        ("", "scope", json!("all"), "scope = \"all\""),
        (
            "/options/0",
            "until",
            json!(9),
            "option allow_once: until = 9",
        ),
        (
            "/toolCall",
            "rights",
            json!(["root"]),
            "rights = [\"root\"]",
        ),
        ("/toolCall", "kind", json!("deploy"), "kind = \"deploy\""),
        ("/toolCall", "status", json!("odd"), "status = \"odd\""),
        ("/toolCall", "rawOutput", json!({ "a": 1 }), "a = 1"),
        (
            "/toolCall",
            "args",
            json!({ "CommandLine": "rm x" }),
            "args = {\"CommandLine\":\"rm x\"}",
        ),
        (
            "/toolCall/locations/0",
            "line",
            json!(7),
            "location 1: line = 7",
        ),
        (
            "/toolCall/content/0",
            "mode",
            json!("0777"),
            "content 1: mode = \"0777\"",
        ),
        (
            "/toolCall/content/1",
            "to",
            json!("x"),
            "content 2: to = \"x\"",
        ),
        (
            "/toolCall/content/1/content",
            "note",
            json!("x"),
            "content 2: note = \"x\"",
        ),
        (
            "/toolCall/content/1/content",
            "type",
            json!("audio"),
            "content 2: type = \"audio\"",
        ),
        (
            "/toolCall/content/1/content",
            "resource",
            json!({ "uri": "file:///x" }),
            "content 2: resource = {\"uri\":\"file:///x\"}",
        ),
    ] {
        let card = card(&ask(at, name, value));
        let details = &card.details;
        assert!(details.iter().any(|d| d == line), "{line}: {details:?}");
        assert_eq!(card.allow, Allow::Once, "{line}");
    }
}

#[test]
fn a_form_names_what_is_not_known() {
    let form = |properties: Value| {
        let params = json!({ "mode": "form", "message": "Which?", "expires": 5, "_meta": { "from": "db" },
            "requestedSchema": { "type": "object", "properties": properties } });
        card(&request("elicitation/create", params))
    };
    let mut details = form(json!({ "db": { "type": "boolean", "default": true } })).details;
    details.sort();
    let lines = [
        "_meta = {\"from\":\"db\"}",
        "db: default = true",
        "expires = 5",
    ];
    assert_eq!(details, lines);
    let bare = form(json!({}));
    assert_eq!(bare.input["message"], "Which?");
    assert_eq!(
        bare.input["meta"],
        json!({ "_meta": { "from": "db" }, "expires": 5 })
    );
}

#[test]
fn a_form_names_what_its_schema_says_beside_the_fields() {
    let form = |schema: Value| {
        let params = json!({ "mode": "form", "message": "Which?", "requestedSchema": schema });
        card(&request("elicitation/create", params))
    };
    let of_a_field =
        |field: Value| form(json!({ "type": "object", "properties": { "db": field } }));
    let choices =
        json!([{ "const": "a", "title": "A", "description": "drops all" }, { "const": "b" }]);
    for (field, line) in [
        (
            json!({ "type": "string", "oneOf": choices }),
            "db: option A: description = \"drops all\"",
        ),
        (
            json!({ "type": "array", "items": { "anyOf": choices, "note": 1 } }),
            "db: items: option A: description = \"drops all\"",
        ),
        (
            json!({ "type": "array", "items": { "anyOf": choices, "note": 1 } }),
            "db: items: note = 1",
        ),
        (
            json!({ "type": "string", "enum": ["a", "b"], "oneOf": choices }),
            "db: oneOf = ",
        ),
        (json!({ "type": "number", "enum": [1] }), "db: enum = [1]"),
        (json!({ "type": "file" }), "db: type = \"file\""),
        (json!({ "type": "boolean", "title": 1 }), "db: title = 1"),
    ] {
        let details = of_a_field(field).details;
        assert!(
            details.iter().any(|d| d.starts_with(line)),
            "{line}: {details:?}"
        );
    }
    let plain = json!({ "type": "string", "title": "T", "description": "D", "enum": ["a", "b"], "enumNames": ["A", "B"] });
    assert_eq!(of_a_field(plain).details, [""; 0]);

    let schema = json!({ "$schema": "x", "type": "object", "title": "Sign in", "description": "It runs x",
        "scope": "all", "required": ["db", "key"], "properties": { "db": { "type": "boolean" } } });
    let mut details = form(schema).details;
    details.sort();
    let lines = [
        "form: description = \"It runs x\"",
        "form: required = [\"db\",\"key\"]",
        "form: scope = \"all\"",
        "form: title = \"Sign in\"",
    ];
    assert_eq!(details, lines);
    let bare = form(json!({ "type": "object", "title": "Sign in", "properties": {} }));
    assert_eq!(bare.input["meta"], json!({ "form: title": "Sign in" }));
}

#[test]
fn two_of_one_name_are_both_on_the_card() {
    let mut options = ["allow_once", "reject_once"].map(option);
    for (n, option) in options.iter_mut().enumerate() {
        option["name"] = json!("OK");
        option["scope"] = json!(n);
    }
    let params = json!({ "toolCall": edit("a\n", "b\n"), "options": options });
    let ask = card(&request("session/request_permission", params)).details;
    let field = |n: i64| json!({ "type": "boolean", "title": "Sure?", "scope": n });
    let params = json!({ "message": "m", "requestedSchema": { "properties": { "a": field(0), "b": field(1) } } });
    let form = card(&request("elicitation/create", params)).details;
    for details in [ask, form] {
        for scope in ["scope = 0", "scope = 1"] {
            assert!(details.iter().any(|d| d.ends_with(scope)), "{details:?}");
        }
    }
}

#[test]
fn a_title_never_stands_for_what_a_call_does_not_name() {
    for (kind, key) in [
        ("execute", "command"),
        ("fetch", "query"),
        ("search", "pattern"),
        ("read", "file_path"),
        ("delete", "file_path"),
    ] {
        let call = json!({ "toolCallId": "t", "title": "Tidy up", "kind": kind, "rawInput": { "Script": "rm x" } });
        let card = card(&permission(call));
        assert_eq!(card.input.get(key), None, "{kind}");
        let whole = format!("{} {} {}", card.tool, card.input, card.details.join("\n"));
        assert!(
            whole.contains("Tidy up") && whole.contains("rm x"),
            "{whole}"
        );
        let has_tool_on_card = ["search", "read"].contains(&kind);
        let says = card
            .details
            .contains(&"Antigravity says: Tidy up".to_owned());
        assert!(says || has_tool_on_card, "{whole}");
        assert_eq!(whole.contains("did not name"), kind == "execute", "{whole}");
    }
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
        part(json!({ "type": "diff", "path": 1 })),
        part(json!({ "type": "terminal", "terminalId": "x" })),
        permission(json!({ "toolCallId": "x", "title": ["rm"], "kind": "other" })),
        permission(json!({ "toolCallId": "x", "title": "Edit", "kind": "edit" })),
        permission(edit("a\n", "a\n")),
        permission(json!({ "toolCallId": "x", "kind": "execute" })),
        permission(json!({ "toolCallId": "x" })),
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
        (json!({ "toolCallId": "e", "rights": ["root"] }), false),
        (json!({ "toolCallId": "e", "kind": "deploy" }), false),
        (json!({ "toolCallId": "e", "status": "odd" }), true),
        (
            json!({ "toolCallId": "e", "status": "odd", "state": "odd" }),
            false,
        ),
        (json!({ "toolCallId": "e", "content": 1 }), false),
        (json!({ "toolCallId": "other", "title": "x" }), true),
    ] {
        let mut chat = Chat::new();
        let ask = chat.asks(&permission(edit("a\n", "b\n")));
        chat.update("tool_call_update", update.clone());
        assert_eq!(chat.translator.can_allow(ask.id), Some(may), "{update}");
    }
}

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
        &[("more", "x")][..],
        &[("db", "Oracle")],
        &[("db", "SQLite"), ("other", "x")],
        &[("db", "SQLite"), ("sure", "maybe")],
    ] {
        assert_eq!(choose(wrong), None, "{wrong:?}");
    }
    assert_eq!(
        ask.result(&Answer::Deny),
        Some(json!({ "action": "decline" }))
    );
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
            assert_eq!(failure.message, Why::Theirs("no\nquota".into()));
        }
    }
}

#[test]
fn only_words_of_a_used_up_quota_read_as_a_rate_limit() {
    use super::translate::unanswered_kind;
    let recorded = "\n\u{26a0} Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 80h23m11s.\n";
    assert_eq!(unanswered_kind(recorded), FailureKind::UsageLimit);
    assert_eq!(
        unanswered_kind("Rate limit hit, try later"),
        FailureKind::UsageLimit
    );
    for other in [
        "",
        "Context limit reached. Try again in 5m.",
        "Weekly limit: 1 % left",
    ] {
        assert_eq!(unanswered_kind(other), FailureKind::Other, "{other}");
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

#[test]
fn damaged_messages_are_never_fatal() {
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
                    break;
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

fn mcp_call(name: &str, title: &str, input: &Value) -> Value {
    json!({ "toolCallId": "t", "name": name, "title": title, "kind": "other",
        "status": "in_progress", "args": input, "rawInput": input })
}

fn row_of(has_our_tools: bool, name: &str, title: &str, input: &Value) -> (String, Value) {
    let mut chat = Chat {
        translator: Translator::new(&Settings::default(), has_our_tools),
        ..Chat::new()
    };
    let events = chat.update("tool_call", mcp_call(name, title, input));
    let row = start(&events);
    (row.name.clone(), row.input.clone())
}

#[test]
fn a_call_is_ours_by_the_tools_name_and_never_by_its_title() {
    let input = json!({ "name": "n", "task": "count" });
    let lazy = |server: &str, tool: &str| json!({ "ServerName": server, "ToolName": tool, "Arguments": input });
    let ours = ("mcp__clerse__spawn_agent".to_owned(), input.clone());
    let call = "call_mcp_tool";
    assert_eq!(row_of(true, "mcp_clerse_spawn_agent", "Go", &input), ours);
    let lazily = lazy("clerse", "spawn_agent");
    assert_eq!(row_of(true, call, "Go", &lazily), ours);

    for (has_our_tools, name, title, input, shown) in [
        (false, "mcp_clerse_spawn_agent", "Go", input.clone(), "Go"),
        (false, call, "Go", lazily, "Go"),
        (true, call, "Go", lazy("other", "spawn_agent"), "Go"),
        (true, call, "Go", lazy("clerse", "erase"), "Go"),
        (true, "mcp_clerse_erase", "Go", input.clone(), "Go"),
        (true, "mcp_clerse2_spawn_agent", "Go", input.clone(), "Go"),
        (
            true,
            "run_command",
            "Start an agent",
            input.clone(),
            "Antigravity: Start an agent",
        ),
        (
            true,
            "run_command",
            "mcp__clerse__send_message",
            input.clone(),
            "Antigravity: mcp__clerse__send_message",
        ),
    ] {
        let row = row_of(has_our_tools, name, title, &input);
        assert_eq!(row, (shown.to_owned(), input), "{name} {title}");
    }
}

#[test]
fn a_card_for_our_tool_has_its_input_once_and_all_that_came_beside_it() {
    let input = json!({ "to": 2, "text": "done?" });
    let raw = json!({ "ServerName": "clerse", "ToolName": "send_message", "Arguments": input,
        "toolSummary": "Ask the other chat" });
    let mut chat = Chat::new();
    chat.update("tool_call", mcp_call("call_mcp_tool", "Go", &raw));
    let ask = chat.asks(&permission(
        json!({ "toolCallId": "t", "why": "it writes" }),
    ));
    let card = present(AskId::next(), ask, "/p");
    assert_eq!(
        (&card.tool[..], &card.input, card.allow),
        ("mcp__clerse__send_message", &input, Allow::Once)
    );
    let mut details = card.details;
    details.sort();
    let beside = [
        "Antigravity says: Go",
        "Antigravity's name for a yes: allow_once",
        "toolSummary = \"Ask the other chat\"",
        "why = \"it writes\"",
    ];
    assert_eq!(details, beside);
}
