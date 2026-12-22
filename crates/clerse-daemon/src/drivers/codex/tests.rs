//! The pure layers on real recordings (`dev/fixtures/codex/`), on broken input, and against the
//! pinned schema. The process side is in `tests/daemon/codex.rs`.

use super::connection::{Message, Routed};
use super::translate::{Ask, AskId, AskKind, Event, FailureKind, ToolOutcome, Translator, TurnEnd};
use super::wire::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dev/fixtures/codex")
}

/// What Codex wrote in a recording.
fn received(name: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(fixtures().join(format!("{name}.jsonl"))).unwrap();
    (text.lines())
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|l| l["dir"] == "recv")
        .map(|mut l| l["msg"].take())
        .collect()
}

fn parse(message: &Value) -> Incoming {
    parse_line(message.to_string().as_bytes())
}

fn routed(incoming: Incoming) -> Option<Routed> {
    let (thread_id, message) = match incoming {
        Incoming::Event { thread_id, event } => (thread_id, Message::Event(event)),
        Incoming::Request { id, request } => {
            (request.thread_id()?.to_owned(), Message::Ask(id, request))
        }
        _ => return None,
    };
    Some(Routed { thread_id, message })
}

/// The thread whose id ends with `thread`, as the connection would hand it over (with `child`).
fn translate(name: &str, thread: &str, child: &str) -> (Vec<Event>, Translator) {
    let id = |short: &str| format!("00000000-0000-0000-0000-000000000{short}");
    let (root, child) = (id(thread), id(child));
    let mut translator = Translator::new(&root);
    let mut out = VecDeque::new();
    for message in received(name) {
        if let Some(routed) = routed(parse(&message))
            && (routed.thread_id == root || routed.thread_id == child)
        {
            translator.push(routed, &mut out);
        }
    }
    (out.into(), translator)
}

/// One word or two per event, with the pieces of a text joined.
fn show(events: &[Event]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for event in events {
        let line = match event {
            Event::Text(t) => {
                let last = lines.last_mut().expect("text follows TextStart");
                assert!(last.starts_with("text:"), "{last}");
                last.push_str(t);
                continue;
            }
            Event::TextStart => "text:".into(),
            Event::TurnStart { .. } => "turn".into(),
            Event::ToolStart(t) => format!("start {:?} {}", t.kind, t.name),
            Event::ToolEnd(t) => format!("end {:?} {:?}", t.outcome, t.output),
            Event::Ask(_) => "ask".into(),
            Event::AskGone(_) => "ask gone".into(),
            Event::ChildStart { name, .. } => format!("child {name}"),
            Event::ChildEnd { interrupted, .. } => format!("child end {interrupted}"),
            Event::Child { event, .. } => match &**event {
                Event::Text(_) | Event::Context { .. } | Event::ResumeAt(_) => continue,
                event => format!("  {}", show(std::slice::from_ref(event))[0]),
            },
            Event::TurnEnd { end, .. } => match end {
                TurnEnd::Failed(f) => format!("failed {:?}", f.kind),
                end => format!("{end:?}"),
            },
            Event::Context { .. } | Event::ResumeAt(_) => continue,
            other => format!("{other:?}"),
        };
        lines.push(line);
    }
    lines
}

fn asks(events: &[Event]) -> Vec<&Ask> {
    (events.iter())
        .filter_map(|e| match e {
            Event::Ask(ask) => Some(ask),
            _ => None,
        })
        .collect()
}

