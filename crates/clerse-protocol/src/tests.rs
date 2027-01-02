use super::*;
use serde_json::{Value, json};

fn parse(v: Value) -> Request {
    serde_json::from_value(v).unwrap()
}

#[test]
fn an_unknown_state_or_author_reads_instead_of_failing() {
    let s: ItemState = serde_json::from_value(json!("pinned")).unwrap();
    assert_eq!(s, ItemState::Unknown);
    assert!(s.is_active(), "listed like active");
    let a: Author = serde_json::from_value(json!("robot")).unwrap();
    assert_eq!(a, Author::Unknown);
    let p: Project = serde_json::from_value(
        json!({"id": 1, "path": "/p", "name": "p", "created_at": 1, "state": "pinned"}),
    )
    .unwrap();
    assert_eq!(p.state, ItemState::Unknown);
}

#[test]
fn trashed_is_no_state_any_more_and_old_fields_of_a_project_are_ignored() {
    let s: ItemState = serde_json::from_value(json!("trashed")).unwrap();
    assert_eq!(s, ItemState::Unknown);
    let p: Project = serde_json::from_value(json!({"id": 1, "path": "/p", "name": "p",
        "created_at": 1, "state": "archived", "starred": true, "trashed_at": 9}))
    .unwrap();
    assert_eq!(p.state, ItemState::Archived);
    assert_eq!(
        serde_json::to_value(&p).unwrap(),
        json!({"id": 1, "path": "/p", "name": "p", "created_at": 1, "state": "archived"})
    );
}

#[test]
fn turn_cancel_with_and_without_a_node_round_trips() {
    let r = parse(json!({"id": 1, "method": "turn.cancel", "params": {"node_id": 7}}));
    assert!(matches!(r.call, Call::TurnCancel { node_id: Some(7) }));
    let r = parse(json!({"id": 2, "method": "turn.cancel", "params": {}}));
    assert!(matches!(r.call, Call::TurnCancel { node_id: None }));
}

#[test]
fn requests_parse_from_hand_written_json() {
    let r = parse(json!({"id": 1, "method": "project.list", "params": {}}));
    assert_eq!(r.call, Call::ProjectList {});
    let r = parse(json!({"id": 2, "method": "branch.create", "params": {"project_id": 1}}));
    assert_eq!(
        r.call,
        Call::BranchCreate {
            project_id: 1,
            parent_id: None,
            message_id: None,
            options: TurnOptions::default(),
            repos: None,
        }
    );
    let r = parse(json!({"id": 3, "method": "permission.respond",
        "params": {"request_id": "r", "decision": "allow_always"}}));
    assert!(matches!(
        r.call,
        Call::PermissionRespond {
            decision: Decision::AllowAlways,
            ..
        }
    ));
}

#[test]
fn unknown_method_is_an_error() {
    let r: Result<Request, _> = serde_json::from_value(json!({"id": 1, "method": "nope"}));
    assert!(r.is_err());
}

