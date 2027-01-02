use super::asks::present;
use super::connection::{Message, Routed, State};
use super::translate::{
    Ask, AskKind, Event, FailureKind, ToolEnd, ToolOutcome, ToolStart, Translator, TurnEnd, Why,
    usage,
};
use super::wire::*;
use crate::drivers::event::AskId;
use crate::drivers::harm::{harmed, harms};
use crate::drivers::rpc::message;
use clerse_protocol::{EndReason, ToolKind};
use proptest::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dev/fixtures/codex")
}

fn received(name: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(fixtures().join(format!("{name}.jsonl"))).unwrap();
    (text.lines())
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|l| l["dir"] == "recv")
        .map(|mut l| l["msg"].take())
        .collect()
}

fn unread_request(line: &[u8]) -> Option<RequestId> {
    match message::unread(line, line) {
        message::Line::UnreadRequest(id) => Some(id),
        _ => None,
    }
}

fn parse(message: &Value) -> Incoming {
    parse_line(message.to_string().as_bytes())
}

fn read(incoming: &Incoming) -> bool {
    match incoming {
        Incoming::Event { .. } => true,
        Incoming::Request { request, .. } => request.thread_id().is_some(),
        _ => false,
    }
}

fn translate(name: &str, thread: &str, child: &str) -> Vec<Event> {
    let id = |short: &str| format!("00000000-0000-0000-0000-000000000{short}");
    let (root, child) = (id(thread), id(child));
    let mut translator = Translator::new(&root);
    let mut router = State::default();
    let mut out = VecDeque::new();
    for message in received(name) {
        for routed in router.route(parse(&message)) {
            if routed.thread_id == root || routed.thread_id == child {
                translator.sent(true);
                translator.push(routed, &mut out);
            }
        }
    }
    out.into()
}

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
            Event::Child { event, .. } => match &**event {
                Event::Text(_) | Event::BlockEnd | Event::Context { .. } | Event::ResumeAt(_) => {
                    continue;
                }
                event => format!("  {}", show(std::slice::from_ref(event))[0]),
            },
            Event::TurnEnd { end, .. } => match end {
                TurnEnd::Failed(f) => format!("failed {:?}", f.kind),
                end => format!("{end:?}"),
            },
            Event::BlockEnd | Event::Context { .. } | Event::ResumeAt(_) => continue,
            other => format!("{other:?}"),
        };
        lines.push(line);
    }
    lines
}

fn starts(events: &[Event]) -> Vec<&ToolStart> {
    (events.iter())
        .filter_map(|e| match e {
            Event::ToolStart(start) => Some(start),
            _ => None,
        })
        .collect()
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
    let events = translate("approvals-edit", "001", "001");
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
    let gone = events.iter().find(|e| matches!(e, Event::AskGone(_)));
    assert_eq!(gone, Some(&Event::AskGone(ask.id)));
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
    assert_eq!(
        edit[0].hunks[0].lines,
        [" alpha", "-beta", "+BETA", " gamma"]
    );
}

#[test]
fn a_subagent_is_a_child_with_its_own_events() {
    let events = translate("subagent-question", "030", "034");
    assert_eq!(
        show(&events),
        [
            "turn",
            "start Agent agent",
            "  turn",
            "  start Search shell",
            "  end Done \"notes.txt\\n\"",
            "  text:",
            "  Completed",
            "end Done \"The directory contains `notes.txt`.\"",
            "text:The directory contains `notes.txt`.",
            "Completed",
        ]
    );
}

#[test]
fn a_subagent_is_one_agent_call() {
    let events = translate("subagent-question", "030", "034");
    let calls = starts(&events);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let child = "00000000-0000-0000-0000-000000000034";
    assert_eq!((calls[0].kind, &calls[0].id[..]), (ToolKind::Agent, child));
    let model = "gpt-6-luna";
    let input = json!({ "description": "list_files", "subagent_type": null, "model": model });
    assert_eq!(calls[0].input, input);

    let activity = |kind: &str| {
        let item = json!({ "type": "subAgentActivity", "kind": kind,
            "agentThreadId": "c", "agentPath": "/root/lister" });
        ("item/completed", json!({ "item": item }))
    };
    let start = "start Agent agent";
    let shown = |kinds: &[&str]| {
        let mut messages: Vec<_> = kinds.iter().map(|kind| activity(kind)).collect();
        let end = json!({ "turn": { "id": "x", "status": "interrupted" } });
        messages.push(("turn/completed", end));
        show(&feed(&mut Translator::new("t"), &messages))
    };
    let stopped = [start, "end Stopped \"\"", "Interrupted"];
    assert_eq!(shown(&["started", "interacted"]), stopped);
    assert_eq!(shown(&["started", "interrupted"]), stopped);
    let done = [start, "end Done \"\"", "Interrupted"];
    let again = ["started", "completed", "interacted", "completed"];
    assert_eq!(shown(&again), done);
    assert_eq!(shown(&["completed"]), ["Interrupted"]);
}