#[test]
fn text_commands_asks_and_an_edit() {
    let (events, mut translator) = translate("approvals-edit", "001", "001");
    let shown = show(&events);
    assert_eq!(
        shown[..20],
        [
            "turn",
            "text:PINEAPPLE",
            "Completed",
            "turn",
            "start Search shell",
            "end Done \"notes.txt\\n\"",
            "text:notes.txt",
            "Completed",
            "turn",
            "start Command shell",
            "ask",
            "ask gone",
            "end Done \"\"",
            "text:done",
            "Completed",
            "turn",
            "start Command shell",
            "ask",
            "ask gone",
            "end Declined \"\"",
        ]
    );
    assert_eq!(
        shown[20..26],
        [
            "text:Refused.",
            "Completed",
            "turn",
            "start Edit edit",
            "end Done \"\"",
            "text:done",
        ]
    );
    let ask = asks(&events)[0];
    assert_eq!(ask.id, AskId::Request(RequestId::Number(0)));
    assert!(ask.can_allow);
    let AskKind::Command {
        command, reason, ..
    } = &ask.what
    else {
        panic!("{ask:?}");
    };
    assert_eq!(
        command.as_deref(),
        Some("/usr/bin/zsh -lc 'touch ../outside/a'")
    );
    assert!(reason.as_ref().unwrap().contains("outside the workspace"));
    let edit = (events.iter())
        .find_map(|e| match e {
            Event::ToolEnd(t) if !t.files.is_empty() => Some(&t.files),
            _ => None,
        })
        .unwrap();
    assert_eq!(edit[0].path, "/tmp/clerse-fixture/repo/notes.txt");
    let hunks = edit[0].hunks.as_ref().unwrap();
    assert_eq!(hunks[0].lines, [" alpha", "-beta", "+BETA", " gamma"]);
    assert_eq!(translator.take_leftovers(), []);
}

#[test]
fn a_subagent_is_a_child_with_its_own_events() {
    let (events, _) = translate("subagent-question", "030", "034");
    assert_eq!(
        show(&events),
        [
            "turn",
            "child list_files",
            "  turn",
            "start Agent wait",
            "  start Search shell",
            "  end Done \"notes.txt\\n\"",
            "  text:",
            "  Completed",
            "child end false",
            "end Done \"\"",
            "text:The directory contains `notes.txt`.",
            "Completed",
        ]
    );
}

#[test]
fn a_question_in_a_message_is_an_ask_and_not_text() {
    let (events, _) = translate("subagent-question", "041", "041");
    assert_eq!(show(&events)[..3], ["turn", "ask", "Completed"]);
    let ask = asks(&events)[0];
    assert!(matches!(ask.id, AskId::Message(_)) && !ask.can_allow);
    let AskKind::Question(questions) = &ask.what else {
        panic!("{ask:?}");
    };
    assert_eq!(questions[0].question, "What would you like help with?");
    assert_eq!(questions[0].options.len(), 4);
}

#[test]
fn an_interrupted_command_ends_once_and_its_terminal_is_left_to_stop() {
    let (events, mut translator) = translate("interrupt-steer", "051", "051");
    // The command's own end comes after the next turn has started: not shown again.
    assert_eq!(
        show(&events),
        [
            "turn",
            "start Command shell",
            "end Stopped \"\"",
            "Interrupted",
            "turn",
            "start Command shell",
            "end Done \"\"",
            "text:ONE TWO",
            "Completed",
        ]
    );
    let left = translator.take_leftovers();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].terminals, ["29024"]);
    assert_eq!(translator.take_leftovers(), []);
}