#[test]
fn request_round_trips() {
    let r = Request {
        id: 7,
        call: Call::TurnSend {
            node_id: 3,
            prompt: "hi".into(),
            options: TurnOptions::default(),
            attachments: vec![],
            goes_on: false,
        },
        once: None,
    };
    let line = encode(&r);
    assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
    assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), r);
    assert!(line.contains(r#""method":"turn.send""#));
}

#[test]
fn server_messages_are_told_apart() {
    let ok: ServerMsg = serde_json::from_str(r#"{"id":1,"result":[]}"#).unwrap();
    assert!(matches!(
        ok,
        ServerMsg::Response(Response {
            id: 1,
            again: false,
            outcome: Outcome::Result(_)
        })
    ));
    let err: ServerMsg =
        serde_json::from_str(r#"{"id":2,"error":{"code":"busy","message":"x"}}"#).unwrap();
    assert!(matches!(
        err,
        ServerMsg::Response(Response {
            outcome: Outcome::Error(_),
            ..
        })
    ));
    let ev: ServerMsg =
        serde_json::from_str(r#"{"event":"assistant_delta","node_id":4,"text":"hi"}"#).unwrap();
    assert_eq!(
        ev,
        ServerMsg::event(Event::AssistantDelta {
            node_id: 4,
            text: "hi".into(),
            offset: None,
        })
    );
}

#[test]
fn an_event_names_the_agent_it_is_from_beside_its_own_fields() {
    let fill = json!({"event": "context_fill", "node_id": 4, "tokens": 9});
    let of_agent = json!({"event": "context_fill", "node_id": 4, "tokens": 9, "from_agent": 7});
    let asks = json!({"event": "control_request", "request_id": "r", "project_id": 1, "node_id": 4,
        "agent_id": 7, "tool_name": "Bash", "input": {}, "deadline_ms": 5});
    for sent in [fill, of_agent, asks] {
        let msg: ServerMsg = serde_json::from_value(sent.clone()).unwrap();
        let back = serde_json::to_value(&msg).unwrap();
        for key in ["event", "from_agent", "agent_id", "node_id", "tokens"] {
            assert_eq!(back.get(key), sent.get(key), "{key} of {sent}");
        }
    }
}

#[test]
fn error_codes_are_typed_and_an_unknown_one_reads() {
    let e: RpcError =
        serde_json::from_value(json!({"code": "not_found", "message": "no node 3"})).unwrap();
    assert_eq!(e, RpcError::new(ErrorCode::NotFound, "no node 3"));
    for (code, text) in [
        (ErrorCode::BadRequest, "bad_request"),
        (ErrorCode::NotFound, "not_found"),
        (ErrorCode::Busy, "busy"),
        (ErrorCode::Internal, "internal"),
    ] {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(text));
    }
    let r: Response =
        serde_json::from_value(json!({"id": 4, "error": {"code": "someday", "message": "m"}}))
            .unwrap();
    assert_eq!(
        r.outcome,
        Outcome::Error(RpcError::new(ErrorCode::Unknown, "m"))
    );
}

#[test]
fn control_request_event_is_flat() {
    let ev = Event::ControlRequest(PermissionRequest {
        driver: crate::Driver::Claude,
        request_id: "r1".into(),
        project_id: 1,
        node_id: 2,
        agent_id: Some(4),
        tool_name: "Write".into(),
        kind: ToolKind::Edit,
        allow: Allow::Always,
        input: json!({"file_path": "a"}),
        description: None,
        decision_reason: None,
        ask_rule: None,
        opens: None,
        files: vec![],
        details: vec![],
        requested_at: None,
        deadline_ms: Some(5),
        counts_from: None,
        tool_use_id: None,
        mode: PermissionMode::Auto,
    });
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v["event"], "control_request");
    assert_eq!(v["tool_name"], "Write");
    assert_eq!(v["kind"], "edit");
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
}

#[test]
fn a_permission_request_carries_when_it_was_asked() {
    let asked = PermissionRequest {
        driver: crate::Driver::Claude,
        request_id: "4:1".into(),
        project_id: 1,
        node_id: 4,
        agent_id: None,
        tool_name: "Bash".into(),
        kind: ToolKind::Command,
        allow: Allow::Always,
        input: json!({"command": "ls"}),
        tool_use_id: None,
        description: None,
        decision_reason: None,
        ask_rule: None,
        opens: None,
        files: vec![],
        details: vec![],
        requested_at: Some(1_000),
        deadline_ms: Some(61_000),
        counts_from: None,
        mode: PermissionMode::Auto,
    };
    let v = serde_json::to_value(&asked).unwrap();
    assert_eq!(v["requested_at"], 1_000);
    assert_eq!(v["mode"], "auto");
    assert_eq!(
        serde_json::from_value::<PermissionRequest>(v.clone()).unwrap(),
        asked
    );
    assert!(v.get("files").is_none() && v.get("details").is_none());
    let old: PermissionRequest = serde_json::from_value(json!({
        "request_id": "4:1", "project_id": 1, "node_id": 4, "tool_name": "Bash",
        "input": {}, "deadline_ms": 61_000
    }))
    .unwrap();
    assert_eq!(old.requested_at, None);
    assert_eq!(old.mode, PermissionMode::Auto);
    assert!(old.files.is_empty() && old.details.is_empty());
    let covers_more = PermissionRequest {
        files: vec![FilePatch {
            path: "a.rs".into(),
            change: FileChange::Added,
            cut: None,
            hunks: vec![],
        }],
        details: vec!["moves a to b".into()],
        ..asked.clone()
    };
    let v = serde_json::to_value(&covers_more).unwrap();
    assert_eq!(v["files"], json!([{"path": "a.rs", "change": "added"}]));
    assert_eq!(v["details"], json!(["moves a to b"]));
    assert_eq!(
        serde_json::from_value::<PermissionRequest>(v).unwrap(),
        covers_more
    );
    let bypass = PermissionRequest {
        mode: PermissionMode::Bypass,
        ..asked.clone()
    };
    let mut v = serde_json::to_value(&bypass).unwrap();
    assert_eq!(v["mode"], "bypass");
    assert_eq!(
        serde_json::from_value::<PermissionRequest>(v.clone()).unwrap(),
        bypass
    );
    v["mode"] = json!("a_newer_mode");
    let newer: PermissionRequest = serde_json::from_value(v).unwrap();
    assert_eq!(newer.mode, PermissionMode::Auto);
    let unset = PermissionRequest {
        driver: crate::Driver::Claude,
        requested_at: None,
        ..asked
    };
    assert!(
        serde_json::to_value(&unset)
            .unwrap()
            .get("requested_at")
            .is_none()
    );
}

#[test]
fn a_request_says_which_chat_it_opens_and_an_unknown_opening_is_none() {
    let read = |opens: Value| -> PermissionRequest {
        serde_json::from_value(json!({
            "request_id": "4:1", "project_id": 1, "node_id": 4, "tool_name": "t",
            "input": {}, "opens": opens
        }))
        .unwrap()
    };
    let account = String::from("Claude");
    let starts = |folder, repos| OpeningOutcome::Starts {
        folder,
        repos,
        account: account.clone(),
    };
    let why = String::from("w");
    for (kind, outcome, sent) in [
        (
            OpeningKind::New,
            starts(Some("/a".into()), vec!["/b".into()]),
            json!({"kind": "new", "text": "t", "outcome":
                {"starts": {"folder": "/a", "repos": ["/b"], "account": "Claude"}}}),
        ),
        (
            OpeningKind::Branch,
            starts(None, vec![]),
            json!({"kind": "branch", "text": "t", "outcome": {"starts": {"account": "Claude"}}}),
        ),
        (
            OpeningKind::New,
            OpeningOutcome::Nothing { why },
            json!({"kind": "new", "text": "t", "outcome": {"nothing": {"why": "w"}}}),
        ),
    ] {
        let text = "t".into();
        let opens = ChatOpening {
            kind,
            text,
            outcome,
        };
        let req = read(sent.clone());
        assert_eq!(req.opens, Some(opens));
        assert_eq!(serde_json::to_value(&req).unwrap()["opens"], sent);
    }
    for unknown in [Value::Null, json!({"kind": "later"}), json!(1)] {
        let req = read(unknown);
        assert_eq!(req.opens, None);
        let sent = serde_json::to_value(&req).unwrap();
        assert!(sent.get("opens").is_none(), "{sent}");
    }
}

#[test]
fn timing_fields_are_optional_and_omitted_when_unset() {
    let old: NodeContent = serde_json::from_str(
        r#"{"text":"a","tools":[{"id":"t","name":"Bash","input":{},"is_error":false}]}"#,
    )
    .unwrap();
    assert_eq!(old.finished_at, None);
    assert_eq!(old.tools[0].started_at, None);
    let v = serde_json::to_value(&old).unwrap();
    assert!(v.get("finished_at").is_none() && v["tools"][0].get("started_at").is_none());
    let t = ToolCall {
        started_at: Some(5),
        finished_at: Some(9),
        ..Default::default()
    };
    let v = serde_json::to_value(&t).unwrap();
    assert_eq!(
        (v["started_at"].as_i64(), v["finished_at"].as_i64()),
        (Some(5), Some(9))
    );
    let ev: Event = serde_json::from_str(
        r#"{"event":"tool_result","node_id":1,"tool_use_id":"t","content":"","is_error":false}"#,
    )
    .unwrap();
    assert!(matches!(
        ev,
        Event::ToolResult {
            finished_at: None,
            ..
        }
    ));
}

#[test]
fn how_a_call_was_stopped_is_omitted_when_it_was_not() {
    let mut t: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
    assert!(serde_json::to_value(&t).unwrap().get("stopped").is_none());
    t.stopped = Some(ToolStop::BeforeRun);
    assert_eq!(serde_json::to_value(&t).unwrap()["stopped"], "before_run");
    let read = |v| serde_json::from_value::<ToolStop>(v).unwrap();
    assert_eq!(read("half_way".into()), ToolStop::DuringRun);
    assert_eq!(read("during_run".into()), ToolStop::DuringRun);
}

#[test]
fn a_call_says_that_there_is_more_output_only_when_there_is() {
    let old: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
    assert!(
        !old.has_more
            && serde_json::to_value(&old)
                .unwrap()
                .get("has_more")
                .is_none()
    );
    let cut = ToolCall {
        has_more: true,
        ..old
    };
    let v = serde_json::to_value(&cut).unwrap();
    assert_eq!(v["has_more"], true);
    assert_eq!(serde_json::from_value::<ToolCall>(v).unwrap(), cut);

    let said = json!({"event": "tool_result", "node_id": 1, "tool_use_id": "t", "content": "",
        "is_error": false});
    let ev: Event = serde_json::from_value(said.clone()).unwrap();
    assert!(matches!(
        ev,
        Event::ToolResult {
            has_more: false,
            ..
        }
    ));
    assert_eq!(serde_json::to_value(&ev).unwrap(), said);

    let params = json!({"node_id": 2, "tool_use_id": "t"});
    let req = parse(json!({"id": 1, "method": "tool.output", "params": params}));
    let call = Call::ToolOutput {
        node_id: 2,
        tool_use_id: "t".into(),
    };
    assert_eq!(req.call, call);
    assert_eq!(serde_json::to_value(&req).unwrap()["params"], params);
    let answer = ToolOutput {
        text: "a\n".into(),
        files: vec![],
    };
    let old = json!({"text": "a\n"});
    assert_eq!(serde_json::to_value(&answer).unwrap(), old);
    assert_eq!(serde_json::from_value::<ToolOutput>(old).unwrap(), answer);
}

#[test]
fn a_tool_calls_place_in_the_text_is_optional_and_omitted_when_unknown() {
    let old: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
    assert_eq!(old.text_offset, None);
    let v = serde_json::to_value(&old).unwrap();
    assert!(v.get("text_offset").is_none());
    let first = ToolCall {
        text_offset: Some(0),
        ..Default::default()
    };
    assert_eq!(serde_json::to_value(&first).unwrap()["text_offset"], 0);
    let ev: Event =
        serde_json::from_str(r#"{"event":"tool_use","node_id":1,"id":"t","name":"X","input":{}}"#)
            .unwrap();
    assert!(matches!(
        ev,
        Event::ToolUse {
            text_offset: None,
            ..
        }
    ));
}

#[test]
fn a_large_change_says_how_much_of_it_there_is() {
    let hunk = json!({"old_start": 1, "new_start": 1, "lines": [" a", "-b", "+c", "+d"]});
    let read = |cut: Value| {
        let v = json!({"path": "a", "hunks": [hunk], "cut": cut});
        let file: FilePatch = serde_json::from_value(v.clone()).unwrap();
        (file, v)
    };
    let size = json!({"added": 3000, "removed": 200, "places": 14});
    let (file, v) = read(json!({"kind": "first_part", "size": size, "kept": true}));
    assert_eq!(serde_json::to_value(&file).unwrap(), v);
    assert_eq!(json!(file.whole_size()), size);
    let small = json!({"added": 2, "removed": 1, "places": 1});
    for cut in ["unreadable", "of a later version"] {
        let (file, _) = read(json!({"kind": cut}));
        assert_eq!(file.cut, Some(PatchCut::Unreadable));
        assert_eq!(json!(file.whole_size()), small);
    }
    let (file, _) = read(Value::Null);
    assert_eq!((file.cut, json!(file.whole_size())), (None, small));
    let v = serde_json::to_value(&file).unwrap();
    assert_eq!(v, json!({"path": "a", "hunks": [hunk]}));
}

#[test]
fn a_tool_says_what_it_does_and_which_files_it_changed() {
    let call = ToolCall {
        id: "t".into(),
        name: "apply_patch".into(),
        kind: ToolKind::Edit,
        files: vec![
            FilePatch {
                path: "/p/new.rs".into(),
                change: FileChange::Added,
                cut: None,
                hunks: vec![],
            },
            FilePatch {
                path: "/p/a.rs".into(),
                change: FileChange::Edited,
                cut: None,
                hunks: vec![PatchHunk {
                    old_start: 1,
                    new_start: 1,
                    lines: vec!["-a".into(), "+b".into()],
                }],
            },
        ],
        ..Default::default()
    };
    let v = serde_json::to_value(&call).unwrap();
    assert_eq!(v["kind"], "edit");
    assert_eq!(
        v["files"],
        json!([{"path": "/p/new.rs", "change": "added"},
               {"path": "/p/a.rs", "hunks": [
                   {"old_start": 1, "new_start": 1, "lines": ["-a", "+b"]}]}])
    );
    assert_eq!(serde_json::from_value::<ToolCall>(v).unwrap(), call);
    let newer: ToolCall = serde_json::from_value(json!({"id": "t", "name": "X", "input": {},
        "kind": "teleport", "files": [{"path": "a", "change": "moved"}]}))
    .unwrap();
    assert_eq!(newer.kind, ToolKind::Other);
    assert_eq!(newer.files[0].change, FileChange::Unknown);
    let v = serde_json::to_value(ToolCall::default()).unwrap();
    assert!(v.get("kind").is_none() && v.get("files").is_none());

    let ev = Event::ToolComing {
        node_id: 1,
        call: None,
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v, json!({"event": "tool_coming", "node_id": 1}));
    let ev = Event::ToolComing {
        node_id: 1,
        call: Some(Box::new(call)),
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);

    let ev = Event::ToolOutput {
        node_id: 1,
        id: "t".into(),
        text: "line\n".into(),
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        v,
        json!({"event": "tool_output", "node_id": 1, "id": "t", "text": "line\n"})
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
}

#[test]
fn thinking_streams_by_stretch_and_is_kept_with_its_place() {
    let ev = Event::ThinkingDelta {
        node_id: 1,
        index: 0,
        text: "Let me".into(),
        offset: Some(0),
        started_at: Some(5),
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        v,
        json!({"event": "thinking_delta", "node_id": 1, "index": 0, "text": "Let me",
               "offset": 0, "started_at": 5})
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    let content = NodeContent {
        thinking: vec![Thinking {
            text: "Let me".into(),
            text_offset: 3,
            tools_before: 1,
            started_at: 5,
            finished_at: None,
        }],
        ..Default::default()
    };
    let v = serde_json::to_value(&content).unwrap();
    assert_eq!(
        v["thinking"],
        json!([{"text": "Let me", "text_offset": 3, "tools_before": 1, "started_at": 5}])
    );
    assert_eq!(serde_json::from_value::<NodeContent>(v).unwrap(), content);
    let none = serde_json::to_value(NodeContent::default()).unwrap();
    assert!(none.get("thinking").is_none());
}

#[test]
fn files_changed_by_commands_are_kept_with_the_reply_and_say_when_another_turn_ran() {
    let content = NodeContent {
        changed_files: Some(ChangedFiles {
            paths: vec!["/w/a.rs".into(), "/w/b.rs".into()],
            shared: true,
        }),
        ..Default::default()
    };
    let v = serde_json::to_value(&content).unwrap();
    assert_eq!(
        v["changed_files"],
        json!({"paths": ["/w/a.rs", "/w/b.rs"], "shared": true})
    );
    assert_eq!(serde_json::from_value::<NodeContent>(v).unwrap(), content);
    let alone = json!({"changed_files": {"paths": ["/w/a.rs"]}});
    let alone: NodeContent = serde_json::from_value(alone).unwrap();
    assert!(!alone.changed_files.unwrap().shared);
    let none = serde_json::to_value(NodeContent::default()).unwrap();
    assert!(none.get("changed_files").is_none());
}

#[test]
fn a_compaction_is_told_whole_and_kept_with_its_place() {
    let running = Compaction {
        text_offset: 3,
        tools_before: 1,
        started_at: 5,
        ..Default::default()
    };
    let ev = Event::Compaction {
        node_id: 1,
        index: 0,
        compaction: running.clone(),
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        v,
        json!({"event": "compaction", "node_id": 1, "index": 0,
               "compaction": {"text_offset": 3, "tools_before": 1, "started_at": 5}})
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    let content = NodeContent {
        compactions: vec![Compaction {
            finished_at: Some(9),
            before_tokens: Some(98_000),
            after_tokens: Some(12_000),
            ..running
        }],
        ..Default::default()
    };
    let v = serde_json::to_value(&content).unwrap();
    assert_eq!(
        v["compactions"],
        json!([{"text_offset": 3, "tools_before": 1, "started_at": 5, "finished_at": 9,
                "before_tokens": 98000, "after_tokens": 12000}])
    );
    assert_eq!(serde_json::from_value::<NodeContent>(v).unwrap(), content);
    let none = serde_json::to_value(NodeContent::default()).unwrap();
    assert!(none.get("compactions").is_none());
    let bare: NodeContent = serde_json::from_str(r#"{"compactions":[{}]}"#).unwrap();
    assert_eq!(bare.compactions, [Compaction::default()]);
}

#[test]
fn what_fills_the_window_is_told_while_a_reply_runs() {
    let ev = Event::ContextFill {
        node_id: 1,
        tokens: 38_914,
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        v,
        json!({"event": "context_fill", "node_id": 1, "tokens": 38914})
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    let none = serde_json::to_value(NodeContent::default()).unwrap();
    assert!(none.get("context_tokens").is_none());
}

#[test]
fn end_reason_unknown_values_do_not_break_a_node() {
    let c: NodeContent = serde_json::from_str(r#"{"end":"some_future_reason"}"#).unwrap();
    assert_eq!(c.end, Some(EndReason::Unknown));
    let c: NodeContent =
        serde_json::from_str(r#"{"end":"rate_limited","api_status":429}"#).unwrap();
    assert_eq!(
        (c.end, c.api_status),
        (Some(EndReason::RateLimited), Some(429))
    );
    assert!(
        !serde_json::to_string(&NodeContent::default())
            .unwrap()
            .contains("end")
    );
    let ev: Event = serde_json::from_str(r#"{"event":"error","node_id":1,"message":"x"}"#).unwrap();
    assert!(matches!(ev, Event::Error { reason: None, .. }));
}

#[test]
fn permission_fields_are_optional_and_unknown_outcomes_parse() {
    let t: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
    assert_eq!(t.permission, None);
    let t: ToolCall = serde_json::from_str(
        r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"timed_out","requested_at":1,"resolved_at":2}}"#,
    )
    .unwrap();
    assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::TimedOut);
    let deny = json!({"id": "t", "name": "X", "input": {}, "permission":
        {"outcome": "denied", "requested_at": 1, "resolved_at": 2, "message": "use rg"}});
    let t: ToolCall = serde_json::from_value(deny.clone()).unwrap();
    let p = t.permission.clone().unwrap();
    assert_eq!(
        (p.outcome, p.message.as_deref()),
        (PermissionOutcome::Denied, Some("use rg"))
    );
    assert_eq!(
        serde_json::to_value(&t).unwrap()["permission"],
        deny["permission"]
    );
    let t: ToolCall = serde_json::from_str(
        r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"deferred","requested_at":1}}"#,
    )
    .unwrap();
    assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::Deferred);
    let t: ToolCall = serde_json::from_str(
        r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"later","requested_at":1}}"#,
    )
    .unwrap();
    assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::Unknown);
    let ev: Event = serde_json::from_str(
        r#"{"event":"permission_resolved","request_id":"r","allowed":true,"reason":"x"}"#,
    )
    .unwrap();
    assert!(matches!(
        ev,
        Event::PermissionResolved {
            outcome: None,
            tool_use_id: None,
            ..
        }
    ));
}

#[test]
fn turn_resend_parses_with_and_without_prompt() {
    let r = parse(json!({"id": 1, "method": "turn.resend", "params": {"node_id": 3}}));
    assert_eq!(
        r.call,
        Call::TurnResend {
            node_id: 3,
            prompt: None,
            options: TurnOptions::default(),
        }
    );
    let r = parse(json!({"id": 2, "method": "turn.resend",
        "params": {"node_id": 3, "prompt": "again"}}));
    assert_eq!(
        r.call,
        Call::TurnResend {
            node_id: 3,
            prompt: Some("again".into()),
            options: TurnOptions::default(),
        }
    );
    let line = encode(&Request {
        id: 3,
        call: Call::TurnResend {
            node_id: 3,
            prompt: None,
            options: TurnOptions::default(),
        },
        once: None,
    });
    assert_eq!(
        line.trim(),
        r#"{"id":3,"method":"turn.resend","params":{"node_id":3}}"#
    );
    let r = parse(json!({"id": 4, "method": "turn.resend",
        "params": {"node_id": 3, "account_id": 2, "model": "haiku", "effort": "low"}}));
    let options = TurnOptions {
        account_id: Some(2),
        model: Some("haiku".into()),
        effort: Some("low".into()),
    };
    assert_eq!(
        r.call,
        Call::TurnResend {
            node_id: 3,
            prompt: None,
            options
        }
    );
    let c: NodeContent = serde_json::from_str(r#"{"text":"x","resend_of":7}"#).unwrap();
    assert_eq!((c.resend_of, c.send_id), (Some(7), None));
    let c: NodeContent = serde_json::from_str(r#"{"text":"x","send_id":9}"#).unwrap();
    assert_eq!(c.send_id, Some(9));
    assert!(!encode(&NodeContent::default()).contains("send_id"));
}

#[test]
fn turn_send_options_are_flat_optional_and_closed() {
    let r = parse(json!({"id": 1, "method": "turn.send",
        "params": {"node_id": 1, "prompt": "hi"}}));
    assert_eq!(
        r.call,
        Call::TurnSend {
            node_id: 1,
            prompt: "hi".into(),
            options: TurnOptions::default(),
            attachments: vec![],
            goes_on: false,
        }
    );
    let call = Call::TurnSend {
        node_id: 1,
        prompt: "hi".into(),
        options: TurnOptions {
            account_id: Some(2),
            model: Some("opus".into()),
            effort: Some("xhigh".into()),
        },
        attachments: vec![],
        goes_on: false,
    };
    let req = Request {
        id: 4,
        call,
        once: None,
    };
    let line = encode(&req);
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        v["params"],
        json!({"node_id": 1, "prompt": "hi", "account_id": 2, "model": "opus", "effort": "xhigh"})
    );
    assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), req);
    for (mode, ok) in [
        ("auto", true),
        ("bypass", true),
        ("ask", false),
        ("plan", false),
        ("bypassPermissions", false),
        ("acceptEdits", false),
        ("dontAsk", false),
        ("manual", false),
    ] {
        let r: Result<PermissionMode, _> = serde_json::from_value(json!(mode));
        assert_eq!(r.is_ok(), ok, "{mode}");
    }
    assert_eq!(PermissionMode::default(), PermissionMode::Auto);
    let c: NodeContent = serde_json::from_str(r#"{"permission_mode":"newer"}"#).unwrap();
    assert_eq!(c.permission_mode, Some(PermissionMode::Auto));
    let c: NodeContent = serde_json::from_str(r#"{"effort":"max"}"#).unwrap();
    assert_eq!(c.effort.as_deref(), Some("max"));
    let empty = serde_json::to_string(&NodeContent::default()).unwrap();
    assert!(
        !empty.contains("effort")
            && !empty.contains("resume_fallback")
            && !empty.contains("replayed")
            && !empty.contains("permission_mode")
    );
    let c: NodeContent = serde_json::from_str(r#"{"resume_fallback":true}"#).unwrap();
    assert!(c.resume_fallback);
    assert!(!empty.contains("session_note"));
    for (word, note) in [
        ("rewound", SessionNote::Rewound),
        ("still_works", SessionNote::StillWorks),
        ("unread", SessionNote::Unread),
        ("newer", SessionNote::Unknown),
    ] {
        let c: NodeContent = serde_json::from_value(json!({"session_note": word})).unwrap();
        assert_eq!(c.session_note, Some(note), "{word}");
    }
    let c: NodeContent = serde_json::from_str(r#"{"replayed":{"left_out":3}}"#).unwrap();
    let mut replayed = Replayed {
        left_out: 3,
        views_left_out: vec![],
    };
    assert_eq!(c.replayed.as_ref(), Some(&replayed));
    assert_eq!(json!(replayed), json!({"left_out": 3}));
    replayed.views_left_out.push(LeftOutView {
        view_id: 7,
        name: "plan".into(),
    });
    let v = json!({"left_out": 3, "views_left_out": [{"view_id": 7, "name": "plan"}]});
    assert_eq!(json!(replayed), v);
    assert_eq!(serde_json::from_value::<Replayed>(v).unwrap(), replayed);
}

#[test]
fn a_send_goes_on_only_when_it_says_so() {
    let send = |params| parse(json!({"id": 1, "method": "turn.send", "params": params}));
    let forks = send(json!({"node_id": 1, "prompt": "x"}));
    assert!(matches!(forks.call, Call::TurnSend { goes_on: false, .. }));
    assert!(!encode(&forks).contains("goes_on"));
    let goes_on = send(json!({"node_id": 1, "prompt": "x", "goes_on": true}));
    assert!(matches!(goes_on.call, Call::TurnSend { goes_on: true, .. }));
    assert!(encode(&goes_on).contains(r#""goes_on":true"#));
}

#[test]
fn attachments_ride_on_turn_send_and_refs_on_the_node() {
    let r = parse(json!({"id": 1, "method": "turn.send", "params": {"node_id": 1, "prompt": "x"}}));
    let Call::TurnSend { attachments, .. } = &r.call else {
        panic!()
    };
    assert!(attachments.is_empty());
    assert!(!encode(&r).contains("attachments"));
    let r = parse(
        json!({"id": 2, "method": "turn.send", "params": {"node_id": 1, "prompt": "x",
        "model": "haiku", "attachments": [
          {"kind": "image", "name": "a.png", "media_type": "image/png", "data": "AAAA"},
          {"kind": "note", "name": "Note: n", "data": "hello"}]}}),
    );
    let Call::TurnSend {
        attachments,
        options,
        ..
    } = &r.call
    else {
        panic!()
    };
    assert_eq!(
        (attachments.len(), attachments[1].media_type.clone()),
        (2, None)
    );
    assert_eq!(options.model.as_deref(), Some("haiku"));
    assert_eq!(serde_json::from_str::<Request>(&encode(&r)).unwrap(), r);
    assert!(serde_json::from_value::<Request>(json!({"id": 1, "method": "turn.send",
        "params": {"node_id": 1, "prompt": "x", "attachments": [{"kind": "video", "name": "n", "data": ""}]}})).is_err());
    let g = parse(json!({"id": 3, "method": "attachment.get", "params": {"id": 9}}));
    assert_eq!(g.call, Call::AttachmentGet { id: 9 });
    let c: NodeContent = serde_json::from_str(r#"{"text":"a"}"#).unwrap();
    assert!(c.attachments.is_empty());
    assert!(!serde_json::to_string(&c).unwrap().contains("attachments"));
    let a = Attachment {
        attachment: AttachmentRef {
            id: 1,
            kind: AttachmentKind::File,
            name: "f".into(),
            media_type: None,
            size: 3,
            view_id: None,
        },
        data: "abc".into(),
    };
    let v = serde_json::to_value(&a).unwrap();
    assert_eq!(
        v,
        json!({"id": 1, "kind": "file", "name": "f", "size": 3, "data": "abc"})
    );
    assert_eq!(serde_json::from_value::<Attachment>(v).unwrap(), a);
    let mut linked = a.attachment;
    linked.view_id = Some(4);
    let v = serde_json::to_value(&linked).unwrap();
    assert_eq!(v["view_id"], 4);
    assert_eq!(serde_json::from_value::<AttachmentRef>(v).unwrap(), linked);
}

#[test]
fn aside_calls_and_events_round_trip() {
    for (v, want) in [
        (
            json!({"id": 1, "method": "aside.ask", "params": {"node_id": 3, "prompt": "why?"}}),
            Call::AsideAsk {
                node_id: 3,
                prompt: "why?".into(),
                view_id: None,
                formula: None,
            },
        ),
        (
            json!({"id": 1, "method": "aside.ask",
                "params": {"node_id": 3, "prompt": "blue", "view_id": 8}}),
            Call::AsideAsk {
                node_id: 3,
                prompt: "blue".into(),
                view_id: Some(8),
                formula: None,
            },
        ),
        (
            json!({"id": 2, "method": "aside.list", "params": {"project_id": 1}}),
            Call::AsideList { project_id: 1 },
        ),
        (
            json!({"id": 3, "method": "aside.cancel", "params": {"aside_id": 4}}),
            Call::AsideCancel { aside_id: 4 },
        ),
        (
            json!({"id": 4, "method": "aside.delete", "params": {"aside_id": 4}}),
            Call::AsideDelete { aside_id: 4 },
        ),
        (
            json!({"id": 5, "method": "aside.branch", "params": {"aside_id": 4}}),
            Call::AsideBranch { aside_id: 4 },
        ),
        (
            json!({"id": 6, "method": "aside.restore", "params": {"aside_id": 4}}),
            Call::AsideRestore { aside_id: 4 },
        ),
    ] {
        assert_eq!(parse(v).call, want);
    }
    let aside = Aside {
        id: 4,
        project_id: 1,
        node_id: Some(3),
        question: "q".into(),
        status: NodeStatus::Done,
        content: NodeContent {
            text: "a".into(),
            ..Default::default()
        },
        created_at: 7,
        account_id: 1,
        branch_node_id: Some(9),
        view_id: None,
    };
    let v = serde_json::to_value(&aside).unwrap();
    assert_eq!(v["branch_node_id"], 9);
    assert_eq!(serde_json::from_value::<Aside>(v).unwrap(), aside);
    let old: Aside = serde_json::from_value(json!({"id": 1, "project_id": 1,
        "question": "q", "status": "done", "content": {}, "created_at": 1}))
    .unwrap();
    assert_eq!((old.branch_node_id, old.view_id), (None, None));
    assert!(serde_json::to_value(&old).unwrap().get("view_id").is_none());
    let of_a_figure = Aside {
        view_id: Some(8),
        ..old
    };
    let v = serde_json::to_value(&of_a_figure).unwrap();
    assert_eq!(v["view_id"], 8);
    assert_eq!(serde_json::from_value::<Aside>(v).unwrap(), of_a_figure);
    for ev in [
        Event::AsideDelta {
            aside_id: 4,
            text: "x".into(),
            offset: Some(2),
        },
        Event::AsideUpdated { aside },
        Event::AsideDeleted { aside_id: 4 },
    ] {
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert!(v["event"].as_str().unwrap().starts_with("aside_"));
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }
}

#[test]
fn an_aside_without_formula_reads() {
    let ask = |formula: Value| {
        json!({"id": 1, "method": "aside.ask",
            "params": {"node_id": 3, "prompt": "correct it", "formula": formula}})
    };
    for v in [
        ask(json!({"source": "$$\\x{$$", "why": "expected '}'"})),
        ask(json!({"source": "$$\\x{$$"})),
    ] {
        assert_eq!(serde_json::to_value(parse(v.clone())).unwrap(), v);
    }
    let mut stored = json!({"id": 1, "project_id": 1, "node_id": 3, "question": "q",
        "status": "done", "content": {"text": "a"}, "created_at": 1, "account_id": 1});
    let written = |v: &Value| {
        let read: Aside = serde_json::from_value(v.clone()).unwrap();
        serde_json::to_value(read).unwrap()
    };
    assert_eq!(written(&stored), stored);
    stored["content"]["formula"] = json!("$$\\x{$$");
    assert_eq!(written(&stored), stored);
}

#[test]
fn a_figure_carries_its_older_texts_and_other_items_say_nothing_of_them() {
    let written = json!({"kind": "figure", "title": "f", "node_id": 3, "text": "c",
        "versions": ["a", "b"]});
    let figure: ViewItem = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(figure.kind, ViewKind::Figure);
    assert_eq!(figure.versions, ["a", "b"]);
    assert_eq!(serde_json::to_value(&figure).unwrap(), written);
    let from_an_older_client = json!({"kind": "note", "title": "n", "text": "t"});
    let note: ViewItem = serde_json::from_value(from_an_older_client.clone()).unwrap();
    assert_eq!(serde_json::to_value(&note).unwrap(), from_an_older_client);
}

#[test]
fn view_calls_records_and_events_round_trip() {
    let item = ViewItem {
        kind: ViewKind::Note,
        title: "idea".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some("try x".into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    for (v, want) in [
        (
            json!({"id": 1, "method": "view.list", "params": {"project_id": 1}}),
            Call::ViewList { project_id: 1 },
        ),
        (
            json!({"id": 2, "method": "view.create", "params": {"project_id": 1, "node_id": 3, "state": "open",
                "item": {"kind": "note", "title": "idea", "text": "try x"}}}),
            Call::ViewCreate {
                project_id: 1,
                node_id: Some(3),
                linked_id: None,
                state: ViewState::Open,
                item: item.clone(),
            },
        ),
        (
            json!({"id": 3, "method": "view.update", "params": {"view_id": 2,
                "state": "minimised", "unlink": true}}),
            Call::ViewUpdate {
                view_id: 2,
                state: Some(ViewState::Minimised),
                item: None,
                linked_id: None,
                unlink: true,
                place: None,
                tile: false,
                seen: None,
            },
        ),
        (
            json!({"id": 6, "method": "view.update", "params": {"view_id": 2,
                "place": {"x": 1.0, "y": 2.0, "w": 460.0, "h": 320.0}}}),
            Call::ViewUpdate {
                view_id: 2,
                state: None,
                item: None,
                linked_id: None,
                unlink: false,
                place: Some(ViewPlace {
                    x: 1.,
                    y: 2.,
                    w: 460.,
                    h: 320.,
                }),
                tile: false,
                seen: None,
            },
        ),
        (
            json!({"id": 7, "method": "view.update", "params": {"view_id": 2, "tile": true}}),
            Call::ViewUpdate {
                view_id: 2,
                state: None,
                item: None,
                linked_id: None,
                unlink: false,
                place: None,
                tile: true,
                seen: None,
            },
        ),
        (
            json!({"id": 4, "method": "view.delete", "params": {"view_id": 2}}),
            Call::ViewDelete { view_id: 2 },
        ),
        (
            json!({"id": 5, "method": "view.restore", "params": {"view_id": 2}}),
            Call::ViewRestore { view_id: 2 },
        ),
    ] {
        let r = parse(v.clone());
        assert_eq!(r.call, want);
        assert_eq!(serde_json::to_value(&r).unwrap(), v);
    }
    let view = View {
        id: 2,
        project_id: 1,
        node_id: Some(3),
        linked_id: Some(1),
        state: ViewState::Hidden,
        item,
        place: None,
        calls: vec![],
        plan: vec![],
        created_at: 5,
        updated_at: 6,
    };
    let v = serde_json::to_value(&view).unwrap();
    assert!(v.get("calls").is_none(), "{v}");
    assert!(v.get("plan").is_none(), "{v}");
    assert_eq!(v["state"], "hidden");
    assert_eq!(serde_json::from_value::<View>(v).unwrap(), view);
    let t: ViewItem = serde_json::from_value(json!({"kind": "terminal", "title": "t"})).unwrap();
    assert_eq!(t.kind, ViewKind::Unknown);
    let list: ViewKind = serde_json::from_value(json!("list")).unwrap();
    assert_eq!(list, ViewKind::List);
    let s: ViewState = serde_json::from_value(json!("docked")).unwrap();
    assert_eq!(s, ViewState::Unknown);
    for ev in [
        Event::ViewUpdated { view },
        Event::ViewDeleted { view_id: 2 },
    ] {
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert!(v["event"].as_str().unwrap().starts_with("view_"));
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }
}

#[test]
fn a_section_layout_round_trips_as_documented() {
    let full = json!({
        "root": 1, "x": -4.0, "y": 8.5, "w": 1800.0, "h": 900.0, "chat_w": 777.0,
        "col": {"split": {"dir": "column", "share": 0.7,
            "a": {"leaf": "chat"}, "b": {"leaf": {"shells": 1}}}},
        "tree": {"split": {"dir": "row", "share": 0.6,
            "a": {"split": {"dir": "column", "share": 0.5,
                "a": {"leaf": {"branch": 5}}, "b": {"leaf": {"agents": 5}}}},
            "b": {"leaf": {"views": 2}}}},
        "widths": [{"tile": "chat", "w": 777.0}, {"tile": {"branch": 5}, "w": 440.5}],
        "away": [{"tile": {"branch": 12}, "beside": [{"branch": 5}, {"views": 2}],
            "side": "left", "share": 0.25},
            {"tile": {"branch": 13}, "beside": [], "side": "right", "share": 0.5,
            "section": {"w": 1700.0, "chat_w": 860.0}}],
        "windows": [
            {"id": 1, "number": 1, "name": "Notes", "empty": false, "minimised": true, "used": 3,
             "cards": [3, 4, 6],
             "tree": {"split": {"dir": "row", "share": 0.5, "a": {"leaf": 3}, "b": {"leaf": 4}}},
             "away": [{"tile": 6, "beside": [3], "side": "bottom", "share": 0.5}]},
            {"id": 2, "number": 2, "name": "", "empty": true, "minimised": false, "used": 4}],
        "stacks": [{"tabs": [1, 2], "shown": 2}],
    });
    let s: SectionLayout = serde_json::from_value(full.clone()).unwrap();
    assert_eq!(
        s.tree.as_ref().unwrap().leaves(),
        [
            &SectionTile::Branch(5),
            &SectionTile::Agents(5),
            &SectionTile::Views(2)
        ]
    );
    assert_eq!(s.tree.as_ref().unwrap().shares(), [0.5, 0.6]);
    assert_eq!(serde_json::to_value(&s).unwrap(), full);
    let bare: SectionLayout = serde_json::from_value(
        json!({"root": 1, "x": 0, "y": 0, "w": 500, "h": 400, "chat_w": 472}),
    )
    .unwrap();
    assert_eq!(bare.col, TileTree::Leaf(SectionTile::Chat));
    assert!(bare.tree.is_none() && bare.away.is_empty() && bare.windows.is_empty());
}

#[test]
fn canvas_get_set_and_layout_round_trip() {
    let r = parse(json!({"id": 1, "method": "canvas.get", "params": {"project_id": 2}}));
    assert_eq!(r.call, Call::CanvasGet { project_id: 2 });
    let layout = CanvasLayout {
        camera: Some(Camera {
            x: -10.0,
            y: 4.5,
            zoom: 1.25,
        }),
        selected: Some(3),
        ..Default::default()
    };
    let r = parse(
        json!({"id": 2, "method": "canvas.set", "params": {"project_id": 2,
        "layout": {"camera": {"x": -10.0, "y": 4.5, "zoom": 1.25}, "selected": 3,
            "windows": [{"kind": "view", "id": 7, "x": 1.0, "y": 2.0, "w": 300.0, "h": 200.0}]}}}),
    );
    assert_eq!(
        r.call,
        Call::CanvasSet {
            project_id: 2,
            layout: layout.clone(),
            seen: None
        }
    );
    assert_eq!(
        serde_json::from_value::<CanvasLayout>(json!({})).unwrap(),
        CanvasLayout::default()
    );
    let v = serde_json::to_value(&layout).unwrap();
    assert_eq!(serde_json::from_value::<CanvasLayout>(v).unwrap(), layout);
}

#[test]
fn inbox_list_and_its_result_round_trip() {
    let r = parse(json!({"id": 1, "method": "inbox.list", "params": {"since": 5}}));
    assert_eq!(
        r.call,
        Call::InboxList {},
        "an older client's since is no error"
    );
    let r = parse(json!({"id": 2, "method": "inbox.list", "params": {}}));
    assert_eq!(r.call, Call::InboxList {});
    let req = PermissionRequest {
        driver: crate::Driver::Claude,
        request_id: "4:1".into(),
        project_id: 1,
        node_id: 4,
        agent_id: None,
        tool_name: "Write".into(),
        kind: ToolKind::Edit,
        allow: Allow::Always,
        input: json!({"file_path": "a"}),
        tool_use_id: None,
        description: None,
        decision_reason: None,
        ask_rule: None,
        opens: None,
        files: vec![],
        details: vec![],
        requested_at: None,
        deadline_ms: Some(9),
        counts_from: None,
        mode: PermissionMode::Auto,
    };
    let inbox = Inbox { pending: vec![req] };
    let v = serde_json::to_value(&inbox).unwrap();
    assert_eq!(v["pending"][0]["tool_name"], "Write");
    assert!(v.get("decided").is_none(), "{v}");
    assert_eq!(serde_json::from_value::<Inbox>(v).unwrap(), inbox);
}

#[test]
fn the_calls_and_the_event_of_saved_prompts_round_trip() {
    let attachments = json!([{"kind": "file", "name": "a.rs", "data": "fn"}]);
    for (method, params) in [
        ("inbox.list_saved", json!({"project_id": 1})),
        ("inbox.save", json!({"node_id": 3, "text": "later"})),
        (
            "inbox.save",
            json!({"node_id": 3, "text": "later", "attachments": attachments}),
        ),
        (
            "inbox.update",
            json!({"saved_prompt_id": 2, "version": 1, "text": "now"}),
        ),
        (
            "inbox.update",
            json!({"saved_prompt_id": 2, "version": 1, "attachments": []}),
        ),
        ("inbox.move", json!({"saved_prompt_id": 2, "to": 0})),
        ("inbox.delete", json!({"saved_prompt_id": 2})),
        ("inbox.restore", json!({"saved_prompt_id": 2})),
        ("inbox.send", json!({"saved_prompt_id": 2})),
        (
            "inbox.send",
            json!({"saved_prompt_id": 2, "account_id": 1, "model": "opus", "effort": "low"}),
        ),
    ] {
        let v = json!({"id": 1, "method": method, "params": params});
        assert_eq!(serde_json::to_value(parse(v.clone())).unwrap(), v);
    }
    let v = json!({"event": "saved_prompts_updated", "project_id": 1, "node_id": 3, "prompts": [
        {"id": 2, "node_id": 3, "position": 0, "version": 1, "text": "later",
            "created_at": 5, "updated_at": 5},
        {"id": 4, "node_id": 3, "position": 1, "version": 2, "text": "look",
            "attachments": [{"id": 9, "kind": "file", "name": "a.rs", "size": 2}],
            "created_at": 6, "updated_at": 7},
    ]});
    let event: Event = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(serde_json::to_value(event).unwrap(), v);
}

#[test]
fn node_delete_restore_and_node_deleted_round_trip() {
    let r = parse(json!({"id": 1, "method": "node.delete", "params": {"node_id": 5}}));
    assert_eq!(r.call, Call::NodeDelete { node_id: 5 });
    let r = parse(json!({"id": 2, "method": "node.restore", "params": {"node_id": 5}}));
    assert_eq!(r.call, Call::NodeRestore { node_id: 5 });
    let ev = Event::NodeDeleted { node_id: 5 };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v, json!({"event": "node_deleted", "node_id": 5}));
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
}

#[test]
fn chat_canvas_round_trips_and_off_canvas_is_omitted_when_false() {
    let r = parse(json!({"id": 1, "method": "chat.canvas",
        "params": {"node_id": 3, "off_canvas": true}}));
    assert_eq!(
        r.call,
        Call::ChatCanvas {
            node_id: 3,
            off_canvas: true
        }
    );
    let c = NodeContent {
        off_canvas: true,
        ..Default::default()
    };
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(v["off_canvas"], true);
    assert_eq!(serde_json::from_value::<NodeContent>(v).unwrap(), c);
    let v = serde_json::to_value(NodeContent::default()).unwrap();
    assert!(v.get("off_canvas").is_none(), "{v}");
}

#[test]
fn plan_call_event_and_task_round_trip() {
    let r = parse(json!({"id": 1, "method": "plan.get", "params": {"node_id": 5}}));
    assert_eq!(r.call, Call::PlanGet { node_id: 5 });
    let ev = Event::PlanUpdated {
        node_id: 5,
        tasks: vec![PlanTask {
            id: "1".into(),
            subject: "s".into(),
            description: String::new(),
            active_form: Some("Doing s".into()),
            status: TaskStatus::InProgress,
        }],
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v["event"], "plan_updated");
    assert_eq!(v["tasks"][0]["status"], "in_progress");
    assert!(v["tasks"][0].get("description").is_none());
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    let t: PlanTask =
        serde_json::from_str(r#"{"id":"2","subject":"x","status":"blocked"}"#).unwrap();
    assert_eq!(t.status, TaskStatus::Unknown);
}

#[test]
fn context_usage_call_event_and_record_round_trip() {
    let r = parse(json!({"id": 1, "method": "context.usage", "params": {"node_id": 5}}));
    assert_eq!(r.call, Call::ContextUsage { node_id: 5 });
    let ev = Event::ContextUsage {
        node_id: 5,
        total_tokens: 42_000,
        max_tokens: 1_000_000,
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v["event"], "context_usage");
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);

    let u = ContextUsage {
        node_id: 5,
        captured_at: 9,
        model: "m".into(),
        total_tokens: 10,
        max_tokens: 100,
        auto_compact_threshold: None,
        categories: Some(vec![ContextCategory {
            id: Some("skills".into()),
            name: "Skills".into(),
            tokens: 4,
            kind: ContextKind::Used,
            items: vec![ContextItem {
                name: "x".into(),
                tokens: 4,
            }],
        }]),
    };
    let v = serde_json::to_value(&u).unwrap();
    assert!(v.get("auto_compact_threshold").is_none());
    assert_eq!(serde_json::from_value::<ContextUsage>(v).unwrap(), u);
    let c: ContextCategory =
        serde_json::from_str(r#"{"name":"n","tokens":1,"kind":"someday"}"#).unwrap();
    assert_eq!((c.kind, c.id, c.items.len()), (ContextKind::Other, None, 0));
}

#[test]
fn project_activity_round_trips_with_an_explicit_null() {
    for (running_since, wire) in [
        (
            Some(1_700),
            json!({"event": "project_activity", "project_id": 3, "running_since": 1_700}),
        ),
        (
            None,
            json!({"event": "project_activity", "project_id": 3, "running_since": null}),
        ),
    ] {
        let ev = Event::ProjectActivity {
            project_id: 3,
            running_since,
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v, wire);
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }
}

#[test]
fn chat_and_project_updates_round_trip_and_old_rows_read() {
    let r = parse(json!({"id": 1, "method": "chat.update",
        "params": {"node_id": 3, "title": "T", "tab_named": true, "by": "owner",
            "state": "archived"}}));
    assert_eq!(
        r.call,
        Call::ChatUpdate {
            node_id: 3,
            title: Some("T".into()),
            tab_named: Some(true),
            description: None,
            by: Author::Owner,
            collection: None,
            state: Some(ItemState::Archived),
        }
    );
    let r = parse(json!({"id": 2, "method": "project.update",
        "params": {"project_id": 1, "starred": true, "collection": "Work", "collection_id": 3}}));
    assert_eq!(
        r.call,
        Call::ProjectUpdate {
            project_id: 1,
            collection_id: Some(3),
            state: None,
            rules_go: None,
        }
    );
    let r = parse(json!({"id": 3, "method": "project.list",
        "params": {"include_trashed": true}}));
    assert_eq!(r.call, Call::ProjectList {});
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({"id": 3, "method": "project.list", "params": {}})
    );
    let p: Project =
        serde_json::from_value(json!({"id": 1, "path": "/p", "name": "p", "created_at": 5}))
            .unwrap();
    assert_eq!((p.state, p.collection_id), (ItemState::Active, INBOX));
    assert_eq!(
        Project::default().collection_id,
        INBOX,
        "a default record is in the Inbox: collection 0 never exists"
    );
    assert_eq!(
        serde_json::to_value(&p).unwrap(),
        json!({"id": 1, "path": "/p", "name": "p", "created_at": 5})
    );
    let ev = Event::ProjectUpdated {
        project: Project {
            collection_id: 3,
            state: ItemState::Archived,
            ..p.clone()
        },
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v["event"], "project_updated");
    assert_eq!(v["project"]["collection_id"], 3);
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    assert_eq!(p.restored_at, None);
    let restored = Project {
        restored_at: Some(9),
        ..p
    };
    let v = serde_json::to_value(&restored).unwrap();
    assert_eq!(v["restored_at"], 9);
    assert_eq!(serde_json::from_value::<Project>(v).unwrap(), restored);
}

#[test]
fn a_projects_folder_and_where_its_rules_go_are_optional() {
    let blank = json!({"id": 1, "path": "/c/x", "name": "x", "created_at": 5, "home": "/c/x",
        "rules_go": "clerse"});
    let p: Project = serde_json::from_value(blank.clone()).unwrap();
    assert_eq!(p.home.as_deref(), Some("/c/x"));
    assert_eq!(p.rules_go, RulesGo::Clerse);
    assert_eq!(serde_json::to_value(&p).unwrap(), blank);
    let old = json!({"id": 1, "path": "/x", "name": "x", "created_at": 5});
    let p: Project = serde_json::from_value(old.clone()).unwrap();
    assert_eq!((p.home.as_deref(), p.rules_go), (None, RulesGo::Repo));
    assert_eq!(serde_json::to_value(&p).unwrap(), old);
    let newer: RulesGo = serde_json::from_value(json!("elsewhere")).unwrap();
    assert_eq!(newer, RulesGo::Unknown);
    for (method, params, call) in [
        (
            "project.create",
            json!({}),
            Call::ProjectCreate {
                name: None,
                collection_id: None,
            },
        ),
        (
            "project.create",
            json!({"name": "x", "collection_id": 3}),
            Call::ProjectCreate {
                name: Some("x".into()),
                collection_id: Some(3),
            },
        ),
        (
            "project.update",
            json!({"project_id": 1, "rules_go": "linked"}),
            Call::ProjectUpdate {
                project_id: 1,
                collection_id: None,
                state: None,
                rules_go: Some(RulesGo::Linked),
            },
        ),
    ] {
        let v = json!({"id": 1, "method": method, "params": params});
        let r = parse(v.clone());
        assert_eq!(r.call, call);
        assert_eq!(serde_json::to_value(&r).unwrap(), v);
    }
}

#[test]
fn project_update_many_round_trips_each_patch_as_typed() {
    let v = json!({"id": 4, "method": "project.update_many", "params": {"updates": [
        {"project_id": 1, "collection_id": 3},
        {"project_id": 2, "state": "archived"},
        {"project_id": 5, "collection_id": 1, "state": "active"},
    ]}});
    let r = parse(v.clone());
    let patch = |project_id, collection_id, state| ProjectPatch {
        project_id,
        collection_id,
        state,
    };
    assert_eq!(
        r.call,
        Call::ProjectUpdateMany {
            updates: vec![
                patch(1, Some(3), None),
                patch(2, None, Some(ItemState::Archived)),
                patch(5, Some(INBOX), Some(ItemState::Active)),
            ],
        }
    );
    assert_eq!(serde_json::to_value(&r).unwrap(), v);
}

#[test]
fn project_add_takes_an_optional_collection() {
    for (v, collection_id) in [
        (
            json!({"id": 1, "method": "project.add", "params": {"path": "/p"}}),
            None,
        ),
        (
            json!({"id": 2, "method": "project.add",
                "params": {"path": "/p", "collection_id": 3}}),
            Some(3),
        ),
    ] {
        let r = parse(v.clone());
        assert_eq!(
            r.call,
            Call::ProjectAdd {
                path: "/p".into(),
                collection_id
            }
        );
        assert_eq!(serde_json::to_value(&r).unwrap(), v, "goes out as typed");
    }
}

#[test]
fn collection_calls_and_the_list_event_round_trip() {
    let calls = [
        (
            json!({"method": "collection.list", "params": {}}),
            Call::CollectionList {},
        ),
        (
            json!({"method": "collection.add", "params": {"name": "Work"}}),
            Call::CollectionAdd {
                name: "Work".into(),
            },
        ),
        (
            json!({"method": "collection.move", "params": {"collection_id": 2, "to": 1}}),
            Call::CollectionMove {
                collection_id: 2,
                to: 1,
            },
        ),
        (
            json!({"method": "collection.delete", "params": {"collection_id": 2}}),
            Call::CollectionDelete { collection_id: 2 },
        ),
        (
            json!({"method": "collection.restore",
                "params": {"collection_id": 2, "project_ids": [3, 4]}}),
            Call::CollectionRestore {
                collection_id: 2,
                project_ids: vec![3, 4],
            },
        ),
        (
            json!({"method": "collection.restore", "params": {"collection_id": 2}}),
            Call::CollectionRestore {
                collection_id: 2,
                project_ids: vec![],
            },
        ),
    ];
    for (i, (mut v, call)) in calls.into_iter().enumerate() {
        v["id"] = json!(i);
        let r = parse(v.clone());
        assert_eq!(r.call, call);
        assert_eq!(serde_json::to_value(&r).unwrap(), v, "goes out as typed");
    }
    let ev = Event::CollectionsUpdated {
        collections: vec![
            Collection {
                id: INBOX,
                name: "Inbox".into(),
                position: 0,
            },
            Collection {
                id: 7,
                name: "Work".into(),
                position: 1,
            },
        ],
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        v,
        json!({"event": "collections_updated", "collections": [
            {"id": 1, "name": "Inbox", "position": 0},
            {"id": 7, "name": "Work", "position": 1}]})
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    assert_eq!(
        serde_json::to_value([ErrorCode::InboxLocked, ErrorCode::AlreadyExists]).unwrap(),
        json!(["inbox_locked", "already_exists"])
    );
}

#[test]
fn folder_calls_the_record_and_the_event_round_trip() {
    let calls = [
        (
            json!({"id": 1, "method": "folder.get", "params": {"project_id": 2}}),
            Call::FolderGet {
                project_id: 2,
                path: None,
                driver: Driver::Claude,
            },
        ),
        (
            json!({"id": 1, "method": "folder.get", "params": {"project_id": 2, "path": "/repo"}}),
            Call::FolderGet {
                project_id: 2,
                path: Some("/repo".into()),
                driver: Driver::Claude,
            },
        ),
        (
            json!({"id": 1, "method": "folder.answer",
                "params": {"project_id": 2, "answer": "no"}}),
            Call::FolderAnswer {
                project_id: 2,
                path: None,
                driver: Driver::Claude,
                answer: FolderChoice::No,
                seen: None,
            },
        ),
        (
            json!({"id": 1, "method": "folder.answer",
                "params": {"project_id": 2, "path": "/repo", "driver": "antigravity", "answer": "yes"}}),
            Call::FolderAnswer {
                project_id: 2,
                path: Some("/repo".into()),
                driver: Driver::Antigravity,
                answer: FolderChoice::Yes,
                seen: None,
            },
        ),
        (
            json!({"id": 1, "method": "folder.list", "params": {}}),
            Call::FolderList {},
        ),
    ];
    for (v, call) in calls {
        let r = parse(v.clone());
        assert_eq!(r.call, call);
        assert_eq!(serde_json::to_value(&r).unwrap(), v);
    }
    let answer = json!({"id": 1, "method": "folder.answer",
        "params": {"project_id": 2, "answer": "yes", "seen": "ab"}});
    assert_eq!(serde_json::to_value(parse(answer.clone())).unwrap(), answer);
    let v = json!({"project_id": 2, "path": "/repo", "answer": "yes", "seen": "ab", "files": [".mcp.json"],
        "found": [{"kind": "server", "file": ".mcp.json", "name": "db", "text": "npx db"}],
        "problems": []});
    let record: FolderSettings = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(record.answer, Some(FolderChoice::Yes));
    assert_eq!(record.path.as_deref(), Some("/repo"));
    assert_eq!(serde_json::to_value(&record).unwrap(), v);
    let newer = json!({"kind": "gadget", "file": "f", "name": "", "text": ""});
    let newer: FolderItem = serde_json::from_value(newer).unwrap();
    assert_eq!(newer.kind, FolderItemKind::Other);
    let answered = |path: Option<&str>| {
        Event::FolderAnswered(FolderAnswered {
            project_id: 2,
            path: path.map(str::to_owned),
            driver: Driver::Claude,
            answer: FolderChoice::No,
        })
    };
    let ev = answered(Some("/repo"));
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        v,
        json!({"event": "folder_answered", "project_id": 2, "path": "/repo", "answer": "no"})
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    let before_3 = json!({"event": "folder_answered", "project_id": 2, "claude": "no"});
    assert_eq!(
        serde_json::from_value::<Event>(before_3).unwrap(),
        answered(None)
    );
    let before_3 =
        json!({"project_id": 2, "claude": "yes", "files": [], "found": [], "problems": []});
    let record: FolderSettings = serde_json::from_value(before_3).unwrap();
    assert_eq!(record.answer, Some(FolderChoice::Yes));
    let before_3 = parse(json!({"id": 1, "method": "folder.answer",
        "params": {"project_id": 2, "claude": "no"}}));
    assert!(matches!(
        before_3.call,
        Call::FolderAnswer {
            answer: FolderChoice::No,
            ..
        }
    ));
    let codes = [
        ErrorCode::FolderQuestion,
        ErrorCode::Conflict,
        ErrorCode::WentOn,
        ErrorCode::NotAllowed,
    ];
    assert_eq!(
        serde_json::to_value(codes).unwrap(),
        json!(["folder_question", "conflict", "went_on", "not_allowed"])
    );
    let gone = RpcError::repo_missing("/repo", "gone");
    let wire = json!({"code": "repo_missing", "message": "gone", "path": "/repo"});
    assert_eq!(serde_json::to_value(&gone).unwrap(), wire);
    assert_eq!(serde_json::from_value::<RpcError>(wire).unwrap(), gone);
    let asks = RpcError::folder_question(Driver::Antigravity, "/repo", "ask");
    let wire = json!({"code": "folder_question", "message": "ask", "driver": "antigravity",
        "path": "/repo"});
    assert_eq!(serde_json::to_value(&asks).unwrap(), wire);
    assert_eq!(serde_json::from_value::<RpcError>(wire).unwrap(), asks);
    let other = serde_json::to_value(RpcError::new(ErrorCode::Busy, "no")).unwrap();
    assert_eq!(other, json!({"code": "busy", "message": "no"}));
}

#[test]
fn allow_rule_calls_and_the_list_event_round_trip() {
    let calls = [
        (
            json!({"method": "allow_rule.list", "params": {}}),
            Call::AllowRuleList {},
        ),
        (
            json!({"method": "allow_rule.delete", "params": {"rule_id": 4}}),
            Call::AllowRuleDelete { rule_id: 4 },
        ),
        (
            json!({"method": "allow_rule.restore", "params": {"rule_id": 4}}),
            Call::AllowRuleRestore { rule_id: 4 },
        ),
    ];
    for (i, (mut v, call)) in calls.into_iter().enumerate() {
        v["id"] = json!(i);
        let r = parse(v.clone());
        assert_eq!(r.call, call);
        assert_eq!(serde_json::to_value(&r).unwrap(), v, "goes out as typed");
    }
    let ev = Event::AllowRulesUpdated {
        rules: vec![AllowRule {
            driver: crate::Driver::Claude,
            id: 4,
            project_id: 2,
            tool: "Bash".into(),
            kind: ToolKind::Command,
            created_at: 1_700,
        }],
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        v,
        json!({"event": "allow_rules_updated", "rules": [
            {"id": 4, "project_id": 2, "driver": "claude", "tool": "Bash",
             "kind": "command", "created_at": 1_700}]})
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
}

#[test]
fn usage_cost_and_turn_usage_round_trip() {
    let def = parse(json!({"id": 1, "method": "usage.cost", "params": {}}));
    assert_eq!(
        def.call,
        Call::UsageCost {
            days: 30,
            tz: None,
            tz_offset_min: 0
        }
    );
    let req = Request {
        id: 2,
        call: Call::UsageCost {
            days: 14,
            tz: None,
            tz_offset_min: -300,
        },
        once: None,
    };
    let v: Value = serde_json::from_str(&encode(&req)).unwrap();
    assert_eq!(
        v,
        json!({"id": 2, "method": "usage.cost", "params": {"days": 14, "tz_offset_min": -300}})
    );
    assert_eq!(parse(v), req);
    let named = json!({"id": 3, "method": "usage.cost",
        "params": {"days": 14, "tz": "America/New_York", "tz_offset_min": -300}});
    let kept: Value = serde_json::from_str(&encode(&parse(named.clone()))).unwrap();
    assert_eq!(kept, named);

    assert_eq!(TurnUsage::from_cli_usage(&json!(null)), None);
    assert_eq!(
        TurnUsage::from_cli_usage(&json!({
            "input_tokens": 0,
            "cache_creation_input_tokens": 0,
            "cache_read_input_tokens": 0,
            "output_tokens": 0
        })),
        None
    );
    let tu = TurnUsage::from_cli_usage(&json!({
        "input_tokens": 4,
        "cache_creation_input_tokens": 28_759,
        "cache_read_input_tokens": 52_299,
        "output_tokens": 198,
        "service_tier": "standard"
    }))
    .unwrap();
    assert_eq!(tu.total(), 81_260);
    let bare = serde_json::to_value(NodeContent::default()).unwrap();
    assert!(bare.get("usage").is_none());
    let with = NodeContent {
        usage: Some(tu),
        ..Default::default()
    };
    assert_eq!(
        serde_json::from_value::<NodeContent>(serde_json::to_value(&with).unwrap()).unwrap(),
        with
    );

    let report = CostReport {
        total_usd: 12.5,
        turns_without_cost: 2,
        days: vec![CostDay {
            day: "2026-12-08".into(),
            usd: 12.5,
        }],
        tokens: Some(CostTokens {
            input_uncached: 1_000,
            input_cached: 9_000,
            output: 500,
            cache_saved_usd: Some(4.2),
        }),
        by_canvas: vec![CostCanvas {
            project_id: 1,
            name: "clerse".into(),
            chats: 2,
            branches: 3,
            usd: 12.5,
            tokens: Some(10_500),
        }],
        by_chat: vec![CostChat {
            root_node: 10,
            name: "Permission bridge".into(),
            project_id: 1,
            project_name: "clerse".into(),
            branches: 3,
            usd: 12.5,
            tokens: None,
        }],
        by_model: vec![CostModel {
            model: "claude-opus-5-5".into(),
            usd: 12.5,
            tokens: Some(10_500),
        }],
    };
    let rv = serde_json::to_value(&report).unwrap();
    assert!(rv["by_chat"][0].get("tokens").is_none());
    assert_eq!(serde_json::from_value::<CostReport>(rv).unwrap(), report);
}

#[test]
fn chat_commands_call_event_and_record_round_trip() {
    let req = parse(json!({"id": 1, "method": "chat.commands", "params": {"node_id": 10}}));
    let own = Call::ChatCommands {
        node_id: 10,
        account_id: None,
    };
    assert_eq!(req.call, own);
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
    let params = json!({"node_id": 10, "account_id": 2});
    let req = parse(json!({"id": 1, "method": "chat.commands", "params": params}));
    let of_second = Call::ChatCommands {
        node_id: 10,
        account_id: Some(2),
    };
    assert_eq!(req.call, of_second);
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

    let bare = SlashCommand {
        name: "compact".into(),
        description: None,
        argument_hint: None,
        is_skill: false,
        terminal_only: false,
    };
    let bv = serde_json::to_value(&bare).unwrap();
    assert_eq!(bv, json!({"name": "compact"}));
    assert_eq!(serde_json::from_value::<SlashCommand>(bv).unwrap(), bare);

    let full = SlashCommand {
        name: "verify".into(),
        description: Some("Try your change and report if it works".into()),
        argument_hint: Some("[<target>]".into()),
        is_skill: true,
        terminal_only: false,
    };
    let term = SlashCommand {
        name: "doctor".into(),
        description: None,
        argument_hint: None,
        is_skill: false,
        terminal_only: true,
    };
    let ev = Event::ChatCommandsUpdated {
        node_id: 10,
        account_id: 2,
        commands: vec![bare, full, term],
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v["event"], "chat_commands_updated");
    assert_eq!((&v["node_id"], &v["account_id"]), (&json!(10), &json!(2)));
    assert_eq!(v["commands"][1]["is_skill"], true);
    assert_eq!(v["commands"][2]["terminal_only"], true);
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
}

#[test]
fn shell_calls_event_and_record_round_trip() {
    for (method, params, call) in [
        (
            "shell.list",
            json!({"node_id": 10}),
            Call::ShellList { node_id: 10 },
        ),
        ("shell.running", json!({}), Call::ShellRunning {}),
        ("agent.waiting", json!({}), Call::AgentWaiting {}),
        (
            "shell.output",
            json!({"shell_id": 3, "from": 7}),
            Call::ShellOutput {
                shell_id: 3,
                from: 7,
            },
        ),
        (
            "shell.stop",
            json!({"shell_id": 3}),
            Call::ShellStop { shell_id: 3 },
        ),
        (
            "shell.tell",
            json!({"shell_id": 3}),
            Call::ShellTell { shell_id: 3 },
        ),
    ] {
        let req = parse(json!({"id": 1, "method": method, "params": params}));
        assert_eq!(req.call, call);
        assert_eq!(serde_json::to_value(&req).unwrap()["params"], params);
    }
    let running = Shell {
        id: 5,
        project_id: 1,
        chat_id: 10,
        parent_node_id: 11,
        tool_call_id: "toolu_1".into(),
        command: "npm run dev".into(),
        title: String::new(),
        status: ShellStatus::Running,
        exit_code: None,
        started_at: 1000,
        ended_at: None,
        waited: false,
        told: false,
        quiet_since: None,
    };
    let v = serde_json::to_value(&running).unwrap();
    assert_eq!(
        v,
        json!({"id": 5, "project_id": 1, "chat_id": 10, "parent_node_id": 11,
               "tool_call_id": "toolu_1", "command": "npm run dev", "status": "running",
               "started_at": 1000})
    );
    assert_eq!(serde_json::from_value::<Shell>(v).unwrap(), running);
    let ev = Event::ShellUpdated {
        shell: Shell {
            title: "Start the site".into(),
            status: ShellStatus::Failed,
            exit_code: Some(1),
            ended_at: Some(9000),
            waited: true,
            told: true,
            ..running
        },
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v["event"], "shell_updated");
    assert_eq!(
        (&v["shell"]["status"], &v["shell"]["told"]),
        (&json!("failed"), &json!(true))
    );
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    let status: ShellStatus = serde_json::from_value(json!("paused")).unwrap();
    assert_eq!(status, ShellStatus::Unknown);
}

#[test]
fn a_deadline_can_be_absent_come_and_go() {
    let mut asked: PermissionRequest = serde_json::from_value(json!({
        "request_id": "4:1", "project_id": 1, "node_id": 4, "tool_name": "AskUserQuestion",
        "input": {}, "requested_at": 1_000
    }))
    .unwrap();
    assert_eq!((asked.deadline_ms, asked.span()), (None, None));
    let v = serde_json::to_value(&asked).unwrap();
    assert!(v.get("deadline_ms").is_none() && v.get("counts_from").is_none());
    asked.deadline_ms = Some(61_000);
    assert_eq!(asked.span(), Some((1_000, 61_000)));
    asked.counts_from = Some(31_000);
    assert_eq!(asked.span(), Some((31_000, 61_000)));
    for (deadline_ms, counts_from, wire) in [
        (
            Some(9),
            Some(3),
            json!({"event": "permission_deadline", "request_id": "4:1",
            "deadline_ms": 9, "counts_from": 3}),
        ),
        (
            None,
            None,
            json!({"event": "permission_deadline", "request_id": "4:1"}),
        ),
    ] {
        let ev = Event::PermissionDeadline {
            request_id: "4:1".into(),
            deadline_ms,
            counts_from,
        };
        assert_eq!(serde_json::to_value(&ev).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), ev);
    }
}

#[test]
fn an_unknown_or_missing_allow_reads_as_no() {
    let read = |v: Value| serde_json::from_value::<Allow>(v).unwrap();
    for a in [Allow::No, Allow::Once, Allow::Always] {
        assert_eq!(read(serde_json::to_value(a).unwrap()), a);
    }
    assert_eq!(serde_json::to_value(Allow::No).unwrap(), "no");
    assert_eq!(read(json!("for_an_hour")), Allow::No);
    let missing: PermissionRequest = serde_json::from_value(json!({
        "request_id": "4:1", "project_id": 1, "node_id": 4, "tool_name": "Bash",
        "input": {}, "deadline_ms": 61_000
    }))
    .unwrap();
    assert_eq!(missing.allow, Allow::No);
    use Decision::{Allow as Yes, AllowAlways, Defer, Deny};
    let offers = |a: Allow| [Yes, AllowAlways, Deny, Defer].map(|d| a.takes(d));
    assert_eq!(offers(Allow::No), [false, false, true, true]);
    assert_eq!(offers(Allow::Once), [true, false, true, true]);
    assert_eq!(offers(Allow::Always), [true; 4]);
}

#[test]
fn a_request_says_whose_rule_asks() {
    let read = |rule: Value| -> PermissionRequest {
        serde_json::from_value(json!({
            "request_id": "4:1", "project_id": 1, "node_id": 4, "tool_name": "Bash",
            "input": {}, "deadline_ms": 61_000, "ask_rule": rule
        }))
        .unwrap()
    };
    for (word, source) in [
        ("project", RuleSource::Project),
        ("local", RuleSource::Local),
        ("user", RuleSource::User),
        ("managed", RuleSource::Managed),
        ("unnamed", RuleSource::Unnamed),
        ("other", RuleSource::Other),
    ] {
        let req = read(json!(word));
        assert_eq!(req.ask_rule, Some(source));
        assert_eq!(serde_json::to_value(&req).unwrap()["ask_rule"], word);
    }
    assert_eq!(read(json!("someday")).ask_rule, Some(RuleSource::Other));
    let none = read(Value::Null);
    assert_eq!(none.ask_rule, None);
    assert!(
        serde_json::to_value(&none)
            .unwrap()
            .get("ask_rule")
            .is_none()
    );
}

#[test]
fn a_node_with_values_this_build_does_not_know_still_reads() {
    let n: Node = serde_json::from_value(json!({
        "id": 1, "project_id": 1, "parent_id": null, "role": "tool", "status": "paused",
        "content": {"text": "x", "attachments": [{"id": 1, "kind": "audio", "name": "a", "size": 1}]},
        "account_id": 1, "claude_session_id": null, "created_at": 1
    }))
    .unwrap();
    assert_eq!((n.role, n.status), (Role::Unknown, NodeStatus::Unknown));
    assert_eq!(n.content.attachments[0].kind, AttachmentKind::Unknown);
}

#[test]
fn daemon_version_and_stop_round_trip() {
    let req = parse(json!({"id": 1, "method": "daemon.version", "params": {}}));
    let asks = |key, tells_user| Call::DaemonVersion {
        key,
        tells_user,
        client: None,
        lean: false,
    };
    assert_eq!(req.call, asks(None, false));
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
    let params = json!({"key": "k", "tells_user": true});
    let req = parse(json!({"id": 1, "method": "daemon.version", "params": params}));
    assert_eq!(req.call, asks(Some("k".into()), true));
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
    for (params, force) in [(json!({}), false), (json!({"force": true}), true)] {
        let req = parse(json!({"id": 2, "method": "daemon.stop", "params": params}));
        assert_eq!(req.call, Call::DaemonStop { force });
        assert_eq!(serde_json::to_value(&req).unwrap()["params"], params);
    }
    let v = json!({"version": "0.3.0", "protocol": 3, "since": "later"});
    let v: DaemonVersion = serde_json::from_value(v).unwrap();
    assert_eq!((v.version.as_str(), v.protocol), ("0.3.0", 3));
    assert!(!v.work.any());
    let v = json!({"version": "0.2.0", "protocol": 2, "started_at": 1_700_000_000_000_i64,
        "turns": 1, "asides": 0, "descriptions": 0, "shells": 0, "agents": 2, "pid": 77});
    let read: DaemonVersion = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(read.started_at, 1_700_000_000_000);
    assert_eq!((read.work.turns, read.work.agents), (1, 2));
    assert!(read.work.any());
    assert_eq!(serde_json::to_value(&read).unwrap(), v);
    assert!(!read.replaced && !read.locked, "an older one does not say");
    let v = json!({"version": "0.2.0", "protocol": 2, "started_at": 1,
        "put_aside": "/data/canvas.db.old", "replaced": true,
        "turns": 0, "asides": 0, "descriptions": 0, "shells": 0, "agents": 0, "pid": 0});
    let read: DaemonVersion = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(read.put_aside.as_deref(), Some("/data/canvas.db.old"));
    assert!(read.replaced);
    assert_eq!(serde_json::to_value(read).unwrap(), v);
}

#[test]
fn which_chats_stand_on_a_canvas_round_trips() {
    let calls = [
        (
            json!({"id": 1, "method": "canvas.chats", "params": {"project_id": 2}}),
            Call::CanvasChats { project_id: 2 },
        ),
        (
            json!({"id": 1, "method": "canvas.show", "params": {"project_id": 2, "node_id": 7}}),
            Call::CanvasShow {
                project_id: 2,
                node_id: 7,
            },
        ),
        (
            json!({"id": 1, "method": "canvas.pin", "params": {"node_id": 7, "pinned": true}}),
            Call::CanvasPin {
                node_id: 7,
                pinned: true,
            },
        ),
    ];
    for (wire, call) in calls {
        let req = parse(wire.clone());
        assert_eq!(req.call, call);
        assert_eq!(serde_json::to_value(&req).unwrap(), wire);
    }
    let wire = json!({"event": "canvas_chats_updated", "canvas": {"project_id": 2, "chats": [
        {"chat_id": 7, "folder_id": 3, "pinned": true, "used_at": 9, "number": 5, "place": 0},
        {"chat_id": 8, "folder_id": 2, "used_at": 5}]}});
    let event: Event = serde_json::from_value(wire.clone()).unwrap();
    let Event::CanvasChatsUpdated { canvas } = &event else {
        panic!("{event:?}")
    };
    assert_eq!(
        (canvas.chats[0].folder_id, canvas.chats[1].pinned),
        (3, false)
    );
    let spots = canvas.chats.iter().map(|c| (c.number, c.place));
    assert!(spots.eq([(Some(5), Some(0)), (None, None)]));
    assert_eq!(serde_json::to_value(&event).unwrap(), wire);
    let full = CanvasFull {
        looked_at: 1,
        busy: 3,
        pinned: 1,
    };
    let wire = json!({"code": "canvas_full", "message": "no", "full":
        {"looked_at": 1, "busy": 3, "pinned": 1}});
    let error = RpcError::canvas_full(full, "no");
    assert_eq!(serde_json::to_value(&error).unwrap(), wire);
    assert_eq!(serde_json::from_value::<RpcError>(wire).unwrap(), error);
}

#[test]
fn only_a_small_file_of_our_own_is_read_as_a_key() {
    let dir = std::env::temp_dir().join(format!("clerse-key-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("k");
    let why = || crate::read_key(&path).unwrap_err().to_string();
    assert!(why().contains("No such file"));
    std::fs::write(&path, "abc").unwrap();
    assert_eq!(crate::read_key(&path).unwrap(), "abc");
    let link = dir.join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let linked = crate::read_key(&link).unwrap_err().to_string();
    assert!(linked.contains("a link"), "{linked}");
    std::fs::write(&path, "x".repeat(1025)).unwrap();
    assert!(why().contains("too long"));
    std::fs::remove_file(&path).unwrap();
    let fifo = std::process::Command::new("mkfifo").arg(&path).status();
    assert!(fifo.unwrap().success());
    assert!(why().contains("not a file"), "and it does not wait");
    if !rustix::process::geteuid().is_root() {
        let theirs = crate::read_key(std::path::Path::new("/etc/passwd")).unwrap_err();
        assert!(theirs.to_string().contains("another user"), "{theirs}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_key_lies_beside_its_socket() {
    let key = crate::key_path(std::path::Path::new("/run/a b/my.sock"));
    assert_eq!(key, std::path::Path::new("/run/a b/my.sock.key"));
}

#[test]
fn agent_call_event_and_record_round_trip() {
    let req = parse(json!({"id": 1, "method": "agent.list", "params": {"node_id": 10}}));
    assert_eq!(req.call, Call::AgentList { node_id: 10 });
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
    let req = parse(json!({"id": 2, "method": "agent.nodes", "params": {"agent_id": 3}}));
    assert_eq!(req.call, Call::AgentNodes { agent_id: 3 });
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

    let running = Agent {
        id: 3,
        chat_id: 10,
        description: "Read files".into(),
        ..Agent::started(1, 11, "toolu_1", 1000)
    };
    let rv = serde_json::to_value(&running).unwrap();
    assert_eq!(
        rv,
        json!({"id": 3, "project_id": 1, "chat_id": 10, "parent_node_id": 11,
               "tool_call_id": "toolu_1", "description": "Read files", "status": "running",
               "tool_call_count": 0, "started_at": 1000})
    );
    assert_eq!(serde_json::from_value::<Agent>(rv).unwrap(), running);
    let status = |s: &str| serde_json::from_value::<AgentStatus>(json!(s)).unwrap();
    assert_eq!(status("stopped"), AgentStatus::Stopped);
    assert_eq!(status("paused"), AgentStatus::Unknown);
    let stuck = Agent {
        stuck: Some("asked twice, no answer".into()),
        asks_folder: true,
        asks_about: Some(FolderAsked {
            driver: Driver::Antigravity,
            path: "/repo".into(),
        }),
        ..running.clone()
    };
    let v = serde_json::to_value(&stuck).unwrap();
    assert_eq!(v["stuck"], "asked twice, no answer");
    let about = json!({"driver": "antigravity", "path": "/repo"});
    assert_eq!(v["asks_about"], about);
    assert_eq!(serde_json::from_value::<Agent>(v).unwrap(), stuck);

    let ev = Event::AgentUpdated {
        agent: Agent {
            parent_agent_id: Some(2),
            child_node_id: Some(40),
            reply_node_id: None,
            answer: Some("Two files, no notes".into()),
            agent_type: Some("general-purpose".into()),
            model: Some("claude-haiku-5-5".into()),
            account_id: Some(2),
            effort: Some("low".into()),
            status: AgentStatus::Done,
            tool_call_count: 2,
            recent_tools: vec!["Read a.txt".into(), "Glob *".into()],
            steps: vec![PlanTask {
                id: "1".into(),
                subject: "read files".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::Completed,
            }],
            ended_at: Some(9000),
            ..running
        },
    };
    let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(v["event"], "agent_updated");
    assert_eq!(v["agent"]["child_node_id"], 40);
    assert_eq!(v["agent"]["parent_agent_id"], 2);
    assert_eq!(v["agent"]["answer"], "Two files, no notes");
    assert_eq!(v["agent"]["status"], "done");
    assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
}

#[test]
fn chat_describe_request_and_response_round_trip() {
    let req = parse(json!({
        "id": 42,
        "method": "chat.describe",
        "params": {"node_id": 7}
    }));
    assert_eq!(
        req,
        Request {
            id: 42,
            call: Call::ChatDescribe { node_id: 7 },
            once: None
        }
    );
    assert_eq!(
        serde_json::to_value(&req).unwrap(),
        json!({"id": 42, "method": "chat.describe", "params": {"node_id": 7}})
    );

    let out = ChatDescribed {
        description: "Debugging the Unix socket reconnect loop.".into(),
    };
    let v = serde_json::to_value(&out).unwrap();
    assert_eq!(
        v,
        json!({"description": "Debugging the Unix socket reconnect loop."})
    );
    assert_eq!(serde_json::from_value::<ChatDescribed>(v).unwrap(), out);
}

#[test]
fn chat_nodes_and_its_record_round_trip() {
    let request = json!({"id": 5, "method": "chat.nodes", "params": {"node_id": 7}});
    let read = parse(request.clone());
    assert_eq!(read.call, Call::ChatNodes { node_id: 7 });
    assert_eq!(serde_json::to_value(&read).unwrap(), request);

    let node = json!({"id": 6, "project_id": 1, "parent_id": null, "role": "user",
        "status": "done", "content": {}, "account_id": 1, "claude_session_id": null,
        "created_at": 9});
    let node: Node = serde_json::from_value(node).unwrap();
    let wire = json!({"chat_id": 6, "nodes": [&node]});
    let chat = ChatNodes {
        chat_id: 6,
        nodes: vec![node],
    };
    assert_eq!(serde_json::to_value(&chat).unwrap(), wire);
    assert_eq!(serde_json::from_value::<ChatNodes>(wire).unwrap(), chat);
}

#[test]
fn the_calls_of_a_wipe_and_their_records_round_trip() {
    for (method, params, call) in [
        (
            "chat.wipe",
            json!({"node_id": 7}),
            Call::ChatWipe {
                node_id: 7,
                keep_window: true,
                now: false,
            },
        ),
        (
            "chat.wipe",
            json!({"node_id": 7, "now": true}),
            Call::ChatWipe {
                node_id: 7,
                keep_window: true,
                now: true,
            },
        ),
        (
            "chat.wipe",
            json!({"node_id": 7, "keep_window": false}),
            Call::ChatWipe {
                node_id: 7,
                keep_window: false,
                now: false,
            },
        ),
        (
            "chat.unwipe",
            json!({"wipe_id": 3}),
            Call::ChatUnwipe { wipe_id: 3 },
        ),
        ("wipe.list", json!({}), Call::WipeList {}),
    ] {
        let request = json!({"id": 5, "method": method, "params": params});
        let read = parse(request.clone());
        assert_eq!(read.call, call);
        assert_eq!(serde_json::to_value(&read).unwrap(), request);
    }

    let wiped = Wiped {
        wipe_id: 3,
        heir_id: 9,
        erased: None,
    };
    let erased = ErasedNow {
        log_emptied: true,
        old_words_gone: false,
        sessions_trashed: 2,
        sessions_left: 0,
        stays: vec![],
    };
    let and_stays = ErasedNow {
        sessions_left: 5,
        stays: [
            (WhyStays::Needed, false),
            (WhyStays::TrashOnOtherDisk, false),
            (WhyStays::InUse, true),
            (WhyStays::OtherCli, false),
            (WhyStays::Other, true),
        ]
        .map(|(why, tried_again)| SessionStays { why, tried_again })
        .into(),
        ..erased
    };
    let [erased, and_stays] = [erased, and_stays].map(|erased| Wiped {
        erased: Some(erased),
        ..wiped.clone()
    });
    let its_wire = json!({"wipe_id": 3, "heir_id": 9, "erased": {"log_emptied": true,
        "old_words_gone": false, "sessions_trashed": 2, "sessions_left": 0}});
    let mut wire_of_stays = its_wire.clone();
    wire_of_stays["erased"]["sessions_left"] = json!(5);
    wire_of_stays["erased"]["stays"] = json!([
        {"why": "needed", "tried_again": false},
        {"why": "trash_on_other_disk", "tried_again": false},
        {"why": "in_use", "tried_again": true},
        {"why": "other_cli", "tried_again": false},
        {"why": "other", "tried_again": true}]);
    let mut of_a_newer_daemon = wire_of_stays.clone();
    of_a_newer_daemon["erased"]["stays"][4]["why"] = json!("a new reason");
    let read = serde_json::from_value::<Wiped>(of_a_newer_daemon).unwrap();
    assert_eq!(read, and_stays);
    for (wiped, wire) in [
        (wiped, json!({"wipe_id": 3, "heir_id": 9})),
        (erased, its_wire),
        (and_stays, wire_of_stays),
    ] {
        assert_eq!(serde_json::to_value(&wiped).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Wiped>(wire).unwrap(), wiped);
    }

    let mut waits = WaitingWipe {
        wipe_id: 3,
        node_id: 7,
        heir_id: 9,
        project_id: 1,
        title: None,
        wiped_at: 1_000,
        erase_at: 2_000,
    };
    let mut wire = json!({"wipe_id": 3, "node_id": 7, "heir_id": 9, "project_id": 1,
        "wiped_at": 1_000, "erase_at": 2_000});
    for title in [None, Some("Harbour")] {
        waits.title = title.map(str::to_owned);
        if let Some(title) = title {
            wire["title"] = json!(title);
        }
        assert_eq!(serde_json::to_value(&waits).unwrap(), wire);
        let read: WaitingWipe = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(read, waits);
    }
}

#[test]
fn the_event_of_a_wipe_holds_numbers_only() {
    let event = Event::ChatWiped {
        wipe_id: 3,
        project_id: 1,
        node_id: 7,
        heir_id: 9,
        undone: false,
        chats: vec![8, 9],
        canvases: vec![1, 2],
    };
    let wire = json!({"event": "chat_wiped", "wipe_id": 3, "project_id": 1, "node_id": 7,
        "heir_id": 9, "undone": false, "chats": [8, 9], "canvases": [1, 2]});
    assert_eq!(serde_json::to_value(&event).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
}

#[test]
fn session_list_and_its_record_round_trip() {
    let request = json!({"id": 5, "method": "session.list", "params": {"project_id": 7}});
    let read = parse(request.clone());
    assert_eq!(read.call, Call::SessionList { project_id: 7 });
    assert_eq!(serde_json::to_value(&read).unwrap(), request);

    let id = "11111111-1111-4111-8111-111111111111";
    let named = json!({"session_id": id, "account_id": 2, "title": "The parser",
        "last_used": 1_798_192_800_000_i64, "messages": 4});
    let mut session = Session {
        session_id: id.into(),
        account_id: 2,
        title: Some("The parser".into()),
        last_used: 1_798_192_800_000,
        messages: 4,
    };
    assert_eq!(serde_json::to_value(&session).unwrap(), named);
    assert_eq!(serde_json::from_value::<Session>(named).unwrap(), session);

    session.title = None;
    let bare = json!({"session_id": id, "account_id": 2,
        "last_used": 1_798_192_800_000_i64, "messages": 4});
    assert_eq!(serde_json::to_value(&session).unwrap(), bare);
    assert_eq!(serde_json::from_value::<Session>(bare).unwrap(), session);
}

#[test]
fn a_session_is_opened_by_its_id_and_its_replies_say_where_they_are_from() {
    let request = json!({"id": 5, "method": "session.open", "params": {"project_id": 7,
        "account_id": 2, "session_id": "11111111-1111-4111-8111-111111111111"}});
    let read: Request = serde_json::from_value(request.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), request);

    let (opened, sent) = (SessionOpened { chat_id: 9 }, json!({"chat_id": 9}));
    assert_eq!(serde_json::to_value(opened).unwrap(), sent);
    let read: SessionOpened = serde_json::from_value(sent).unwrap();
    assert_eq!(read, opened);

    let from_file = json!({"text": "", "from_session_file": true});
    let read: NodeContent = serde_json::from_value(from_file.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), from_file);
    let ours = serde_json::to_value(NodeContent::default()).unwrap();
    assert_eq!(ours, json!({"text": ""}));
}

#[test]
fn the_calls_for_the_session_of_a_window_round_trip() {
    for method in ["session.line", "session.elsewhere"] {
        let request = json!({"id": 5, "method": method, "params": {"node_id": 7}});
        let read = parse(request.clone());
        assert_eq!(serde_json::to_value(&read).unwrap(), request);
    }
}

#[test]
fn the_answers_about_the_session_of_a_window_round_trip() {
    let line = SessionLine {
        line: "cd '/a' && claude".into(),
    };
    let sent = json!({"line": "cd '/a' && claude"});
    assert_eq!(serde_json::to_value(&line).unwrap(), sent);
    assert_eq!(serde_json::from_value::<SessionLine>(sent).unwrap(), line);
    for open in [true, false] {
        let (elsewhere, sent) = (SessionElsewhere { open }, json!({"open": open}));
        assert_eq!(serde_json::to_value(elsewhere).unwrap(), sent);
        let read: SessionElsewhere = serde_json::from_value(sent).unwrap();
        assert_eq!(read, elsewhere);
    }
}

#[test]
fn the_attachment_limits_are_the_ones_protocol_md_names() {
    let doc = include_str!("../../../docs/spec/PROTOCOL.md");
    let mib = |b: u64| b / (1024 * 1024);
    let said = format!(
        "<={MAX_ATTACHMENTS} attachments; image <={} MiB decoded; text <={} KiB each and {} MiB in all; {} MiB total; name 1-{MAX_ATTACHMENT_NAME_CHARS} characters",
        mib(MAX_IMAGE_BYTES),
        MAX_TEXT_BYTES / 1024,
        mib(MAX_TEXT_TOTAL),
        mib(MAX_ATTACHMENT_TOTAL),
    );
    assert!(doc.contains(&said), "PROTOCOL.md should say: {said}");
    assert!(doc.contains("`image/png\\|jpeg\\|gif\\|webp`"));
    assert_eq!(
        IMAGE_TYPES.map(|t| t.trim_start_matches("image/")),
        ["png", "jpeg", "gif", "webp"]
    );
}

fn bytes(text: &[u8]) -> TerminalBytes {
    TerminalBytes(text.to_vec())
}

const SHELL: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

fn shell_name() -> ShellName {
    ShellName(SHELL.into())
}

#[test]
fn terminal_calls_round_trip_and_leave_out_what_is_not_set() {
    let (cols, rows, shell) = (80, 24, shell_name());
    for (method, params, call) in [
        (
            "terminal.list",
            json!({"project_id": 2}),
            Call::TerminalList { project_id: 2 },
        ),
        (
            "terminal.open",
            json!({"project_id": 2, "cols": 80, "rows": 24}),
            Call::TerminalOpen {
                project_id: 2,
                node_id: None,
                cols,
                rows,
            },
        ),
        (
            "terminal.start",
            json!({"terminal_id": 4, "cols": 80, "rows": 24}),
            Call::TerminalStart {
                terminal_id: 4,
                cols,
                rows,
            },
        ),
        (
            "terminal.rename",
            json!({"terminal_id": 4, "name": "build"}),
            Call::TerminalRename {
                terminal_id: 4,
                name: "build".into(),
            },
        ),
        (
            "terminal.close",
            json!({"terminal_id": 4}),
            Call::TerminalClose {
                terminal_id: 4,
                anyway: false,
            },
        ),
        (
            "terminal.read",
            json!({"shell": SHELL, "from": 7, "wait": true, "most": 4096, "skip": true}),
            Call::TerminalRead {
                shell: shell.clone(),
                from: 7,
                wait: true,
                most: Some(4096),
                skip: true,
            },
        ),
        (
            "terminal.write",
            json!({"shell": SHELL, "data": "bHMN"}),
            Call::TerminalWrite {
                shell: shell.clone(),
                data: bytes(b"ls\r"),
                answer: false,
            },
        ),
        (
            "terminal.write",
            json!({"shell": SHELL, "data": "G1sxOzFS", "answer": true}),
            Call::TerminalWrite {
                shell: shell.clone(),
                data: bytes(b"\x1b[1;1R"),
                answer: true,
            },
        ),
        (
            "terminal.resize",
            json!({"shell": SHELL, "cols": 80, "rows": 24}),
            Call::TerminalResize { shell, cols, rows },
        ),
    ] {
        let wire = json!({"id": 1, "method": method, "params": params});
        let request = Request {
            id: 1,
            call,
            once: None,
        };
        assert_eq!(serde_json::to_value(&request).unwrap(), wire);
        let mut newer = wire;
        newer["params"]["of_later"] = json!(1);
        assert_eq!(parse(newer), request);
    }
    let least = json!({"id": 1, "method": "terminal.read", "params": {"shell": SHELL}});
    let from_the_first = Call::TerminalRead {
        shell: shell_name(),
        from: 0,
        wait: false,
        most: None,
        skip: false,
    };
    assert_eq!(parse(least).call, from_the_first);
}

#[test]
fn a_terminal_whose_size_nobody_knows_reads_and_so_does_a_state_of_later() {
    let lost = json!({"id": 4, "project_id": 2, "folder": "/a", "shell": SHELL, "state": "lost",
                      "busy": false, "opened_at": 1000});
    let read: Terminal = serde_json::from_value(lost.clone()).unwrap();
    assert_eq!((read.cols, read.rows), (None, None));
    assert_eq!(read.state, TerminalState::Lost);
    assert_eq!(serde_json::to_value(&read).unwrap(), lost);

    let mut open = lost;
    for (field, value) in [
        ("state", json!("open")),
        ("cols", json!(80)),
        ("rows", json!(24)),
        ("name", json!("build")),
    ] {
        open[field] = value;
    }
    let read: Terminal = serde_json::from_value(open.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), open);
    for (wire, state) in [
        ("ended", TerminalState::Ended),
        ("away", TerminalState::Away),
        ("other_version", TerminalState::OtherVersion),
        ("frozen", TerminalState::Unknown),
    ] {
        open["state"] = json!(wire);
        let read: Terminal = serde_json::from_value(open.clone()).unwrap();
        assert_eq!(read.state, state);
    }
}

#[test]
fn a_terminals_output_comes_back_to_the_byte_also_when_it_is_no_text() {
    let every_byte: Vec<u8> = (0..=255).collect();
    let output = TerminalOutput {
        shown: TerminalShown {
            from: 100,
            end: 356,
            start: Some(bytes(b"\x1b[1m")),
            pieces: vec![TerminalPiece {
                cols: 80,
                rows: 24,
                data: TerminalBytes(every_byte),
            }],
            skipped: Some(90),
            ended: Some(ShellEnded {
                code: None,
                signal: Some(9),
                typed: true,
            }),
        },
        answers: true,
    };
    let wire = serde_json::to_value(&output).unwrap();
    assert_eq!(wire["start"], "G1sxbQ==");
    assert_eq!(wire["ended"], json!({"signal": 9, "typed": true}));
    let read: TerminalOutput = serde_json::from_value(wire).unwrap();
    assert_eq!(read, output);

    let nothing_new = json!({"from": 7, "end": 7, "pieces": [], "answers": false});
    let read: TerminalOutput = serde_json::from_value(nothing_new.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), nothing_new);
}

#[test]
fn terminal_bytes_are_never_named() {
    const SECRET: &str = "plum-tart-4711";
    let data = bytes(SECRET.as_bytes());
    let as_numbers = format!("{:?}", SECRET.as_bytes());
    let as_numbers = as_numbers.trim_matches(['[', ']']).to_owned();
    let in_base64 = "cGx1bS10YXJ0LTQ3MTE=";
    let names_nothing = |said: String| {
        for secret in [SECRET, &as_numbers, in_base64, "4711"] {
            assert!(!said.contains(secret), "{said}");
        }
    };
    let shown = TerminalShown {
        from: 0,
        end: 14,
        start: Some(data.clone()),
        pieces: vec![TerminalPiece {
            cols: 80,
            rows: 24,
            data: data.clone(),
        }],
        skipped: None,
        ended: None,
    };
    let env = keeper::Env(vec![(data.clone(), data.clone())]);
    let open = keeper::Open {
        shell: shell_name(),
        program: "/bin/sh".into(),
        args: vec![],
        folder: "/a".into(),
        env: env.clone(),
        cols: 80,
        rows: 24,
    };
    let output = TerminalOutput {
        shown,
        answers: true,
    };
    let result = Outcome::Result(serde_json::to_value(&output).unwrap());
    let response = Response {
        again: false,
        id: 1,
        outcome: result,
    };
    let (shell, answer) = (shell_name(), false);
    assert_eq!(format!("{data:?}"), "14 bytes");
    names_nothing(format!("{output:?} {env:?} {open:?}"));
    names_nothing(format!("{response:?}"));
    names_nothing(format!("{:?}", ServerMsg::Response(response.clone())));
    names_nothing(format!("{:?}", keeper::Said::Response(response)));
    names_nothing(format!(
        "{:?}",
        keeper::Call::Write {
            shell: shell.clone(),
            data: data.clone(),
            answer
        }
    ));
    let write = Call::TerminalWrite {
        shell,
        data,
        answer,
    };
    names_nothing(format!(
        "{:?}",
        Request {
            id: 1,
            call: write,
            once: None
        }
    ));

    for broken in [
        json!(SECRET),
        json!(4711),
        json!([SECRET]),
        json!({SECRET: 1}),
    ] {
        let params = json!({"shell": SHELL, "data": broken});
        for method in ["terminal.write", "write"] {
            let wire = json!({"id": 1, "method": method, "params": params}).to_string();
            let error = match method {
                "write" => serde_json::from_str::<keeper::Request>(&wire).unwrap_err(),
                _ => serde_json::from_str::<Request>(&wire).unwrap_err(),
            };
            assert!(error.to_string().starts_with("not base64"), "{error}");
        }
        let output = json!({"from": 0, "end": 1, "pieces": [], "start": broken});
        names_nothing(
            serde_json::from_value::<TerminalOutput>(output)
                .unwrap_err()
                .to_string(),
        );
        for env in [
            broken.clone(),
            json!([broken]),
            json!([["SE9NRQ==", broken]]),
            json!([["SE9NRQ==", "L2E=", broken]]),
        ] {
            let params = json!({"shell": SHELL, "program": "/bin/sh", "folder": "/a", "env": env,
                                "cols": 80, "rows": 24});
            let wire = json!({"id": 1, "method": "open", "params": params}).to_string();
            let error = serde_json::from_str::<keeper::Request>(&wire).unwrap_err();
            assert!(
                error.to_string().starts_with("not pairs of base64"),
                "{error}"
            );
        }
    }
}

#[test]
fn an_answer_that_could_be_a_terminals_shows_nothing_whatever_its_shape() {
    const SECRET: &str = "plum-tart";
    let piece = json!([80, 24, SECRET]);
    for odd in [
        json!({"from": 0, "end": 9, "start": SECRET}),
        json!({"from": 0, "end": 9, "start": SECRET, "pieces": null}),
        json!({"start": SECRET, "pieces": {"0": piece}}),
        json!({"pieces": [piece]}),
        json!({"from": 0, "end": SECRET}),
        json!({"ended": {"typed": SECRET}}),
        json!({"data": SECRET}),
        json!({"shown": {"start": SECRET}}),
        json!({"all": [{"pieces": [piece]}]}),
        json!([0, 9, SECRET, [piece]]),
        json!([[SECRET]]),
        json!(SECRET),
    ] {
        let line = json!({"id": 1, "result": odd}).to_string();
        let response: Response = serde_json::from_str(&line).unwrap();
        let message: ServerMsg = serde_json::from_str(&line).unwrap();
        let said: keeper::Said = serde_json::from_str(&line).unwrap();
        for shown in [
            format!("{response:?}"),
            format!("{response:#?}"),
            format!("{message:?}"),
            format!("{said:?}"),
        ] {
            assert!(!shown.contains("plum"), "{line} shows {shown}");
        }
    }
}

#[test]
fn every_terminal_call_has_its_method_in_the_list() {
    let params = json!({"project_id": 1, "terminal_id": 1, "name": "", "shell": SHELL,
                        "data": "", "cols": 80, "rows": 24});
    for end in [
        "list", "open", "start", "rename", "close", "read", "write", "resize",
    ] {
        let method = format!("terminal.{end}");
        parse(json!({"id": 1, "method": method, "params": params}));
        assert_eq!(terminal_method(&method), Some(method.as_str()));
    }
    for other in ["shell.list", "terminal", "terminal.write ", "plum-tart"] {
        assert_eq!(terminal_method(other), None);
    }
}

#[test]
fn other_answers_still_show_what_they_hold() {
    let result = Outcome::Result(json!({"text": "kept"}));
    assert_eq!(
        format!("{result:?}"),
        r#"Result(Object {"text": String("kept")})"#
    );
    let error = RpcError::new(ErrorCode::Busy, "m");
    let shown = format!("{:?}", Outcome::Error(error.clone()));
    assert_eq!(shown, format!("Error({error:?})"));
}

#[test]
fn what_the_keeper_is_asked_and_says_round_trips() {
    use keeper::{Call, Event, HeldShell, Open, Request, Said};
    let (cols, rows, shell) = (80, 24, shell_name());
    let pair = |name: &[u8], value: &[u8]| (bytes(name), bytes(value));
    let size = json!({"shell": SHELL, "cols": 80, "rows": 24});
    let mut open = size.clone();
    open["program"] = json!("/bin/zsh");
    open["folder"] = json!("/a");
    open["env"] = json!([["SE9NRQ==", "L2E="], ["WA==", "/w=="]]);
    let opens = |args: &[&str]| {
        Call::Open(Open {
            shell: shell_name(),
            program: "/bin/zsh".into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            folder: "/a".into(),
            env: keeper::Env(vec![pair(b"HOME", b"/a"), pair(b"X", b"\xff")]),
            cols,
            rows,
        })
    };
    let mut as_login = open.clone();
    as_login["args"] = json!(["-l"]);
    for (method, params, call) in [
        ("open", open, opens(&[])),
        ("open", as_login, opens(&["-l"])),
        (
            "read",
            json!({"shell": SHELL, "from": 7, "wait": true, "most": 4096, "skip": true}),
            Call::Read {
                shell: shell.clone(),
                from: 7,
                wait: true,
                most: Some(4096),
                skip: true,
            },
        ),
        (
            "write",
            json!({"shell": SHELL, "data": "G1sxOzFS", "answer": true}),
            Call::Write {
                shell: shell.clone(),
                data: bytes(b"\x1b[1;1R"),
                answer: true,
            },
        ),
        ("resize", size, Call::Resize { shell, cols, rows }),
    ] {
        let wire = json!({"id": 1, "method": method, "params": params});
        let request = Request { id: 1, call };
        assert_eq!(serde_json::to_value(&request).unwrap(), wire);
        let mut newer = wire;
        newer["params"]["of_later"] = json!(1);
        assert_eq!(serde_json::from_value::<Request>(newer).unwrap(), request);
    }

    let read = |line: Value| serde_json::from_value::<Said>(line).unwrap();
    let changed = HeldShell {
        shell: shell_name(),
        cols,
        rows,
        busy: true,
        ended: None,
    };
    let wire =
        json!({"event": "shell_changed", "shell": SHELL, "cols": 80, "rows": 24, "busy": true});
    assert_eq!(
        read(wire.clone()),
        Said::Event(Event::ShellChanged(changed))
    );
    assert_eq!(serde_json::to_value(read(wire.clone())).unwrap(), wire);
    let of_later = json!({"event": "shell_moved", "shell": SHELL, "to": 3});
    assert_eq!(read(of_later), Said::Event(Event::Unknown));
}

#[test]
fn hello_list_and_close_of_the_keeper_stay_to_the_letter() {
    use keeper::{Call, HeldShell, Hello, PROTOCOL, Request};
    let close = |anyway| Call::Close {
        shell: shell_name(),
        anyway,
    };
    let hello = Hello {
        protocol: 1,
        release: "0.2.7".into(),
    };
    assert_eq!(PROTOCOL, hello.protocol);
    let held = |ended| HeldShell {
        shell: shell_name(),
        cols: 80,
        rows: 24,
        busy: false,
        ended,
    };
    let ended = |code, signal, typed| {
        Some(ShellEnded {
            code,
            signal,
            typed,
        })
    };
    let all = [
        held(None),
        held(ended(Some(1), None, false)),
        held(ended(None, Some(9), true)),
        held(ended(None, None, true)),
    ];
    let (busy, gone) = (ErrorCode::Busy, ErrorCode::NotFound);
    let (away, no) = (ErrorCode::NotAllowed, |code| RpcError::new(code, "…"));
    let result = |value: Value| Outcome::Result(value);
    let doc = include_str!("../../../docs/spec/PROTOCOL.md");
    let documented = |line: &str| assert!(doc.contains(line), "PROTOCOL.md lacks {line}");

    for (line, call) in [
        (r#"{"id":1,"method":"hello","params":{}}"#, Call::Hello {}),
        (r#"{"id":2,"method":"list","params":{}}"#, Call::List {}),
        (
            r#"{"id":3,"method":"close","params":{"shell":"0f1e2d3c4b5a69788796a5b4c3d2e1f0"}}"#,
            close(false),
        ),
        (
            r#"{"id":3,"method":"close","params":{"shell":"0f1e2d3c4b5a69788796a5b4c3d2e1f0","anyway":true}}"#,
            close(true),
        ),
    ] {
        let id = serde_json::from_str::<Value>(line).unwrap()["id"].as_u64();
        let request = Request {
            id: id.unwrap(),
            call,
        };
        assert_eq!(encode(&request).trim_end(), line);
        assert_eq!(serde_json::from_str::<Request>(line).unwrap(), request);
        documented(line);
    }
    for (line, id, outcome) in [
        (
            r#"{"id":1,"result":{"protocol":1,"release":"0.2.7"}}"#,
            1,
            result(json!({"protocol": hello.protocol, "release": hello.release})),
        ),
        (r#"{"id":3,"result":null}"#, 3, result(Value::Null)),
        (
            r#"{"id":1,"error":{"code":"not_allowed","message":"…"}}"#,
            1,
            Outcome::Error(no(away)),
        ),
        (
            r#"{"id":3,"error":{"code":"busy","message":"…"}}"#,
            3,
            Outcome::Error(no(busy)),
        ),
        (
            r#"{"id":3,"error":{"code":"not_found","message":"…"}}"#,
            3,
            Outcome::Error(no(gone)),
        ),
    ] {
        let response = Response {
            id,
            again: false,
            outcome,
        };
        assert_eq!(encode(&response).trim_end(), line);
        assert_eq!(serde_json::from_str::<Response>(line).unwrap(), response);
        documented(line);
    }
    assert_eq!(
        serde_json::to_string(&hello).unwrap(),
        r#"{"protocol":1,"release":"0.2.7"}"#
    );
    for (line, shell) in [
        r#"{"shell":"0f1e2d3c4b5a69788796a5b4c3d2e1f0","cols":80,"rows":24,"busy":false}"#,
        r#"{"shell":"0f1e2d3c4b5a69788796a5b4c3d2e1f0","cols":80,"rows":24,"busy":false,"ended":{"code":1,"typed":false}}"#,
        r#"{"shell":"0f1e2d3c4b5a69788796a5b4c3d2e1f0","cols":80,"rows":24,"busy":false,"ended":{"signal":9,"typed":true}}"#,
        r#"{"shell":"0f1e2d3c4b5a69788796a5b4c3d2e1f0","cols":80,"rows":24,"busy":false,"ended":{"typed":true}}"#,
    ]
    .into_iter()
    .zip(all)
    {
        assert_eq!(serde_json::to_string(&shell).unwrap(), line);
        assert_eq!(serde_json::from_str::<HeldShell>(line).unwrap(), shell);
        documented(line);
    }
}

#[test]
fn what_protocol_md_calls_unbuilt_does_not_exist() {
    let doc = include_str!("../../../docs/spec/PROTOCOL.md");
    let (_, rest) = doc
        .split_once("\n## Designed, not built\n")
        .expect("PROTOCOL.md keeps its section \"Designed, not built\", also when it is empty");
    let section = rest.split("\n## ").next().unwrap();
    let names = |cell: &'static str| cell.split('`').skip(1).step_by(2);
    let methods = section
        .lines()
        .filter_map(|line| line.strip_prefix('|')?.split('|').next())
        .flat_map(names)
        .map(|name| {
            let call = json!({"id": 1, "method": name, "params": {}});
            (name, serde_json::from_value::<Request>(call).err())
        });
    let events = section
        .lines()
        .filter_map(|line| line.strip_prefix("Events:"))
        .flat_map(names)
        .map(|name| {
            let event = json!({ "event": name });
            (name, serde_json::from_value::<Event>(event).err())
        });
    let built: Vec<_> = methods
        .chain(events)
        .filter(|(_, error)| {
            !error
                .as_ref()
                .is_some_and(|e| e.to_string().starts_with("unknown variant"))
        })
        .map(|(name, _)| name)
        .collect();
    assert!(
        built.is_empty(),
        "PROTOCOL.md calls these \"Designed, not built\", but they exist; move each into the tables below: {built:?}"
    );
}

#[test]
fn the_repos_of_a_chat_round_trip() {
    let of = json!({"node_id": 7, "path": "/a"});
    let (node_id, path) = (7, "/a".to_owned());
    let calls = [
        (
            json!({"id": 1, "method": "repo.list", "params": {"project_id": 2}}),
            Call::RepoList { project_id: 2 },
        ),
        (
            json!({"id": 1, "method": "repo.add", "params": of}),
            Call::RepoAdd {
                node_id,
                path: path.clone(),
            },
        ),
        (
            json!({"id": 1, "method": "repo.remove", "params": of}),
            Call::RepoRemove { node_id, path },
        ),
        (
            json!({"id": 1, "method": "branch.create",
                "params": {"project_id": 2, "parent_id": null, "repos": ["/a", "/b"]}}),
            Call::BranchCreate {
                project_id: 2,
                parent_id: None,
                message_id: None,
                options: TurnOptions::default(),
                repos: Some(vec!["/a".into(), "/b".into()]),
            },
        ),
    ];
    for (wire, call) in calls {
        let req = parse(wire.clone());
        assert_eq!(req.call, call);
        assert_eq!(serde_json::to_value(&req).unwrap(), wire);
    }
    let wire = json!({"event": "chat_repos_updated", "chat": {"chat_id": 7, "repos": [
        {"path": "/a", "there": true}, {"path": "/b", "there": false}]}});
    let event: Event = serde_json::from_value(wire.clone()).unwrap();
    let repo = |path: &str, there| Repo {
        path: path.into(),
        there,
        not_linked: None,
    };
    let chat = ChatRepos {
        chat_id: 7,
        repos: vec![repo("/a", true), repo("/b", false)],
    };
    assert_eq!(event, Event::ChatReposUpdated { chat });
    assert_eq!(serde_json::to_value(&event).unwrap(), wire);
    for (wire, repos) in [
        (json!({"text": "from before"}), None),
        (json!({"text": "none", "repos": []}), Some(vec![])),
        (
            json!({"text": "one", "repos": ["/a"]}),
            Some(vec!["/a".into()]),
        ),
    ] {
        let content: NodeContent = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(content.repos, repos);
        assert_eq!(serde_json::to_value(&content).unwrap(), wire);
    }
}

#[test]
fn why_a_repo_is_not_linked_goes_over_the_wire() {
    let wire = json!({"chat_id": 7, "repos": [
        {"path": "/a", "there": true, "not_linked": "it has one"}, {"path": "/b", "there": true}]});
    let chat: ChatRepos = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(&chat).unwrap(), wire);
}

#[test]
fn a_record_says_since_when_it_is_quiet_and_an_older_one_is_read_without_that() {
    let agent = json!({"id": 3, "project_id": 1, "chat_id": 10, "parent_node_id": 11,
        "tool_call_id": "toolu_1", "description": "", "status": "running", "tool_call_count": 0,
        "started_at": 1000});
    let shell = json!({"id": 5, "project_id": 1, "chat_id": 10, "parent_node_id": 11,
        "tool_call_id": "toolu_1", "command": "npm run dev", "status": "running",
        "started_at": 1000});
    let old: Agent = serde_json::from_value(agent.clone()).unwrap();
    assert_eq!(old.quiet_since, None);
    let old: Shell = serde_json::from_value(shell.clone()).unwrap();
    assert_eq!(old.quiet_since, None);
    let quiet = |mut record: Value| {
        record["quiet_since"] = json!(2000);
        record
    };
    let now: Agent = serde_json::from_value(quiet(agent.clone())).unwrap();
    assert_eq!(now.quiet_since, Some(2000));
    assert_eq!(serde_json::to_value(&now).unwrap(), quiet(agent));
    let now: Shell = serde_json::from_value(quiet(shell.clone())).unwrap();
    assert_eq!(now.quiet_since, Some(2000));
    assert_eq!(serde_json::to_value(&now).unwrap(), quiet(shell));
}

#[test]
fn the_copies_of_a_folder_go_over_the_wire_and_what_is_not_known_is_left_out() {
    let wire = json!({"id": 1, "method": "copy.list", "params": {"project_id": 2}});
    let req = parse(wire.clone());
    assert_eq!(req.call, Call::CopyList { project_id: 2 });
    assert_eq!(serde_json::to_value(&req).unwrap(), wire);

    let whole = json!({
        "path": "/copy", "branch": "fix", "head": "c0ffee",
        "chats": [{"node_id": 7, "project_id": 2, "works_now": true}, {"node_id": 9, "project_id": 3}],
        "ahead": 0, "uncommitted": false,
        "files": {"count": 2, "listed": [{"path": "a.rs", "also_in": ["/p"]}, {"path": "b.rs"}]},
        "locked": true, "doing": "rebase",
    });
    let unknown = json!({"path": "/gone", "chats": [], "gone": true});
    let wire = json!({"event": "copies_updated", "project_id": 2, "read_at": 5,
        "copies": [whole, unknown]});
    let event: Event = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(&event).unwrap(), wire);
    let Event::CopiesUpdated(ProjectCopies { copies, .. }) = event else {
        panic!("{event:?}");
    };
    assert_eq!(copies[0].doing, Some(CopyDoing::Rebase));
    let nothing_known = FolderCopy {
        path: "/gone".into(),
        branch: None,
        head: None,
        chats: vec![],
        ahead: None,
        uncommitted: None,
        files: None,
        gone: true,
        locked: false,
        doing: None,
    };
    assert_eq!(copies[1], nothing_known);
    let newer: CopyDoing = serde_json::from_value(json!("bisect")).unwrap();
    assert_eq!(newer, CopyDoing::Unknown);
}

#[test]
fn the_diff_of_a_copy_and_its_merge_go_over_the_wire() {
    let (project_id, path) = (2, "/copy".to_owned());
    let of = json!({"project_id": 2, "path": "/copy"});
    let seen = json!({"project_id": 2, "path": "/copy", "head": "c0ffee"});
    let calls = [
        (
            json!({"id": 1, "method": "copy.diff", "params": of}),
            Call::CopyDiff {
                project_id,
                path: path.clone(),
            },
        ),
        (
            json!({"id": 1, "method": "copy.merge", "params": seen}),
            Call::CopyMerge {
                project_id,
                path,
                head: "c0ffee".into(),
            },
        ),
    ];
    for (wire, call) in calls {
        let req = parse(wire.clone());
        assert_eq!(req.call, call);
        assert_eq!(serde_json::to_value(&req).unwrap(), wire);
    }
    let files = json!([{"path": "a.rs", "change": "added"}]);
    let not_known = json!({"head": "c0ffee", "files": files, "count": 1, "ignored": [".env"]});
    let mut known = not_known.clone();
    known["uncommitted"] = json!(false);
    for (wire, uncommitted) in [(not_known, None), (known, Some(false))] {
        let diff: CopyDiff = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(diff.uncommitted, uncommitted);
        assert_eq!(serde_json::to_value(&diff).unwrap(), wire);
    }
    let gone = json!({"commit": "c0ffee"});
    let stays = json!({"commit": "c0ffee", "kept": "it is locked"});
    for (wire, kept) in [(gone, None), (stays, Some("it is locked".to_owned()))] {
        let merged: CopyMerged = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(merged.kept, kept);
        assert_eq!(serde_json::to_value(&merged).unwrap(), wire);
    }
}

#[test]
fn remote_control_goes_over_the_wire_and_a_newer_state_is_read_as_unknown() {
    let on = json!({"id": 1, "method": "chat.remote_control",
        "params": {"node_id": 7, "enabled": true}});
    let call = Call::ChatRemoteControl {
        node_id: 7,
        enabled: true,
    };
    assert_eq!(parse(on.clone()).call, call);
    assert_eq!(serde_json::to_value(parse(on.clone())).unwrap(), on);
    let get = json!({"id": 2, "method": "chat.get_remote_control", "params": {"node_id": 7}});
    assert_eq!(
        parse(get.clone()).call,
        Call::ChatGetRemoteControl { node_id: 7 }
    );
    assert_eq!(serde_json::to_value(parse(get.clone())).unwrap(), get);

    let connected = RemoteControl::Connected {
        url: "https://claude.ai/code/x".into(),
    };
    let lost = |for_good| RemoteControl::Lost {
        reason: "no network".into(),
        for_good,
    };
    let failed = RemoteControl::Failed {
        reason: "no answer".into(),
    };
    for (state, is_on, wire) in [
        (RemoteControl::Off, false, json!({"state": "off"})),
        (
            RemoteControl::Connecting,
            true,
            json!({"state": "connecting"}),
        ),
        (
            connected,
            true,
            json!({"state": "connected", "url": "https://claude.ai/code/x"}),
        ),
        (
            lost(false),
            true,
            json!({"state": "lost", "reason": "no network", "for_good": false}),
        ),
        (
            lost(true),
            false,
            json!({"state": "lost", "reason": "no network", "for_good": true}),
        ),
        (
            failed,
            false,
            json!({"state": "failed", "reason": "no answer"}),
        ),
    ] {
        assert_eq!(state.is_on(), is_on, "{wire}");
        let chat = json!({"node_id": 7, "remote_control": wire});
        let event = Event::ChatRemoteControlUpdated {
            chat: ChatRemoteControl {
                node_id: 7,
                remote_control: state,
            },
        };
        let wire = json!({"event": "chat_remote_control_updated", "chat": chat});
        assert_eq!(serde_json::to_value(&event).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
    }
    let newer: RemoteControl =
        serde_json::from_value(json!({"state": "paused", "since": 5})).unwrap();
    assert_eq!((newer.is_on(), newer), (false, RemoteControl::Unknown));
}