#[test]
fn a_question_in_a_message_is_a_finished_question_call() {
    let events = translate("subagent-question", "041", "041");
    assert_eq!(
        show(&events)[..4],
        [
            "turn",
            "start Question question",
            "end Done \"\"",
            "Completed"
        ]
    );
    let questions = &starts(&events)[0].input["questions"];
    assert_eq!(questions.as_array().unwrap().len(), 1);
    assert_eq!(questions[0]["question"], "What would you like help with?");
    let labels: Vec<_> = (questions[0]["options"].as_array().unwrap().iter())
        .map(|o| o["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels.len(), 4);
    assert_eq!(labels[0], "Writing or editing");
}

#[test]
fn an_interrupted_command_ends_once() {
    let events = translate("interrupt-steer", "051", "051");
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
}

#[test]
fn a_stopped_command_keeps_what_it_wrote() {
    let command = json!({ "type": "commandExecution", "id": "c", "command": "make" });
    let wrote = |text: &str| {
        let delta = json!({ "itemId": "c", "delta": text });
        ("item/commandExecution/outputDelta", delta)
    };
    let mut late = command.clone();
    late["aggregatedOutput"] = json!("1\n2\n3\n");
    let messages = [
        ("turn/started", json!({ "turn": { "id": "x" } })),
        ("item/started", json!({ "item": command })),
        wrote("1\n"),
        wrote("2\n"),
        (
            "turn/completed",
            json!({ "turn": { "id": "x", "status": "interrupted" } }),
        ),
        ("item/completed", json!({ "item": late })),
    ];
    let events = feed(&mut Translator::new("t"), &messages);
    let ends: Vec<_> = (events.iter())
        .filter_map(|e| match e {
            Event::ToolEnd(end) => Some((end.outcome, end.output.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(ends, [(ToolOutcome::Stopped, "1\n2\n")]);
}

#[test]
fn a_compaction_that_codex_makes_by_itself_has_a_line_from_its_begin_to_its_end() {
    let item = json!({ "item": { "type": "contextCompaction", "id": "z" } });
    let begun = ("item/started", item.clone());
    let ended = ("item/completed", item);
    let row = ["start Other Compact history", "end Done \"\""];
    let shown = |messages: &[_]| show(&feed(&mut Translator::new("t"), messages));
    assert_eq!(shown(std::slice::from_ref(&begun)), row[..1]);
    assert_eq!(shown(&[begun, ended.clone()]), row);
    assert_eq!(shown(&[ended]), row);
}

#[test]
fn tokens_are_those_of_the_turn_and_context_those_of_the_last_request() {
    let turns = |name, thread| {
        let events = translate(name, thread, thread);
        (events.iter())
            .filter_map(|e| match e {
                Event::TurnEnd { tokens, .. } => Some(tokens.map(|t| t.total)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        turns("interrupt-steer", "051"),
        [Some(14310), Some(60515 - 14310)]
    );
    assert_eq!(turns("resume-badmodel", "051"), [Some(76520 - 60515)]);
    let events = translate("fork", "069", "069");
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
    let events = translate("resume-badmodel", "065", "065");
    let Some(Event::TurnEnd {
        end: TurnEnd::Failed(failure),
        ..
    }) = events.last()
    else {
        panic!("{events:?}");
    };
    assert_eq!(failure.kind, FailureKind::ModelNotFound);
    assert!(matches!(&failure.message, Why::Theirs(text) if text.contains("no-such-model")));
    assert!(!events.iter().any(|e| matches!(e, Event::ResumeAt(_))));
}

fn feed(translator: &mut Translator, messages: &[(&str, Value)]) -> Vec<Event> {
    let mut router = State::default();
    let mut out = VecDeque::new();
    for (method, params) in messages {
        let mut message = json!({ "method": method, "params": params });
        message["params"]["threadId"] = json!("t");
        if method.contains("request") {
            message["id"] = json!(7);
        }
        let incoming = parse(&message);
        assert!(read(&incoming), "{method}");
        for routed in router.route(incoming) {
            translator.sent(true);
            translator.push(routed, &mut out);
        }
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
    assert!(events.contains(&Event::AskGone(ask.id)));
    assert!(events.iter().any(|e| matches!(e, Event::ToolEnd(end)
        if end.outcome == ToolOutcome::Stopped && end.files.is_empty())));
}

#[test]
fn a_move_whose_target_cannot_be_read_cannot_be_allowed() {
    let can_allow = |target: Value| {
        let item = json!({ "type": "fileChange", "id": "e", "status": "inProgress", "changes": [
            { "path": "/a", "kind": { "type": "update", "move_path": target },
              "diff": "@@ -1 +1 @@\n-a\n+b\n" },
        ] });
        let events = feed(
            &mut Translator::new("t"),
            &[
                ("item/started", json!({ "item": item })),
                ("item/fileChange/requestApproval", json!({ "itemId": "e" })),
            ],
        );
        asks(&events)[0].can_allow
    };
    assert!(can_allow(json!(null)));
    assert!(can_allow(json!("/b")));
    assert!(!can_allow(json!({ "to": "/b" })));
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
    let thoughts: String = (events.iter())
        .filter_map(|e| match e {
            Event::Thinking(t) => Some(t.as_str()),
            Event::BlockEnd => Some("|"),
            _ => None,
        })
        .collect();
    assert_eq!(thoughts, "a\n\nb|c|", "each thought ends once");
    let rest = &events[events.len() - 5..];
    assert!(
        matches!(&rest[1], Event::ToolOutput { text, .. } if text == "n"),
        "{rest:?}"
    );
    assert!(matches!(&rest[2], Event::ToolEnd(t)
        if t.outcome == ToolOutcome::Failed && t.exit_code == Some(2) && t.output == "no"));
    assert!(matches!(&rest[3], Event::Plan(p) if p[0].status == Status::InProgress));
    assert!(matches!(&rest[4], Event::Retrying(FailureKind::Connection)));
}

#[test]
fn a_message_ends_once_whether_or_not_it_was_streamed() {
    let message = |id: &str, text: &str| {
        let item = json!({ "type": "agentMessage", "id": id, "text": text });
        ("item/completed", json!({ "item": item }))
    };
    let delta = json!({ "itemId": "a", "delta": "one" });
    let events = feed(
        &mut Translator::new("t"),
        &[
            ("item/agentMessage/delta", delta),
            message("a", "one"),
            message("b", "two"),
            message("c", ""),
        ],
    );
    let text = |t: &str| Event::Text(t.into());
    let (start, end) = (Event::TextStart, Event::BlockEnd);
    let expected = [
        start.clone(),
        text("one"),
        end.clone(),
        start,
        text("two"),
        end,
    ];
    assert_eq!(events, expected);
}

#[test]
fn a_command_that_outlives_a_finished_turn_is_in_the_background() {
    for terminal in [json!("9"), Value::Null] {
        let item = json!({ "type": "commandExecution", "id": "c", "processId": terminal });
        let end = |status: &str| {
            let turn = json!({ "turn": { "id": "x", "status": status } });
            let started = ("item/started", json!({ "item": item }));
            feed(
                &mut Translator::new("t"),
                &[started, ("turn/completed", turn)],
            )
        };
        let outcome = |events: &[Event]| match &events[1] {
            Event::ToolEnd(end) => end.outcome,
            other => panic!("{other:?}"),
        };
        assert_eq!(outcome(&end("completed")), ToolOutcome::Background);
        assert_eq!(outcome(&end("interrupted")), ToolOutcome::Stopped);
    }
}

#[test]
fn a_command_belongs_to_the_turn_that_a_stop_would_end_it_with() {
    let start = |id: Value| ("turn/started", json!({ "turn": { "id": id } }));
    let command = json!({ "type": "commandExecution", "id": "c", "command": "make" });
    let run = || ("item/started", json!({ "item": command }));
    let stop = || {
        let turn = json!({ "turn": { "id": "x", "status": "interrupted" } });
        ("turn/completed", turn)
    };
    let row = "start Command shell";
    for messages in [
        vec![run(), start(json!("x")), stop()],
        vec![start(json!("x")), run(), start(json!("x")), stop()],
        vec![start(json!("x")), run(), start(json!(1)), stop()],
    ] {
        let mut shown = show(&feed(&mut Translator::new("t"), &messages));
        shown.retain(|line| line != "turn");
        assert_eq!(shown, [row, "end Stopped \"\"", "Interrupted"]);
    }
    let messages = [start(json!("w")), run(), start(json!("x")), stop()];
    let shown = show(&feed(&mut Translator::new("t"), &messages));
    let background = "end Background \"\"";
    let left = r#"LeftRunning { id: "c", command: "make", output: "" }"#;
    assert_eq!(
        shown,
        ["turn", row, background, left, "turn", "Interrupted"]
    );
}

#[test]
fn a_command_left_running_is_told_until_it_ends() {
    let events = translate("background-terminals", "073", "073");
    let left = events.iter().filter_map(|e| match e {
        Event::LeftRunning {
            id,
            command,
            output,
        } => Some((&command[2..6], id.as_str(), output.as_str())),
        _ => None,
    });
    let left: Vec<_> = left.collect();
    assert_eq!(left.len(), 3);
    assert!(left.iter().all(|(_, _, output)| output.is_empty()));
    let ends = |name: &str| {
        let id = left.iter().find(|l| l.0 == name).unwrap().1;
        let mut pieces = 0;
        let end = events.iter().find_map(|e| match e {
            Event::LeftOutput { id: of, .. } if of == id => {
                pieces += 1;
                None
            }
            Event::LeftEnded {
                id: of,
                outcome,
                exit_code,
                output,
            } if of == id => Some((*outcome, *exit_code, output.lines().count())),
            _ => None,
        });
        (pieces, end)
    };
    assert_eq!(ends("ends"), (19, Some((ToolOutcome::Failed, Some(3), 20))));
    assert_eq!(
        ends("stop"),
        (21, Some((ToolOutcome::Failed, Some(-1), 22)))
    );
    assert_eq!(ends("left").1, None);

    let item = |more: Value| {
        let mut item = json!({ "type": "commandExecution", "id": "c", "command": "make" });
        item.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        json!({ "turnId": "x", "item": item })
    };
    let wrote = |text: &str| {
        let delta = json!({ "itemId": "c", "turnId": "x", "delta": text });
        ("item/commandExecution/outputDelta", delta)
    };
    let end = |status: &str| {
        let turn = json!({ "turn": { "id": "x", "status": status } });
        ("turn/completed", turn)
    };
    let mut translator = Translator::new("t");
    let messages = [
        ("item/started", item(json!({}))),
        wrote("a\n"),
        end("completed"),
    ];
    let left = |output: &str| Event::LeftRunning {
        id: "c".into(),
        command: "make".into(),
        output: output.into(),
    };
    let events = feed(&mut translator, &messages);
    assert!(events.contains(&left("a\n")), "{events:?}");
    let more = Event::LeftOutput {
        id: "c".into(),
        text: "b\n".into(),
    };
    assert_eq!(feed(&mut translator, &[wrote("b\n")]), [more]);
    let over = json!({ "status": "failed", "exitCode": 143, "aggregatedOutput": "a\nb\n" });
    let over = [("item/completed", item(over))];
    let ended = Event::LeftEnded {
        id: "c".into(),
        outcome: ToolOutcome::Failed,
        exit_code: Some(143),
        output: "a\nb\n".into(),
    };
    assert_eq!(feed(&mut translator, &over), [ended]);
    assert_eq!(feed(&mut translator, &[wrote("c")]), []);

    let mut translator = Translator::new("t");
    feed(
        &mut translator,
        &[("item/started", item(json!({}))), end("interrupted")],
    );
    let mut out = VecDeque::new();
    let ids = vec!["c".to_owned()];
    let told = Routed {
        thread_id: "t".into(),
        message: Message::StillRunning(ids.clone()),
    };
    translator.push(told, &mut out);
    assert_eq!(out, [Event::StillRunning { ids }, left("")]);
}

#[test]
fn inputs_keep_the_kinds_promise() {
    let raw = "/usr/bin/zsh -lc 'x y'";
    let run = |actions: Value| json!({ "type": "commandExecution", "command": raw, "cwd": "/p", "commandActions": actions });
    let read =
        |path: &str| json!({ "type": "read", "command": "cat a", "name": "a", "path": path });
    let search = |query: Value, path: Value| json!({ "type": "search", "command": "rg x", "query": query, "path": path });
    let list = json!({ "type": "listFiles", "command": "ls", "path": null });
    let other = json!({ "type": "unknown", "command": "make" });
    let web = |query: &str, action: Value| json!({ "type": "webSearch", "query": query, "action": action });
    let changes = json!([{ "path": "/a", "kind": { "type": "add" }, "diff": "" },
        { "path": "/b", "kind": { "type": "delete" }, "diff": "" }]);
    let tool =
        json!({ "type": "mcpToolCall", "server": "s", "tool": "t", "arguments": { "a": 1 } });
    use ToolKind::*;
    for (item, kind, promised) in [
        (
            run(json!([other])),
            Command,
            json!({ "command": "make", "raw": raw, "cwd": "/p" }),
        ),
        (
            run(json!([])),
            Command,
            json!({ "command": "x y", "raw": raw }),
        ),
        (
            run(json!([other, list])),
            Command,
            json!({ "command": "x y", "raw": raw }),
        ),
        (
            run(json!([read("/a")])),
            Read,
            json!({ "file_path": "/a", "raw": raw }),
        ),
        (
            run(json!([read("/a"), read("/b")])),
            Command,
            json!({ "command": "x y", "raw": raw }),
        ),
        (
            run(json!([read("")])),
            Command,
            json!({ "command": "cat a" }),
        ),
        (
            run(json!([search(json!("x"), json!("/a"))])),
            Search,
            json!({ "pattern": "x" }),
        ),
        (
            run(json!([search(Value::Null, json!("/a"))])),
            Search,
            json!({ "pattern": "/a" }),
        ),
        (
            run(json!([list])),
            Search,
            json!({ "pattern": "ls", "raw": raw }),
        ),
        (
            run(json!([read("/a"), search(json!("x"), Value::Null)])),
            Search,
            json!({ "pattern": "x" }),
        ),
        (
            json!({ "type": "fileChange", "changes": changes }),
            Edit,
            json!({ "file_path": "/a", "files": ["/a", "/b"] }),
        ),
        (
            json!({ "type": "imageView", "path": "/i" }),
            Read,
            json!({ "file_path": "/i" }),
        ),
        (
            web("rust", json!({ "type": "search" })),
            Web,
            json!({ "query": "rust" }),
        ),
        (
            web("", json!({ "type": "openPage", "url": "u" })),
            Web,
            json!({ "url": "u" }),
        ),
        (tool, Other, json!({ "a": 1 })),
    ] {
        let mut item = item;
        item["id"] = json!("i");
        let started = [("item/started", json!({ "item": item }))];
        let events = feed(&mut Translator::new("t"), &started);
        let start = starts(&events)[0];
        assert_eq!(start.kind, kind, "{item}");
        for (field, value) in promised.as_object().unwrap() {
            assert_eq!(&start.input[field], value, "{field} of {item}");
        }
    }
}

#[test]
fn shell_wrapper_is_taken_off_every_recorded_command() {
    let mut commands = 0;
    let mut requests = 0;
    for file in std::fs::read_dir(fixtures()).unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        for msg in received(name) {
            let method = msg["method"].as_str().unwrap_or("");
            if method == "item/started"
                && msg["params"]["item"]["type"] == "commandExecution"
                && let Some([action]) = msg["params"]["item"]["commandActions"]
                    .as_array()
                    .map(Vec::as_slice)
                && let Some(expected) = action["command"].as_str().filter(|s| !s.is_empty())
            {
                let mut item = msg["params"]["item"].clone();
                let raw = item["command"].as_str().unwrap().to_owned();
                item["commandActions"] = json!([]);
                let events = feed(
                    &mut Translator::new("t"),
                    &[("item/started", json!({ "item": item }))],
                );
                let start = starts(&events)[0];
                assert_eq!(start.input["command"], expected, "{name}: {raw}");
                assert_eq!(start.input["raw"], raw, "{name}: {raw}");
                commands += 1;
            } else if method == "item/commandExecution/requestApproval" {
                let params = msg["params"].clone();
                let raw = params["command"].as_str().unwrap().to_owned();
                let events = feed(&mut Translator::new("t"), &[(method, params)]);
                let AskKind::Command { command, .. } = &asks(&events)[0].what else {
                    panic!("{name}: expected command ask");
                };
                assert_eq!(command.as_deref(), Some(raw.as_str()), "{name}: {raw}");
                requests += 1;
            }
        }
    }
    assert!(commands >= 10, "only checked {commands} recorded commands");
    assert!(requests >= 2, "only checked {requests} recorded asks");
}

#[test]
fn shell_wrapper_stays_when_in_doubt_and_raw_stays_on_the_call() {
    let run = |raw: &str, actions: Value| {
        let item = json!({
            "type": "commandExecution",
            "id": "i",
            "command": raw,
            "cwd": "/p",
            "commandActions": actions,
        });
        let events = feed(
            &mut Translator::new("t"),
            &[("item/started", json!({ "item": item }))],
        );
        let start = starts(&events)[0];
        (
            start.input["command"].as_str().unwrap().to_owned(),
            start.input["raw"].as_str().unwrap().to_owned(),
        )
    };
    let mixed = r#"printf '%s\n' "hi" $HOME `pwd` ! ^"#;
    let mixed_raw = r#"/usr/bin/zsh -lc "printf '%s\\n' \"hi\" "'$HOME `pwd` ! ''^'"#;
    for (raw, expected) in [
        ("/usr/bin/zsh -lc 'cat a && cat b'", "cat a && cat b"),
        ("/bin/bash -c 'cargo test'", "cargo test"),
        ("/bin/sh -lc 'make all'", "make all"),
        ("zsh -lc 'git status'", "git status"),
        ("/usr/bin/zsh -lc ls", "ls"),
        (
            r#"/usr/bin/zsh -lc "printf '%s\\n' Blue > colour.txt""#,
            r"printf '%s\n' Blue > colour.txt",
        ),
        (mixed_raw, mixed),
        ("/usr/bin/zsh -lc 'echo a\necho b'", "echo a\necho b"),
        (
            "/usr/bin/zsh -lc '\necho first\necho second'",
            "\necho first\necho second",
        ),
        (
            "/usr/bin/zsh -lc '  \n\t\necho first'",
            "  \n\t\necho first",
        ),
        ("/usr/bin/zsh -lc \"bash -c 'inner'\"", "bash -c 'inner'"),
    ] {
        let (shown, kept) = run(raw, json!([]));
        assert_eq!(shown, expected, "{raw}");
        assert_eq!(kept, raw, "{raw}");
    }
    let raw = "/usr/bin/zsh -lc 'cat a && cat b'";
    let (shown, kept) = run(raw, json!([{ "type": "unknown", "command": raw }]));
    assert_eq!(shown, "cat a && cat b");
    assert_eq!(kept, raw);

    let nested = "/usr/bin/zsh -lc \"bash -c 'inner'\"";
    let (shown, kept) = run(
        nested,
        json!([{ "type": "unknown", "command": "bash -c 'inner'" }]),
    );
    assert_eq!(shown, "bash -c 'inner'");
    assert_eq!(kept, nested);

    for raw in [
        "make",
        "./sh -c 'echo hi'",
        "/usr/bin/rbash -c 'echo hi'",
        "/usr/bin/fish -lc 'ls -la'",
        "/bin/dash -c 'ls'",
        "/bin/sh -cl 'make all'",
        "/opt/homebrew/bin/zsh -l -c 'git status'",
        "bash --login -c 'echo hi'",
        "/bin/bash -lc -- 'echo hi'",
        "/bin/bash -ec 'echo hi'",
        "/bin/sh -xc 'echo hi'",
        "/bin/bash -o pipefail -c 'echo hi'",
        "/bin/sh -c 'echo \"$1\"' _ arg",
        "/bin/sh -c 'echo \"$0\"' ''",
        "/usr/bin/zsh -lc 'echo a' && echo b",
        "/usr/bin/zsh -lc 'echo a' | cat",
        "/usr/bin/zsh -lc 'echo a' > out",
        "/usr/bin/zsh -lc 'echo a'; ls",
        "/usr/bin/zsh -lc 'echo a' # comment",
        "FOO=1 /usr/bin/zsh -lc 'echo $FOO'",
        "/usr/bin/zsh -lc \"echo $HOME\"",
        "/usr/bin/zsh -lc \"echo `id`\"",
        r#"/usr/bin/zsh -lc "printf '%s\n' hi""#,
        "/usr/bin/zsh -lc $CMD",
        "/usr/bin/zsh -lc $'echo hi'",
        "/usr/bin/zsh -lc 'unclosed",
        "/usr/bin/zsh -lc \"unclosed",
        "/usr/bin/zsh -lc \"trailing\\",
        "/usr/bin/zsh -lc trailing\\",
        "/usr/bin/zsh -lc ''",
        "/usr/bin/zsh -lc '   '",
        "/usr/bin/zsh -lc '\n  \n'",
        "/usr/bin/zsh -lc",
        "/usr/bin/zsh -lc -e",
        "/usr/bin/zsh -lc --version",
        "/usr/bin/zsh -lc 'echo a'\necho b",
    ] {
        let (shown, kept) = run(raw, json!([]));
        assert_eq!(shown, raw, "should stay raw: {raw}");
        assert_eq!(kept, raw, "{raw}");
    }
}

#[test]
fn a_calls_end_in_words() {
    use ToolOutcome::*;
    for (outcome, exit_code, output, text, is_error) in [
        (Done, Some(0), "out", "out", false),
        (Done, Some(1), "out", "exit code 1\nout", false),
        (Failed, Some(2), "", "exit code 2", true),
        (Failed, None, "no", "no", true),
        (Failed, None, "", "failed", true),
        (Declined, None, "", "declined", true),
        (Stopped, None, "so far", "so far", true),
        (
            Background,
            None,
            "",
            "still running in the background",
            false,
        ),
    ] {
        let end = ToolEnd {
            id: "i".into(),
            outcome,
            output: output.into(),
            whole: None,
            exit_code,
            files: Vec::new(),
        };
        assert_eq!(end.result(), (text.to_owned(), is_error));
        assert_eq!(end.whole_result(), None);
        let whole = ToolEnd {
            whole: Some(end.output.clone()),
            ..end
        };
        assert_eq!(whole.whole_result().as_deref(), Some(text));
    }
}

#[test]
fn an_unsent_turn_is_a_self_turn() {
    let mut translator = Translator::new("t");
    let mut turn = |id: &str, thread: &str, sent: bool| {
        if sent {
            translator.sent(true);
        }
        let mut out = VecDeque::new();
        let end = Turn {
            id: id.into(),
            status: Status::Completed,
            ..Turn::default()
        };
        for message in [
            Message::Event(ThreadEvent::TurnStarted { turn_id: id.into() }),
            Message::TurnOver {
                end: Some(end),
                running: Vec::new(),
            },
        ] {
            let thread_id = thread.to_owned();
            translator.push(Routed { thread_id, message }, &mut out);
        }
        out.make_contiguous();
        show(out.as_slices().0)[0].clone()
    };
    assert_eq!(turn("a", "t", true), "turn");
    assert_eq!(turn("b", "t", false), "SelfTurn");
    assert_eq!(turn("c", "child", true), "  turn");
    assert_eq!(turn("d", "t", false), "turn");
    translator.sent(true);
    translator.sent(false);
    let started = ThreadEvent::TurnStarted {
        turn_id: "e".into(),
    };
    let mut out = VecDeque::new();
    let message = Message::Event(started);
    let thread_id = "t".to_owned();
    translator.push(Routed { thread_id, message }, &mut out);
    assert_eq!(out, [Event::SelfTurn]);
}

#[test]
fn cached_tokens_are_not_counted_twice() {
    let tokens = |input, cached_input| Tokens {
        total: input + 5,
        input,
        cached_input,
        output: 5,
        thinking: 2,
    };
    let claude = json!({ "input_tokens": 30, "cache_read_input_tokens": 70, "output_tokens": 5 });
    assert_eq!(usage(tokens(100, 70)), claude);
    assert_eq!(usage(tokens(1, 2))["input_tokens"], 0);
}

#[test]
fn failures_have_a_reason_a_client_knows() {
    for (kind, reason) in [
        (FailureKind::UsageLimit, EndReason::RateLimited),
        (FailureKind::Overloaded, EndReason::Overloaded),
        (FailureKind::SignedOut, EndReason::Auth),
        (FailureKind::Connection, EndReason::ApiError),
        (FailureKind::ModelNotFound, EndReason::CliError),
    ] {
        assert_eq!(kind.end_reason(), reason);
    }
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
            json!({ "command": "ls", "kind": null, "environmentId": "local" }),
        ),
        (
            command,
            true,
            json!({ "command": "ls", "environmentId": "elsewhere" }),
        ),
        (
            command,
            false,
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
            true,
            json!({ "mode": "form", "message": "m", "requestedSchema": { "type": "object",
                "$schema": "s", "properties": {}, "required": [], "additionalProperties": false } }),
        ),
        (
            server,
            false,
            json!({ "mode": "openai/form", "message": "m",
                "requestedSchema": { "properties": {}, "fields": ["name"] } }),
        ),
        (
            server,
            false,
            json!({ "mode": "form", "message": ["m"], "title": "t" }),
        ),
        (
            server,
            false,
            json!({ "mode": "form", "message": "m", "description": 1 }),
        ),
        (
            server,
            false,
            json!({ "mode": "form", "message": "m", "url": 1 }),
        ),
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
fn a_part_of_an_ask_that_is_not_known_is_shown_and_allowed_once() {
    let command = "item/commandExecution/requestApproval";
    let edit = "item/fileChange/requestApproval";
    let ask = |change: Value, method: &str, fields: Value| {
        let mut params = json!({ "itemId": "e" });
        if method == command {
            params = json!({ "itemId": "e", "command": "ls", "cwd": "/p" });
        }
        (params.as_object_mut().unwrap()).extend(fields.as_object().unwrap().clone());
        let mut file = json!({ "path": "/a", "kind": { "type": "add" }, "diff": "x\n" });
        (file.as_object_mut().unwrap()).extend(change.as_object().unwrap().clone());
        let item = json!({ "type": "fileChange", "id": "e", "changes": [file] });
        let sent = [("item/started", json!({ "item": item })), (method, params)];
        let events = feed(&mut Translator::new("t"), &sent);
        let mut shown = present(AskId::next(), asks(&events)[0].clone(), None, "/p");
        let reach = |line: &String| line.starts_with("\"always\" covers");
        let offered = shown.allow == clerse_protocol::Allow::Always;
        assert_eq!(shown.details.iter().any(reach), offered);
        shown.details.retain(|line| !reach(line));
        (shown.allow, shown.details)
    };
    let not_known = |part: &str| vec![format!("Clerse does not know this part: {part}")];
    use clerse_protocol::Allow::{Always, Once};
    for (change, method, fields, offer, details) in [
        (json!({}), command, json!({}), Always, vec![]),
        (
            json!({}),
            command,
            json!({ "elevated": null, "environmentId": "local", "turnId": "x" }),
            Always,
            vec![],
        ),
        (
            json!({}),
            command,
            json!({ "elevated": { "user": "root" } }),
            Once,
            not_known(r#"elevated = {"user":"root"}"#),
        ),
        (
            json!({}),
            command,
            json!({ "environmentId": "elsewhere" }),
            Once,
            vec![r#"not on this computer, but in the environment "elsewhere""#.to_owned()],
        ),
        (
            json!({}),
            command,
            json!({ "networkApprovalContext": { "host": "h", "protocol": "tcp", "port": 22 } }),
            Once,
            [
                vec!["for the command: ls".to_owned()],
                not_known("networkApprovalContext.port = 22"),
            ]
            .concat(),
        ),
        (json!({}), edit, json!({}), Always, vec![]),
        (
            json!({}),
            edit,
            json!({ "sticky": true }),
            Once,
            not_known("sticky = true"),
        ),
        (
            json!({ "owner": "root", "note": null }),
            edit,
            json!({}),
            Once,
            not_known(r#"/a: owner = "root""#),
        ),
        (
            json!({ "kind": { "type": "add", "mode": "0755" } }),
            edit,
            json!({}),
            Once,
            not_known(r#"/a: kind.mode = "0755""#),
        ),
    ] {
        let of = format!("{method} {fields} {change}");
        assert_eq!(ask(change, method, fields), (offer, details), "{of}");
    }
}

#[test]
fn no_field_of_a_real_ask_is_unknown() {
    for (name, method, unknown) in [
        (
            "CommandExecutionRequestApprovalParams",
            "item/commandExecution/requestApproval",
            &["environmentId"][..],
        ),
        (
            "FileChangeRequestApprovalParams",
            "item/fileChange/requestApproval",
            &[],
        ),
        (
            "PermissionsRequestApprovalParams",
            "item/permissions/requestApproval",
            &["environmentId"],
        ),
        (
            "ToolRequestUserInputParams",
            "item/tool/requestUserInput",
            &[],
        ),
        (
            "McpServerElicitationRequestParams",
            "mcpServer/elicitation/request",
            &["challenge", "environmentId"],
        ),
    ] {
        let path = fixtures().join(format!("schema/{name}.json"));
        let schema: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let forms = schema["oneOf"].as_array().into_iter().flatten();
        let fields = std::iter::once(&schema)
            .chain(forms)
            .filter_map(|s| s["properties"].as_object());
        let params: Map<_, _> = fields
            .flatten()
            .map(|(k, _)| (k.clone(), json!("x")))
            .collect();
        let ask = request(method, Value::Object(params));
        let mut found: Vec<_> = ask.unknown().keys().cloned().collect();
        found.sort();
        assert_eq!(found, unknown, "{name}");
    }
    let mut recorded = 0;
    for message in received("approvals-edit") {
        if let Incoming::Request { request, .. } = parse(&message) {
            assert_eq!(request.unknown(), Map::new());
            recorded += 1;
        }
    }
    assert_eq!(recorded, 2, "all that the recordings have");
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
    let (false, AskKind::Command { input, .. }) = what(command, input) else {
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

#[test]
fn a_request_that_cannot_be_read_still_has_its_id() {
    let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
    let line = |id: &str| format!(r#"{{"method":"m/request",{id}"params":{{"x":{deep}}}}}"#);
    let unreadable = |id| Incoming::Unreadable(id);
    let seven = || RequestId::Number(7);
    assert_eq!(
        parse_line(line(r#""id":7,"#).as_bytes()),
        unreadable(seven())
    );
    let text = RequestId::Text("a".into());
    assert_eq!(
        parse_line(line(r#""id":"a","#).as_bytes()),
        unreadable(text)
    );
    assert_eq!(parse_line(line("").as_bytes()), Incoming::Ignored);
    let cut = &line(r#""id":7,"#)[..60];
    assert_eq!(unread_request(cut.as_bytes()), Some(seven()));
    assert_eq!(unread_request(br#"{"id":7,"result":{"x":"#), None);
}

#[test]
fn half_a_line_costs_not_the_line_that_follows_it() {
    let whole = r#"{"method":"turn/completed","params":{"threadId":"t","turn":{"id":"u"}}}"#;
    let glued = |half: &str| parse_line(format!("{half}{whole}").as_bytes());
    let half = r#"{"method":"item/completed","params":{"item":{"text":"a {\"b"#;
    assert_eq!(glued(half), parse_line(whole.as_bytes()));
    let reply = Incoming::UnreadReply(RequestId::Number(3));
    assert_eq!(glued(r#"{"id":3,"result":{"#), reply);
}

proptest! {
    #[test]
    fn a_damaged_turn_still_ends(
        name in proptest::sample::select(&["approvals-edit", "interrupt-steer", "subagent-question"]),
        harms in harms(),
    ) {
        let mut lines = received(name);
        let end = lines.iter().position(|m| m["method"] == "turn/completed").unwrap();
        lines.truncate(end + 1);
        let end = lines.pop().unwrap();
        let root = end["params"]["threadId"].as_str().unwrap();
        let mut translator = Translator::new(root);
        let (mut router, mut out) = (State::default(), VecDeque::new());
        translator.sent(true);
        let lines = harmed(lines.iter().map(Value::to_string).collect(), &harms);
        let id = |m: &Value| m["params"]["turn"]["id"].as_str().map(str::to_owned);
        let other = lines.iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).any(|m| {
            m["method"] == "turn/started" && id(&m).is_some_and(|now| Some(now) != id(&end))
        });
        prop_assume!(!other);
        for line in lines.into_iter().chain([end.to_string()]) {
            for routed in router.route(parse_line(line.as_bytes())) {
                translator.push(routed, &mut out);
            }
        }
        let ends = |e: &Event| matches!(e, Event::TurnEnd { .. });
        prop_assert!(out.iter().any(ends));
    }
}

#[test]
fn the_end_of_a_turn_that_cannot_be_read_still_arrives() {
    let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
    let line = |method: &str| {
        format!(r#"{{"method":"{method}","params":{{"threadId":"t","turn":{{"items":{deep}}}}}}}"#)
    };
    let end = Incoming::Event {
        thread_id: "t".into(),
        event: ThreadEvent::TurnCompleted(Turn::default()),
    };
    let whole = line("turn/completed");
    assert_eq!(parse_line(whole.as_bytes()), end);
    assert_eq!(parse_unread(&whole.as_bytes()[..80], b""), end);
    assert_eq!(
        parse_unread(&whole.as_bytes()[..50], b""),
        Incoming::Ignored
    );
    let other = line("item/completed");
    assert_eq!(parse_line(other.as_bytes()), Incoming::Ignored);
}

fn still_belongs(before: &Value, after: &Value) -> bool {
    let method = before["method"].as_str().unwrap_or_default();
    let mut needed = vec!["/method", "/id", "/params/threadId"];
    if method.contains("request") {
        needed.push("/params/itemId");
    }
    if method.ends_with("elta") {
        needed.extend(["/params/itemId", "/params/delta"]);
    }
    if method == "serverRequest/resolved" {
        needed.push("/params/requestId");
    }
    let usage = method != "thread/tokenUsage/updated" || after["params"]["tokenUsage"].is_object();
    usage && (needed.iter()).all(|path| before.pointer(path) == after.pointer(path))
}

#[test]
fn broken_messages_are_never_fatal() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below.max(1) as u64) as usize
    };
    let mut translator = Translator::new("t");
    let mut router = State::default();
    let mut out = VecDeque::new();
    let mut understood = 0;
    for name in [
        "approvals-edit",
        "subagent-question",
        "interrupt-steer",
        "resume-badmodel",
        "fork",
        "models-limits",
        "background-terminals",
    ] {
        for message in received(name) {
            let message = sorted(message);
            let line = message.to_string();
            let incoming = parse(&message);
            let ours = read(&incoming);
            router.route(incoming);
            for _ in 0..20 {
                let mut bytes = line.clone().into_bytes();
                let mut must = false;
                match random(3) {
                    0 => bytes.truncate(random(bytes.len())),
                    1 => {
                        let at = random(bytes.len());
                        bytes[at] = random(256) as u8;
                    }
                    _ => {
                        let mut changed = message.clone();
                        damage(&mut changed, &mut random);
                        must = ours && still_belongs(&message, &changed);
                        bytes = changed.to_string().into_bytes();
                    }
                }
                let incoming = parse_line(&bytes);
                assert!(
                    !must || read(&incoming),
                    "lost: {}",
                    String::from_utf8_lossy(&bytes)
                );
                understood += usize::from(read(&incoming));
                for routed in router.route(incoming) {
                    translator.push(routed, &mut out);
                }
                out.clear();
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
/// https://doc.rust-lang.org/cargo/reference/features.html#feature-unification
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
    let failed =
        |id: Value| json!({ "id": id, "status": "failed", "durationMs": "soon", "error": 1 });
    let ends = |started: Value, turn: Value| {
        let events = feed(
            &mut Translator::new("t"),
            &[
                ("turn/started", json!({ "turn": { "id": started } })),
                (
                    "turn/completed",
                    json!({ "turnId": 4, "turn": turn, "new": {} }),
                ),
            ],
        );
        match events.last() {
            Some(Event::TurnEnd { end, .. }) => Some(end.clone()),
            _ => None,
        }
    };
    let is_failed = |end| matches!(end, Some(TurnEnd::Failed(_)));
    assert!(is_failed(ends(json!("x"), failed(json!("x")))));
    assert!(is_failed(ends(json!("x"), failed(json!({ "new": "x" })))));
    assert!(is_failed(ends(json!(1), failed(json!("x")))));
    assert!(ends(json!("x"), json!(["x"])).is_some());
    assert_eq!(ends(json!("x"), failed(json!("w"))), None);
}

#[test]
fn requests_match_the_pinned_schema() {
    let options = ThreadOptions {
        cwd: "/p".into(),
        also_in: vec![],
        model: Some("m".into()),
        effort: Some("low".into()),
        access: Access::Auto,
        config: Map::new(),
    };
    let thread_id = || "t".to_owned();
    let new = Open::New { ephemeral: false };
    let fork = Open::Fork {
        thread_id: thread_id(),
        last_turn_id: Some("x".into()),
        ephemeral: true,
        moves: false,
    };
    let turn = TurnStart {
        thread_id: thread_id(),
        input: vec![
            Input::Text { text: "hi".into() },
            Input::LocalImage { path: "/i".into() },
        ],
        model: Some("m".into()),
        effort: Some("low".into()),
        context: None,
    };
    for (schema, params) in [
        ("ThreadStartParams", new.request(&options).1),
        (
            "ThreadSettingsUpdateParams",
            new.widen(&options, "t").unwrap(),
        ),
        ("ThreadForkParams", fork.request(&options).1),
        ("TurnStartParams", turn.params()),
        ("ConfigReadParams", json!({ "cwd": "/p" })),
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
    let start = new.request(&options).1;
    assert_eq!(start["sandbox"], "read-only");
    let forked = fork.request(&options).1;
    assert_eq!(forked["sandbox"], "workspace-write");
    assert_eq!(start["approvalPolicy"], "on-request");
    assert_eq!(start["approvalsReviewer"], "user");
    assert_eq!(
        turn.params()["input"][0],
        json!({ "type": "text", "text": "hi" })
    );
    assert_eq!(turn.params()["input"][1]["type"], "localImage");
    let bypass = ThreadOptions {
        access: Access::Bypass,
        ..options
    };
    let bypass = new.widen(&bypass, "t").unwrap();
    assert_eq!(bypass["sandboxPolicy"]["type"], "dangerFullAccess");
}

#[test]
fn every_open_pins_network_and_roots() {
    let thread_id = || "t".to_owned();
    let opens = [
        Open::New { ephemeral: false },
        Open::New { ephemeral: true },
        Open::Fork {
            thread_id: thread_id(),
            last_turn_id: None,
            ephemeral: false,
            moves: false,
        },
    ];
    let pins = json!({ "network_access": false, "writable_roots": [] });
    for open in &opens {
        for (access, sandbox) in [
            (Access::Auto, "workspace-write"),
            (Access::Bypass, "danger-full-access"),
            (Access::Aside, "read-only"),
        ] {
            let wider = json!({ "network_access": true });
            let config = Map::from_iter([("sandbox_workspace_write".to_owned(), wider)]);
            let options = ThreadOptions {
                cwd: "/p".into(),
                also_in: vec![],
                model: None,
                effort: None,
                access,
                config,
            };
            let (method, params) = open.request(&options);
            assert_eq!(params["config"]["sandbox_workspace_write"], pins);
            assert_eq!(params["approvalsReviewer"], "user");
            let widen = open.widen(&options, "t");
            if method != "thread/start" {
                assert_eq!(params["sandbox"], sandbox);
                assert_eq!(widen, None);
                continue;
            }
            assert_eq!(params["sandbox"], "read-only");
            assert_eq!(widen.is_none(), access == Access::Aside);
            if access == Access::Auto {
                let policy = &widen.unwrap()["sandboxPolicy"];
                assert_eq!(policy["networkAccess"], false);
                assert_eq!(policy["writableRoots"], json!([]));
            }
        }
    }
}

#[test]
fn a_fork_into_another_folder_gets_its_rights_only_once_it_is_there() {
    let moved = |ephemeral| Open::Fork {
        thread_id: "t".into(),
        last_turn_id: None,
        ephemeral,
        moves: true,
    };
    for (access, policy) in [
        (Access::Auto, Some("workspaceWrite")),
        (Access::Bypass, Some("dangerFullAccess")),
        (Access::Aside, None),
    ] {
        let options = ThreadOptions {
            cwd: "/p".into(),
            also_in: vec![],
            model: None,
            effort: None,
            access,
            config: Map::new(),
        };
        let open = moved(policy.is_none());
        let (method, params) = open.request(&options);
        assert_eq!((method, &params["threadId"]), ("thread/fork", &json!("t")));
        assert_eq!(params["sandbox"], "read-only");
        let widened = open.widen(&options, "new");
        let to = widened.as_ref().map(|w| w["sandboxPolicy"]["type"].clone());
        assert_eq!(to, policy.map(|policy| json!(policy)));
    }
}

#[test]
fn other_rights_are_named() {
    let good = json!({
        "cwd": "/p",
        "environments": [
            { "environmentId": "local", "cwd": "/p", "runtimeWorkspaceRoots": ["/p"] }
        ],
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "sandboxPolicy": { "type": "workspaceWrite", "writableRoots": [], "networkAccess": false },
        "activePermissionProfile": null,
    });
    let differs = |access: Access, path: &str, value: Value| {
        let mut changed = good.clone();
        *changed.pointer_mut(path).expect(path) = value;
        access.differs(&Rights::settings(&changed), &[]).join("; ")
    };
    let profile = |id: &str, extends: Value| json!({ "id": id, "extends": extends });
    for (path, value, says) in [
        ("/cwd", json!("/p"), ""),
        ("/sandboxPolicy/networkAccess", json!(true), "network"),
        ("/sandboxPolicy/writableRoots", json!(["/x"]), r#"in "/x""#),
        ("/sandboxPolicy/writableRoots", json!("/x"), "does not say"),
        ("/sandboxPolicy/type", json!("dangerFullAccess"), "danger"),
        ("/sandboxPolicy", Value::Null, "sandbox"),
        (
            "/environments/0/runtimeWorkspaceRoots",
            json!(["/p", "/tmp/repo-root"]),
            "/tmp/repo-root",
        ),
        ("/environments/0/cwd", json!("/other"), "/other"),
        ("/environments", Value::Null, "does not say"),
        ("/approvalPolicy", json!("never"), "never"),
        ("/approvalPolicy", json!({ "granular": {} }), "granular"),
        ("/approvalsReviewer", json!("auto_review"), "user does not"),
        (
            "/activePermissionProfile",
            profile(":workspace", Value::Null),
            "",
        ),
        (
            "/activePermissionProfile",
            profile(":workspace", json!("mine")),
            "profile",
        ),
        (
            "/activePermissionProfile",
            profile("mine", Value::Null),
            "mine",
        ),
        ("/activePermissionProfile", json!("mine"), "profile"),
    ] {
        let said = differs(Access::Auto, path, value.clone());
        assert_eq!(said.is_empty(), says.is_empty(), "{path} {value}: {said}");
        assert!(said.contains(says), "{path} {value}: {said}");
    }
    let all = differs(
        Access::Bypass,
        "/sandboxPolicy",
        json!({ "type": "dangerFullAccess" }),
    );
    assert!(all.contains("on-request") && !all.contains(';'), "{all}");
}

#[test]
fn the_folders_of_a_chat_are_compared_for_what_may_write_there() {
    let settings = |sandbox: &str, approval: &str, writes: &[&str], names: &[&str]| {
        json!({
            "cwd": "/p",
            "environments": [{ "cwd": "/p", "runtimeWorkspaceRoots": names }],
            "approvalPolicy": approval,
            "approvalsReviewer": "user",
            "sandboxPolicy": { "type": sandbox, "writableRoots": writes },
        })
    };
    let granted = |access| Granted {
        access,
        cwd: json!("/p"),
        also_in: vec!["/a".into(), "/b".into()],
    };
    let write = |writes, names| settings("workspaceWrite", "on-request", writes, names);
    let read = |names| settings("readOnly", "never", &[], names);
    for (now, by_agent, differs) in [
        (write(&["/b", "/a", "/p"], &["/p", "/a"]), false, &[][..]),
        (write(&["/a", "/b"], &["/p"]), true, &[]),
        (
            write(&["/a"], &["/b"]),
            true,
            &[r#"it does not work in "/b""#],
        ),
        (
            write(&["/a", "/b/c"], &[]),
            false,
            &[r#"it does not work in "/b""#, r#"it also works in "/b/c""#],
        ),
        (read(&["/p", "/a", "/b"]), true, &[]),
        (
            read(&["/p", "/a"]),
            false,
            &[
                r#"its sandbox is "readOnly""#,
                r#"it asks by the rule "never""#,
            ],
        ),
    ] {
        let said = granted(Access::Auto).differs(&now, by_agent);
        assert_eq!(said, differs, "{now}");
    }
    let elsewhere = granted(Access::Auto).differs(&read(&["/p", "/x"]), true);
    assert!(elsewhere.contains(&r#"it also works in "/x""#.to_owned()));
    let all = settings("dangerFullAccess", "never", &["/x"], &["/x"]);
    assert_eq!(granted(Access::Bypass).differs(&all, false), [""; 0]);
}

#[test]
fn what_we_read_is_in_the_pinned_schema() {
    let rights = [
        "approvalPolicy",
        "approvalsReviewer",
        "activePermissionProfile",
        "cwd",
    ];
    let opened = [&rights[..], &["sandbox", "runtimeWorkspaceRoots", "thread"]].concat();
    let settings = [&rights[..], &["sandboxPolicy", "environments"]].concat();
    let environment = ["cwd", "runtimeWorkspaceRoots"];
    for (schema, definition, fields) in [
        ("ThreadStartResponse", "", &opened[..]),
        ("ThreadForkResponse", "", &opened),
        (
            "ThreadSettingsUpdatedNotification",
            "",
            &["threadId", "threadSettings"],
        ),
        (
            "ThreadSettingsUpdatedNotification",
            "ThreadSettings",
            &settings,
        ),
        (
            "ThreadSettingsUpdatedNotification",
            "ThreadEnvironment",
            &environment,
        ),
        ("TurnStartResponse", "", &["turn"]),
        ("TurnStartResponse", "Turn", &["id"]),
        ("TurnStartedNotification", "", &["threadId", "turn"]),
        ("ItemStartedNotification", "", &["threadId", "item"]),
        (
            "ThreadBackgroundTerminalsListParams",
            "",
            &["threadId", "cursor"],
        ),
        (
            "ThreadBackgroundTerminalsListResponse",
            "",
            &["data", "nextCursor"],
        ),
        (
            "ThreadBackgroundTerminalsListResponse",
            "ThreadBackgroundTerminal",
            &["itemId", "processId"],
        ),
        (
            "ThreadBackgroundTerminalsTerminateParams",
            "",
            &["threadId", "processId"],
        ),
        (
            "ThreadBackgroundTerminalsTerminateResponse",
            "",
            &["terminated"],
        ),
    ] {
        let path = fixtures().join(format!("schema/{schema}.json"));
        let root: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let object = match definition {
            "" => &root,
            name => &root["definitions"][name],
        };
        for field in fields {
            let known = !object["properties"][field].is_null();
            assert!(known, "{schema} {definition}: no {field}");
        }
    }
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

#[test]
fn a_command_keeps_the_end_of_a_long_output_and_a_read_its_start() {
    let long = format!("FIRST\n{}LAST", "line\n".repeat(2000));
    let kept = |actions: Value| {
        let item = json!({ "type": "commandExecution", "id": "c", "command": "x", "status": "completed",
            "exitCode": 0, "commandActions": actions, "aggregatedOutput": long });
        let over = [("item/completed", json!({ "turnId": "x", "item": item }))];
        let events = feed(&mut Translator::new("t"), &over);
        let end = events.into_iter().find_map(|e| match e {
            Event::ToolEnd(end) => Some(end),
            _ => None,
        });
        let end = end.unwrap();
        assert_eq!(end.whole.as_ref(), Some(&long));
        end.output
    };
    let ran = kept(json!([]));
    let read = kept(json!([{ "type": "read", "command": "cat a", "name": "a", "path": "/a" }]));
    assert!(ran.len() <= 4096 && read.len() <= 4096);
    assert!(ran.starts_with("FIRST\n") && ran.ends_with("LAST"), "{ran}");
    assert_eq!(ran.matches("\n[truncated by clerse]\n").count(), 1);
    assert!(read.starts_with("FIRST\n") && read.ends_with("\n[truncated by clerse]"));
}

#[test]
fn a_call_that_ended_in_an_unknown_way_is_not_done() {
    let ends = |code: Value| {
        let item = json!({ "type": "commandExecution", "id": "c", "command": "x",
            "status": "exploded", "exitCode": code });
        let over = [("item/completed", json!({ "turnId": "x", "item": item }))];
        let events = feed(&mut Translator::new("t"), &over);
        let end = events.into_iter().find_map(|e| match e {
            Event::ToolEnd(end) => Some(end),
            _ => None,
        });
        end.unwrap()
    };
    let end = ends(Value::Null);
    assert_eq!(end.outcome, ToolOutcome::Unknown);
    assert_eq!(end.result().0, "ended; not known whether it worked");
    assert_eq!(ends(json!(0)).outcome, ToolOutcome::Done);
    assert_eq!(ends(json!(2)).outcome, ToolOutcome::Failed);
}