#[test]
fn tokens_are_those_of_the_turn_and_context_those_of_the_last_request() {
    let turns = |name, thread| {
        let (events, _) = translate(name, thread, thread);
        (events.iter())
            .filter_map(|e| match e {
                Event::TurnEnd { tokens, .. } => Some(tokens.map(|t| t.total)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // The thread's running totals were 14310 and 60515.
    assert_eq!(
        turns("interrupt-steer", "051"),
        [Some(14310), Some(60515 - 14310)]
    );
    // Resumed at 60515, ended at 76520.
    assert_eq!(turns("resume-badmodel", "051"), [Some(76520 - 60515)]);
    // A fork starts with its parent's count, which it never tells apart: only its one request.
    let (events, _) = translate("fork", "069", "069");
    let context = events.iter().find_map(|e| match e {
        Event::Context { used, max } => Some((*used, *max)),
        _ => None,
    });
    let (used, max) = context.unwrap();
    assert_eq!(max, Some(258_400));
    assert_eq!(turns("fork", "069"), [Some(used)]);
}

#[test]
fn an_unknown_model_fails_the_turn_with_a_typed_error() {
    let (events, _) = translate("resume-badmodel", "065", "065");
    let Some(Event::TurnEnd {
        end: TurnEnd::Failed(failure),
        ..
    }) = events.last()
    else {
        panic!("{events:?}");
    };
    assert_eq!(failure.kind, FailureKind::ModelNotFound);
    assert!(failure.message.contains("no-such-model"));
    assert!(!events.iter().any(|e| matches!(e, Event::ResumeAt(_))));
}

/// Feeds messages of thread `t`.
fn feed(translator: &mut Translator, messages: &[(&str, Value)]) -> Vec<Event> {
    let mut out = VecDeque::new();
    for (method, params) in messages {
        let mut message = json!({ "method": method, "params": params });
        message["params"]["threadId"] = json!("t");
        if method.contains("request") {
            message["id"] = json!(7);
        }
        translator.push(routed(parse(&message)).expect(method), &mut out);
    }
    out.into()
}

#[test]
fn an_edit_ask_carries_the_diff_of_every_file() {
    let item = json!({ "type": "fileChange", "id": "e", "status": "inProgress", "changes": [
        { "path": "/a", "kind": { "type": "update", "move_path": null }, "diff": "@@ -1 +1 @@\n-a\n+b\n" },
        { "path": "/new", "kind": { "type": "add" }, "diff": "x\ny\n" },
        { "path": "/odd", "kind": { "type": "from-the-future" }, "diff": "?" },
    ] });
    let events = feed(
        &mut Translator::new("t"),
        &[
            ("item/started", json!({ "item": item })),
            (
                "item/fileChange/requestApproval",
                json!({ "itemId": "e", "grantRoot": "/r" }),
            ),
            // The turn ends with the ask still open.
            (
                "turn/completed",
                json!({ "turn": { "id": "x", "status": "interrupted" } }),
            ),
        ],
    );
    let ask = asks(&events)[0];
    assert_eq!(ask.tool_id.as_deref(), Some("e"));
    let AskKind::Edit {
        files, grant_root, ..
    } = &ask.what
    else {
        panic!("{ask:?}");
    };
    assert_eq!(grant_root.as_deref(), Some("/r"));
    let lines = |n: usize| files[n].hunks.as_ref().map(|h| h[0].lines.clone());
    assert_eq!(lines(0).unwrap(), ["-a", "+b"]);
    assert_eq!(lines(1).unwrap(), ["+x", "+y"]);
    assert_eq!(lines(2), None);
    assert!(!ask.can_allow, "one file's change cannot be shown");
    assert!(events.contains(&Event::AskGone(AskId::Request(RequestId::Number(7)))));
}

#[test]
fn thinking_output_plan_and_retries() {
    let delta =
        |index: i64, text: &str| json!({ "itemId": "r", "summaryIndex": index, "delta": text });
    let command = |status: &str| {
        json!({ "item": { "type": "commandExecution", "id": "c", "processId": "9",
            "command": "make", "status": status, "exitCode": 2, "aggregatedOutput": "no" } })
    };
    let events = feed(
        &mut Translator::new("t"),
        &[
            ("item/reasoning/summaryTextDelta", delta(0, "a")),
            // The same thought in full: not shown twice.
            (
                "item/reasoning/textDelta",
                json!({ "itemId": "r", "contentIndex": 0, "delta": "x" }),
            ),
            ("item/reasoning/summaryTextDelta", delta(1, "b")),
            (
                "item/completed",
                json!({ "item": { "type": "reasoning", "id": "r", "summary": ["a", "b"] } }),
            ),
            (
                "item/completed",
                json!({ "item": { "type": "reasoning", "id": "r2", "summary": ["c"] } }),
            ),
            ("item/started", command("inProgress")),
            (
                "item/commandExecution/outputDelta",
                json!({ "itemId": "c", "delta": "n" }),
            ),
            ("item/completed", command("failed")),
            (
                "turn/plan/updated",
                json!({ "plan": [{ "step": "one", "status": "inProgress" }] }),
            ),
            (
                "error",
                json!({ "willRetry": true, "error": { "message": "m",
                "codexErrorInfo": { "responseStreamDisconnected": { "httpStatusCode": 500 } } } }),
            ),
        ],
    );
    let thought: String = (events.iter())
        .filter_map(|e| match e {
            Event::Thinking(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(thought, "a\n\nb\n\nc");
    let rest = &events[events.len() - 5..];
    assert!(
        matches!(&rest[1], Event::ToolOutput { text, .. } if text == "n"),
        "{rest:?}"
    );
    assert!(matches!(&rest[2], Event::ToolEnd(t)
        if t.outcome == ToolOutcome::Failed && t.exit_code == Some(2) && t.output == "no"));
    assert!(matches!(&rest[3], Event::Plan(p) if p[0].status == Status::InProgress));
    assert!(matches!(&rest[4], Event::Retrying(f) if f.kind == FailureKind::Connection));
}

#[test]
fn a_command_that_outlives_a_finished_turn_is_in_the_background() {
    let mut translator = Translator::new("t");
    let item = json!({ "item": { "type": "commandExecution", "id": "c", "processId": "9" } });
    let events = feed(
        &mut translator,
        &[
            ("item/started", item),
            (
                "turn/completed",
                json!({ "turn": { "id": "x", "status": "completed" } }),
            ),
        ],
    );
    assert!(matches!(&events[1], Event::ToolEnd(t) if t.outcome == ToolOutcome::Background));
    assert_eq!(
        translator.take_leftovers(),
        [],
        "the user's server must not be stopped"
    );
}

#[test]
fn usage_windows_are_fractions_and_milliseconds() {
    let update = json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": {
        "limitId": "codex", "primary": { "usedPercent": 25, "windowDurationMins": 300, "resetsAt": 1797926668 },
        "secondary": null } } });
    let Incoming::RateLimits(limits) = parse(&update) else {
        panic!("not limits");
    };
    let windows: Vec<_> = super::translate::limit_windows(&limits).collect();
    assert_eq!(windows.len(), 1);
    assert_eq!((windows[0].used, windows[0].minutes), (0.25, Some(300)));
    assert_eq!(windows[0].resets_at, Some(1_797_926_668_000));
}

fn request(method: &str, params: Value) -> ServerRequest {
    match parse(&json!({ "id": 1, "method": method, "params": params })) {
        Incoming::Request { request, .. } => request,
        other => panic!("{other:?}"),
    }
}

#[test]
fn answers_hold_for_one_request_only() {
    let ids = |more: Value| {
        let mut ids = json!({ "threadId": "t", "itemId": "i", "serverName": "s",
            "command": "ls", "message": "m" });
        (ids.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        ids
    };
    let command = request("item/commandExecution/requestApproval", ids(json!({})));
    assert_eq!(
        command.result(&Answer::Allow),
        Some(json!({ "decision": "accept" }))
    );
    assert_eq!(
        command.result(&Answer::Deny),
        Some(json!({ "decision": "decline" }))
    );
    assert_eq!(command.result(&Answer::Choices(BTreeMap::new())), None);

    let wanted = json!({ "permissions": { "network": { "enabled": true }, "fileSystem": null } });
    let rights = request("item/permissions/requestApproval", ids(wanted));
    assert_eq!(
        rights.result(&Answer::Allow),
        Some(json!({ "permissions": { "network": { "enabled": true } }, "scope": "turn" }))
    );
    let nothing = Some(json!({ "permissions": {}, "scope": "turn" }));
    assert_eq!(rights.result(&Answer::Deny), nothing);

    let question = request("item/tool/requestUserInput", ids(json!({})));
    let picked = BTreeMap::from([("q".to_owned(), vec!["A".to_owned()])]);
    assert_eq!(
        question.result(&Answer::Choices(picked)),
        Some(json!({ "answers": { "q": { "answers": ["A"] } } }))
    );
    assert_eq!(question.result(&Answer::Allow), None);

    let form = |fields: Value| {
        let schema = json!({ "mode": "form", "requestedSchema": { "properties": fields } });
        request("mcpServer/elicitation/request", ids(schema))
    };
    assert!(form(json!({})).result(&Answer::Allow).is_some());
    let with_fields = form(json!({ "name": { "type": "string" } }));
    assert_eq!(with_fields.result(&Answer::Allow), None);
    assert_eq!(
        with_fields.result(&Answer::Deny).unwrap()["action"],
        "decline"
    );

    // Older, unknown or unreadable requests are never something to allow.
    for (method, params) in [
        ("execCommandApproval", ids(json!({}))),
        (
            "item/commandExecution/requestApproval",
            json!({ "itemId": "i" }),
        ),
    ] {
        let request = request(method, params);
        assert!(matches!(request, ServerRequest::Unsupported { .. }));
        assert_eq!(request.result(&Answer::Allow), None);
    }
}

/// What the user cannot be shown is not offered for "Allow", and `result` refuses it too.
#[test]
fn an_ask_that_hides_something_can_only_be_denied() {
    let command = "item/commandExecution/requestApproval";
    let file = "item/fileChange/requestApproval";
    let rights = "item/permissions/requestApproval";
    let server = "mcpServer/elicitation/request";
    let host = json!({ "host": "h", "protocol": "https" });
    let net = json!({ "network": { "enabled": true } });
    for (method, allow, fields) in [
        (command, true, json!({ "command": "ls" })),
        (command, true, json!({ "command": "ls", "kind": "command" })),
        (
            command,
            true,
            json!({ "command": "y", "kind": "writeStdin" }),
        ),
        (command, true, json!({ "networkApprovalContext": host })),
        (command, false, json!({})),
        (command, false, json!({ "command": " " })),
        (command, false, json!({ "command": ["ls"] })),
        (
            command,
            false,
            json!({ "command": "ls", "kind": "humanCommand" }),
        ),
        (command, false, json!({ "command": "ls", "kind": 1 })),
        (command, false, json!({ "command": "ls", "cwd": {} })),
        (
            command,
            false,
            json!({ "command": "ls", "networkApprovalContext": "h" }),
        ),
        (
            command,
            false,
            json!({ "command": ["ls"], "networkApprovalContext": host }),
        ),
        (file, true, json!({ "grantRoot": null })),
        (file, false, json!({ "grantRoot": ["/"] })),
        (rights, true, json!({ "permissions": net })),
        (rights, false, json!({ "permissions": "all" })),
        (rights, false, json!({ "permissions": net, "cwd": 1 })),
        (server, true, json!({ "mode": "form", "message": "m" })),
        (
            server,
            true,
            json!({ "mode": "url", "message": "m", "url": "u" }),
        ),
        (
            server,
            false,
            json!({ "mode": "url", "message": "m", "url": 1 }),
        ),
        (server, false, json!({ "mode": "form" })),
        (
            server,
            false,
            json!({ "mode": "form", "message": "m",
            "requestedSchema": { "properties": ["name"] } }),
        ),
        (
            server,
            false,
            json!({ "mode": "openai/form", "message": "m",
            "requestedSchema": { "fields": ["name"] } }),
        ),
        (
            server,
            false,
            json!({ "mode": "openai/userVerification", "title": "t" }),
        ),
    ] {
        let mut params = fields.clone();
        for (key, id) in [("threadId", "t"), ("itemId", "i"), ("serverName", "s")] {
            params[key] = json!(id);
        }
        let request = request(method, params);
        assert_eq!(request.can_allow(), allow, "{method} {fields}");
        assert_eq!(request.result(&Answer::Allow).is_some(), allow, "{fields}");
        assert!(request.result(&Answer::Deny).is_some(), "{fields}");
    }
}

#[test]
fn an_ask_shows_what_it_is_about() {
    let what = |method: &str, params: Value| {
        let events = feed(&mut Translator::new("t"), &[(method, params)]);
        let ask = asks(&events)[0].clone();
        (ask.can_allow, ask.what)
    };
    let command = "item/commandExecution/requestApproval";
    let input = json!({ "itemId": "i", "kind": "writeStdin", "command": "y" });
    let (_, AskKind::Command { input, .. }) = what(command, input) else {
        panic!("not a command");
    };
    assert!(input);

    let server = "mcpServer/elicitation/request";
    let meta = json!({ "tool": "drop_table", "arguments": { "name": "users" } });
    let tool = json!({ "serverName": "db", "mode": "form", "message": "Run?", "_meta": meta });
    let (true, AskKind::Server { meta: shown, .. }) = what(server, tool) else {
        panic!("not a server's ask");
    };
    assert_eq!(shown, meta);
    let verify = json!({ "serverName": "s", "mode": "openai/userVerification",
        "title": "Pay", "description": "5 euro" });
    let (false, AskKind::Server { message, .. }) = what(server, verify) else {
        panic!("not a server's ask");
    };
    assert_eq!(message, "Pay\n5 euro");

    // An edit whose files Codex never told us about.
    let edit = what("item/fileChange/requestApproval", json!({ "itemId": "e" }));
    assert!(!edit.0, "{edit:?}");
}

#[test]
fn a_large_edit_is_shown_whole_when_it_is_asked_about() {
    let item = json!({ "type": "fileChange", "id": "e", "changes": [
        { "path": "/new", "kind": { "type": "add" }, "diff": "x\n".repeat(100_000) } ] });
    let events = feed(
        &mut Translator::new("t"),
        &[
            ("item/started", json!({ "item": item })),
            ("item/fileChange/requestApproval", json!({ "itemId": "e" })),
        ],
    );
    let ask = asks(&events)[0];
    let AskKind::Edit { files, .. } = &ask.what else {
        panic!("{ask:?}");
    };
    assert!(ask.can_allow);
    assert_eq!(files[0].hunks.as_ref().unwrap()[0].lines.len(), 100_000);
}

/// Every message of every recording, damaged in many ways: nothing may panic, and a message whose
/// ids survive is still understood.
#[test]
fn broken_messages_are_never_fatal() {
    // xorshift: the same damage in every run.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below.max(1) as u64) as usize
    };
    let mut translator = Translator::new("t");
    let mut out = VecDeque::new();
    let mut understood = 0;
    for name in [
        "approvals-edit",
        "subagent-question",
        "interrupt-steer",
        "resume-badmodel",
        "fork",
        "models-limits",
    ] {
        for message in received(name) {
            let message = sorted(message);
            let line = message.to_string();
            for _ in 0..20 {
                let mut bytes = line.clone().into_bytes();
                match random(3) {
                    0 => bytes.truncate(random(bytes.len())),
                    1 => {
                        let at = random(bytes.len());
                        bytes[at] = random(256) as u8;
                    }
                    _ => {
                        let mut changed = message.clone();
                        damage(&mut changed, &mut random);
                        bytes = changed.to_string().into_bytes();
                    }
                }
                if let Some(routed) = routed(parse_line(&bytes)) {
                    understood += 1;
                    translator.push(routed, &mut out);
                }
                out.clear();
                translator.take_leftovers();
            }
        }
    }
    assert!(
        understood > 1000,
        "only {understood} damaged messages were understood"
    );
    for junk in [
        "",
        "null",
        "[]",
        "{}",
        "7",
        "\"x\"",
        "{\"id\":null}",
        "\u{0}",
    ] {
        assert_eq!(parse_line(junk.as_bytes()), Incoming::Ignored, "{junk:?}");
    }
    let deep = "[".repeat(100_000);
    assert_eq!(parse_line(deep.as_bytes()), Incoming::Ignored);
}

/// The same message with its keys in alphabetical order. Built with the UI, `serde_json` keeps the
/// recording's order; without this the same seed would damage other bytes than in a daemon-only build.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.into_iter().collect();
            fields.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(fields.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Value::Array(entries) => Value::Array(entries.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// Replaces one value somewhere in `value` with one of another type.
fn damage(value: &mut Value, random: &mut impl FnMut(usize) -> usize) {
    let inner = match value {
        Value::Object(fields) if !fields.is_empty() => {
            let at = random(fields.len());
            fields.values_mut().nth(at)
        }
        Value::Array(entries) if !entries.is_empty() => {
            let at = random(entries.len());
            entries.get_mut(at)
        }
        _ => None,
    };
    if let Some(inner) = inner
        && random(4) > 0
    {
        return damage(inner, random);
    }
    let others = [
        Value::Null,
        json!(-1),
        json!(1.5e300),
        json!("text"),
        json!([[]]),
        json!({ "type": 3 }),
    ];
    *value = others[random(others.len())].clone();
}

#[test]
fn the_end_of_a_turn_survives_fields_we_cannot_read() {
    let turn = json!({ "id": "x", "status": "failed", "durationMs": "soon", "error": 1 });
    let message = json!({ "method": "turn/completed",
        "params": { "threadId": "t", "turnId": 4, "turn": turn, "new": {} } });
    let Some(routed) = routed(parse(&message)) else {
        panic!("lost");
    };
    let Message::Event(ThreadEvent::TurnCompleted(turn)) = routed.message else {
        panic!("{routed:?}");
    };
    assert_eq!((turn.status, turn.error), (Status::Failed, None));
}

/// Our requests against the pinned schema: no unknown field, no missing one.
#[test]
fn requests_match_the_pinned_schema() {
    let options = ThreadOptions {
        cwd: "/p".into(),
        model: Some("m".into()),
        effort: Some("low".into()),
        access: Access::Auto,
        config: Map::new(),
    };
    let thread_id = || "t".to_owned();
    let resume = Open::Resume {
        thread_id: thread_id(),
    };
    let fork = Open::Fork {
        thread_id: thread_id(),
        last_turn_id: Some("x".into()),
        ephemeral: true,
    };
    let turn = TurnStart {
        thread_id: thread_id(),
        input: vec![
            Input::Text { text: "hi".into() },
            Input::LocalImage { path: "/i".into() },
        ],
        model: Some("m".into()),
        effort: Some("low".into()),
        access: Some(Access::Bypass),
    };
    for (schema, params) in [
        ("ThreadStartParams", Open::New.request(&options).1),
        ("ThreadResumeParams", resume.request(&options).1),
        ("ThreadForkParams", fork.request(&options).1),
        ("TurnStartParams", turn.params()),
    ] {
        let path = fixtures().join(format!("schema/{schema}.json"));
        let schema: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let sent = params.as_object().unwrap();
        for key in sent.keys() {
            assert!(
                !schema["properties"][key].is_null(),
                "{key} is not in {}",
                schema["title"]
            );
        }
        for key in schema["required"].as_array().into_iter().flatten() {
            assert!(sent.contains_key(key.as_str().unwrap()), "{key} is missing");
        }
    }
    // The values themselves, as recorded.
    let start = Open::New.request(&options).1;
    assert_eq!(start["sandbox"], "workspace-write");
    assert_eq!(start["approvalPolicy"], "on-request");
    assert_eq!(start["approvalsReviewer"], "user");
    assert_eq!(
        turn.params()["input"][0],
        json!({ "type": "text", "text": "hi" })
    );
    assert_eq!(turn.params()["input"][1]["type"], "localImage");
    assert_eq!(turn.params()["sandboxPolicy"]["type"], "dangerFullAccess");
}

#[test]
fn an_opened_thread_tells_its_real_access() {
    let opened = |name: &str| {
        (received(name).iter())
            .filter_map(|m| Opened::parse(&m["result"]))
            .map(|o| (o.model.unwrap(), o.access))
            .collect::<Vec<_>>()
    };
    let luna = |access| ("gpt-6-luna".to_owned(), Some(access));
    assert_eq!(opened("approvals-edit"), [luna(Access::Auto)]);
    assert_eq!(opened("fork"), [luna(Access::Aside)]);
}

#[test]
fn a_wider_sandbox_is_not_the_access_we_name() {
    for name in ["approvals-edit", "fork"] {
        let messages = received(name);
        let opened = (messages.iter())
            .map(|m| &m["result"])
            .find(|r| r["sandbox"].is_object())
            .unwrap();
        let access = |path: &str, value: Value| {
            let mut changed = opened.clone();
            *changed.pointer_mut(path).expect(path) = value;
            Opened::parse(&changed).unwrap().access
        };
        assert!(access("/runtimeWorkspaceRoots", json!([])).is_some());
        assert_eq!(access("/runtimeWorkspaceRoots", json!(["/"])), None);
        assert_eq!(access("/sandbox/networkAccess", json!(true)), None);
        assert_eq!(access("/sandbox/networkAccess", json!("enabled")), None);
        if name == "approvals-edit" {
            assert_eq!(access("/sandbox/writableRoots", json!(["/home"])), None);
        }
    }
}

/// The full check is `dev/scripts/tools/codex-fixtures.py --check`.
#[test]
fn recordings_name_nobody() {
    for file in std::fs::read_dir(fixtures()).unwrap() {
        let path = file.unwrap().path();
        if !path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains('@') || !text.contains(".com"),
            "{path:?}: an email?"
        );
        for (at, _) in text.match_indices("/home/") {
            assert!(
                text[at..].starts_with("/home/user"),
                "{path:?}: a home folder"
            );
        }
    }
}
