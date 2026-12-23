use super::*;
use serde_json::json;

fn tree(line: &str) -> Vec<CliEvent> {
    parse_tree(serde_json::from_str(line).unwrap())
}

/// Without its `result` a turn never ends, and without an answer the CLI waits for ever.
#[test]
fn a_damaged_line_still_ends_the_turn_or_gets_its_answer() {
    let failed = |events: &[CliEvent]| matches!(events, [CliEvent::Result { is_error: true, text, .. }] if text == UNREADABLE_END);
    let result =
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Hi","session_id":"s"}"#;
    assert!(failed(&parse_line(&result[..60])));
    let recorded = r#"{"duration_api_ms":2762,"stop_reason":"end_turn","session_id":"s","total_"#;
    assert!(failed(&parse_line(recorded)));
    let ask = r#"{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","input":{"a":1}}}"#;
    let unread = CliEvent::UnreadControl {
        request_id: "r".into(),
    };
    assert_eq!(parse_line(&ask[..80]), [unread]);
    // The first half of a line, and the next line behind it.
    let glued = format!("{}{result}", &ask[..20]);
    assert_eq!(parse_line(&glued), parse_line(result));
    // JavaScript cut the text inside an emoji.
    let half = result.replace("Hi", r"Hi\ud83d");
    let [CliEvent::Result { text, .. }] = &parse_line(&half)[..] else {
        panic!("no result");
    };
    assert_eq!(text, "Hi\u{fffd}");
    for junk in [
        "",
        "  ",
        "Warning: x",
        "{",
        r#"{"type":"assistant","message":{"#,
    ] {
        assert_eq!(parse_line(junk), [], "{junk}");
    }
}

#[test]
fn a_result_that_does_not_say_whether_it_failed_is_read_by_its_kind() {
    for (kind, fails) in [("success", false), ("error_max_turns", true)] {
        let line = json!({ "type": "result", "subtype": kind, "is_error": "no" });
        let [CliEvent::Result { is_error, .. }] = &parse_line(&line.to_string())[..] else {
            panic!("no result");
        };
        assert_eq!(*is_error, fails, "{kind}");
    }
}

#[test]
fn result_line_api_status_is_read_only_when_a_number() {
    let status = |extra: &str| {
        let l = format!(r#"{{"type":"result","is_error":true,"result":"x"{extra}}}"#);
        match parse_line(&l).pop() {
            Some(CliEvent::Result { api_status, .. }) => api_status,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(status(r#","api_error_status":529"#), Some(529));
    assert_eq!(status(r#","api_error_status":"overloaded""#), None);
    assert_eq!(status(r#","api_error_status":null"#), None);
    assert_eq!(status(""), None);
}

#[test]
fn a_result_counts_the_denials_the_cli_made() {
    let denials = |extra: &str| {
        let l = format!(r#"{{"type":"result","is_error":false,"result":"x"{extra}}}"#);
        match parse_line(&l).pop() {
            Some(CliEvent::Result { denials, .. }) => denials,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(denials(""), 0);
    assert_eq!(denials(r#","permission_denials":[]"#), 0);
    assert_eq!(
        denials(r#","permission_denials":[{"tool_name":"Write"},{}]"#),
        2
    );
    assert_eq!(denials(r#","permission_denials":"none""#), 0);
}

#[test]
fn a_models_answer_gives_the_models_in_its_order_and_nothing_else_of_it() {
    let levels = ["low", "medium", "high", "max"];
    let answer = json!({
        "account": {"email": "someone@example.com", "organization": "Example Org"},
        "models": [
            {"value": "default", "displayName": "Default (recommended)", "supportsEffort": true,
             "supportedEffortLevels": levels},
            {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6", "displayName": "Sonnet 5.6",
             "supportsEffort": true, "supportedEffortLevels": levels},
            {"value": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5", "overflow": true},
            {"value": "opus", "supportsEffort": false, "supportedEffortLevels": levels},
            {"displayName": "No id"}, "junk",
        ],
    });
    let model = |id: &str, name: &str, efforts: &[&str]| Model {
        id: id.into(),
        name: name.into(),
        efforts: efforts.iter().map(|e| (*e).into()).collect(),
    };
    let list = ModelList {
        offered: vec![
            model("sonnet", "Sonnet 5.6", &levels),
            model("opus", "opus", &[]),
        ],
        older: vec![model("claude-haiku-4-5-20251001", "Haiku 4.5", &[])],
    };
    assert_eq!(models_answer(&answer), Some(list));
    for other in [
        json!(null),
        json!({"models": "none"}),
        json!({"models": []}),
        json!({"models": [{"value": "default"}, {"value": "x", "overflow": true}]}),
    ] {
        assert_eq!(models_answer(&other), None, "{other}");
    }
}

#[test]
fn a_usage_answer_gives_the_windows_that_read_and_never_a_guess() {
    let answer = json!({"rate_limits_available": true, "subscription_type": "max",
    "rate_limits": {
        "five_hour": {"utilization": 34, "utilization_precise": 34.2,
            "resets_at": "2026-12-22T15:20:00.5+00:00"},
        "seven_day": {"utilization": 0, "resets_at": null},
        "seven_day_opus": null,
        "extra_usage": {"is_enabled": false, "utilization": 0},
        "renamed": {"used": 12, "resets_at": null},
        "other_time": {"utilization": 5, "resets_at": "tomorrow"},
    }});
    let read: Vec<_> = (usage_answer(&answer).into_iter())
        .map(|w| (w.id, w.used, w.resets_at))
        .collect();
    assert_eq!(
        read,
        [
            ("five_hour".into(), 0.34, Some(1_797_952_800_500)),
            ("seven_day".into(), 0.0, None),
        ]
    );
    for other in [
        json!(null),
        json!({}),
        json!({"rate_limits_available": false, "rate_limits": null}),
        json!({"rate_limits": [1]}),
        json!({"rate_limits": {"five_hour": 12}}),
    ] {
        assert_eq!(usage_answer(&other), [], "{other}");
    }
}

#[test]
fn control_response_parses_success_and_error() {
    let ok = parse_line(
        r#"{"type":"control_response","response":{"request_id":"r1","subtype":"success","response":{"totalTokens":5}}}"#,
    );
    assert_eq!(
        ok,
        vec![CliEvent::ControlResponse {
            request_id: "r1".into(),
            response: Some(json!({"totalTokens": 5}))
        }]
    );
    let bad = parse_line(
        r#"{"type":"control_response","response":{"request_id":"r2","subtype":"error","error":"nope"}}"#,
    );
    assert_eq!(
        bad,
        vec![CliEvent::ControlResponse {
            request_id: "r2".into(),
            response: None
        }]
    );
}

/// The lines of a `/compact` and of one the CLI made by itself (recorded, CLI 2.1.356).
#[test]
fn a_compaction_says_that_it_runs_and_what_came_of_it() {
    let status = |rest: &str| {
        let line = format!(r#"{{"type":"system","subtype":"status","session_id":"s",{rest}}}"#);
        parse_line(&line)
    };
    let told = |now| vec![CliEvent::Compacting(now)];
    assert_eq!(
        status(r#""status":"compacting","compact_output_chars":0"#),
        told(Compacting::Began)
    );
    let unsized_done = Compacting::Done {
        before: None,
        after: None,
    };
    assert_eq!(
        status(r#""status":null,"compact_result":"success""#),
        told(unsized_done)
    );
    assert_eq!(
        status(r#""status":null,"compact_result":"failed","compact_error":"too_few_groups""#),
        told(Compacting::Failed)
    );
    assert_eq!(status(r#""status":null,"compact_result":"brand_new""#), []);
    assert_eq!(status(r#""status":null,"compact_result":7"#), []);
    let boundary = r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","pre_tokens":67590,"post_tokens":17679,"duration_ms":13397}}"#;
    assert_eq!(
        parse_line(boundary),
        told(Compacting::Done {
            before: Some(67_590),
            after: Some(17_679),
        })
    );
    // Without its sizes it happened all the same.
    assert_eq!(
        parse_line(r#"{"type":"system","subtype":"compact_boundary"}"#),
        told(unsized_done)
    );
}

#[test]
fn what_a_call_read_and_wrote_fills_the_window() {
    let filled = |line: &str| {
        let mut said = parse_line(line).into_iter();
        said.find_map(|e| match e {
            CliEvent::Filled(n) => Some(n),
            _ => None,
        })
    };
    let usage = r#"{"input_tokens":2,"cache_read_input_tokens":21055,"cache_creation_input_tokens":3197,"output_tokens":306}"#;
    let delta = |usage: &str| {
        filled(&format!(
            r#"{{"type":"stream_event","event":{{"type":"message_delta","usage":{usage}}}}}"#
        ))
    };
    assert_eq!(delta(usage), Some(24_560));
    let whole = |usage: &str, parent: &str| {
        filled(&format!(
            r#"{{"type":"assistant","parent_tool_use_id":{parent},"message":{{"content":[],"usage":{usage}}}}}"#
        ))
    };
    assert_eq!(whole(usage, "null"), Some(24_560));
    assert_eq!(whole(usage, r#""t1""#), None, "an agent has its own window");
    let zeros = r#"{"input_tokens":0,"output_tokens":0}"#;
    assert_eq!(whole(zeros, "null"), None, "the CLI wrote that line");
    assert_eq!(delta(r#"{"output_tokens":306}"#), None);
    assert_eq!(delta("null"), None);
}

#[test]
fn junk_and_unknown_lines_are_ignored() {
    assert_eq!(parse_line("not json"), vec![]);
    assert_eq!(parse_line(r#"{"type":"brand_new","x":1}"#), vec![]);
    assert_eq!(parse_line(r#"{"type":"system","subtype":"hook"}"#), vec![]);
    let other =
        parse_line(r#"{"type":"control_request","request_id":"r","request":{"subtype":"mcp"}}"#);
    assert_eq!(
        other,
        vec![CliEvent::OtherControl {
            request_id: "r".into()
        }]
    );
}

/// The shape of an Edit's `tool_use_result` (CLI 2.1.339; the recorded fixtures hold only the
/// empty patch of a new file).
#[test]
fn an_edits_structured_patch_rides_its_tool_result() {
    let file = |patch: Value| {
        let v = json!({"type":"user","parent_tool_use_id":null,
            "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t","content":"ok"}]},
            "tool_use_result":{"filePath":"a.rs","structuredPatch":patch}});
        match parse_line(&v.to_string()).pop() {
            Some(CliEvent::ToolResult { files, .. }) => {
                assert_eq!(files.len(), 1);
                assert_eq!(files[0].path, "a.rs");
                files[0].clone()
            }
            other => panic!("{other:?}"),
        }
    };
    let line = |patch: Value| file(patch).hunks;
    let hunk =
        json!({"oldStart":41,"oldLines":2,"newStart":43,"newLines":2,"lines":[" a","-b","+c"]});
    assert_eq!(
        line(json!([hunk])),
        vec![PatchHunk {
            old_start: 41,
            new_start: 43,
            lines: vec![" a".into(), "-b".into(), "+c".into()],
        }]
    );
    assert!(line(json!([])).is_empty());
    assert_eq!(file(json!([])).change, FileChange::Edited);
    assert!(
        line(json!([{"oldStart":1}])).is_empty(),
        "a shape we do not know"
    );
    let huge = json!([{"oldStart":1,"newStart":1,"lines":["+".repeat(MAX_PATCH_BYTES + 1)]}]);
    assert!(line(huge).is_empty());
}

/// The recorded shapes of `--thinking-display summarized` (CLI 2.1.354): the words come as
/// deltas, then whole; without the flag both are empty and say nothing.
#[test]
fn thinking_is_read_from_deltas_and_whole_blocks_and_never_empty() {
    let delta = |t: &str, parent: Value| {
        json!({"type":"stream_event","parent_tool_use_id":parent,"event":{
            "type":"content_block_delta","index":0,
            "delta":{"type":"thinking_delta","thinking":t}}})
        .to_string()
    };
    let words = vec![CliEvent::ThinkingDelta("Let me".into())];
    let line = delta("Let me", Value::Null);
    assert_eq!(parse_line(&line), words);
    assert_eq!(tree(&line), words, "the slow path reads it the same");
    assert_eq!(parse_line(&delta("", Value::Null)), vec![]);
    assert_eq!(tree(&delta("", Value::Null)), vec![]);
    assert_eq!(
        parse_line(&delta("hidden", json!("t1"))),
        vec![],
        "an agent's"
    );
    let start = json!({"type":"stream_event","parent_tool_use_id":null,"event":{
        "type":"content_block_start","index":0,
        "content_block":{"type":"thinking","thinking":"","signature":""}}});
    assert_eq!(
        parse_line(&start.to_string()),
        vec![CliEvent::ThinkingStart]
    );
    let whole = |t: &str| {
        let v = json!({"type":"assistant","parent_tool_use_id":null,"message":{
            "content":[{"type":"thinking","thinking":t,"signature":"x"}]}});
        parse_line(&v.to_string())
    };
    assert_eq!(
        whole("Let me see."),
        vec![CliEvent::AssistantThinking("Let me see.".into())]
    );
    assert_eq!(whole(""), vec![]);
}

#[test]
fn tool_result_blocks_are_flattened_and_truncated() {
    let v = json!([{"type":"text","text":"a"},{"type":"image"}]);
    assert_eq!(tool_result_text(&v), "a\n[image]");
    let long = tool_result_text(&json!("é".repeat(5000)));
    assert!(long.len() <= MAX_OUTPUT_BYTES && long.ends_with("[truncated by clerse]"));
    // The cut text, marker included, stays within the limit (a linked View item
    // over 256 KiB must not fail every send's attachment check).
    let max = crate::features::attachments::MAX_TEXT_BYTES as usize;
    for s in ["a".repeat(max + 1), "é".repeat(max)] {
        let cut = truncate(s, max);
        assert!(cut.len() <= max && cut.ends_with("[truncated by clerse]"));
    }
}

#[test]
fn a_commands_output_keeps_its_start_and_its_end() {
    for pad in 0..4 {
        let text = format!("{}START {} END", "a".repeat(pad), "🦀".repeat(2000));
        let kept = kept_output(text.clone(), true);
        assert!(kept.len() <= MAX_OUTPUT_BYTES, "{}", kept.len());
        assert!(kept.len() > MAX_OUTPUT_BYTES - 16, "{}", kept.len());
        assert!(kept.contains("START") && kept.ends_with(" END"));
        assert_eq!(kept.matches("🦀\n[truncated by clerse]\n🦀").count(), 1);
        assert!(kept_output(text, false).ends_with("🦀\n[truncated by clerse]"));
    }
    let whole = "é".repeat(MAX_OUTPUT_BYTES / 2);
    assert_eq!(kept_output(whole.clone(), true), whole);
}

#[test]
fn a_subagents_words_and_results_stay_its_own() {
    let sub =
        |t: &str, body: &str| format!(r#"{{"type":"{t}","parent_tool_use_id":"toolu_1",{body}}}"#);
    let text_line = sub(
        "assistant",
        r#""message":{"content":[{"type":"text","text":"inner"}]}"#,
    );
    let delta_line = sub(
        "stream_event",
        r#""event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"inner"}}"#,
    );
    let say = |said| CliEvent::SubagentSaid {
        call: "toolu_1".into(),
        said,
    };
    let inner = [Said::TextStart, Said::Text("inner".into()), Said::BlockEnd];
    assert_eq!(parse_line(&text_line), inner.map(say), "{text_line}");
    assert_eq!(parse_line(&delta_line), vec![], "{delta_line}");
    let api_error = text_line.replace(r#""message""#, r#""is_api_error_message":true,"message""#);
    assert_eq!(parse_line(&api_error), vec![]);
    let thought = r#""message":{"content":[{"type":"thinking","thinking":"hm"},{"type":"thinking","thinking":""}]}"#;
    assert_eq!(
        parse_line(&sub("assistant", thought)),
        [Said::Thinking("hm".into()), Said::BlockEnd].map(say)
    );
    let task = r#""message":{"content":[{"type":"text","text":"what is 12*13?"}]}"#;
    assert_eq!(
        parse_line(&sub("user", task)),
        [say(Said::Prompt("what is 12*13?".into()))]
    );

    // Subagent tool_result produces a scoped SubagentToolResult, never a top-level ToolResult.
    let res_line = sub(
        "user",
        r#""message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"x"}]}"#,
    );
    assert_eq!(
        parse_line(&res_line),
        vec![CliEvent::SubagentToolResult(SubagentToolResultLine {
            parent_tool_use_id: "toolu_1".into(),
            tool_use_id: "t".into(),
            content: "x".into(),
            is_error: false,
            stopped: None,
            files: vec![],
        })]
    );

    // The same assistant text line with a null parent is the main agent's and is kept.
    let main = text_line.replace(r#""toolu_1""#, "null");
    assert_eq!(
        parse_line(&main),
        vec![CliEvent::AssistantText("inner".into())]
    );
}

#[test]
fn subagent_lifecycle_and_tool_use_lines_parse_defensively() {
    let started = r#"{"type":"system","subtype":"task_started","task_id":"a9c","tool_use_id":"toolu_1","description":"Read files","subagent_type":"general-purpose","task_type":"local_agent","unknown":1}"#;
    assert_eq!(
        parse_line(started),
        vec![CliEvent::TaskStarted(TaskStartedLine {
            task_id: Some("a9c".into()),
            tool_use_id: Some("toolu_1".into()),
            description: Some("Read files".into()),
            subagent_type: Some("general-purpose".into()),
            task_type: Some("local_agent".into()),
            background: false,
        })]
    );

    let progress = r#"{"type":"system","subtype":"task_progress","task_id":"a9c","tool_use_id":"toolu_1","description":"Reading a.txt","subagent_type":"general-purpose","usage":{"tool_uses":3,"total_tokens":100},"last_tool_name":"Read"}"#;
    assert_eq!(
        parse_line(progress),
        vec![CliEvent::TaskProgress(TaskProgressLine {
            task_id: Some("a9c".into()),
            tool_use_id: Some("toolu_1".into()),
            description: Some("Reading a.txt".into()),
            subagent_type: Some("general-purpose".into()),
            tool_uses: Some(3),
        })]
    );

    let sub_tool = r#"{"type":"assistant","parent_tool_use_id":"toolu_1","agent_id":"a9c","subagent_type":"general-purpose","task_description":"Read files","message":{"model":"claude-haiku-5-5","content":[{"type":"tool_use","id":"toolu_sub","name":"Read","input":{"file_path":"/p/a.txt"}}]}}"#;
    assert_eq!(
        parse_line(sub_tool),
        vec![CliEvent::SubagentToolUse(Box::new(SubagentToolUseLine {
            parent_tool_use_id: "toolu_1".into(),
            tool_use_id: "toolu_sub".into(),
            name: "Read".into(),
            kind: ToolKind::Read,
            input: json!({"file_path": "/p/a.txt"}),
            model: Some("claude-haiku-5-5".into()),
            agent_id: Some("a9c".into()),
            subagent_type: Some("general-purpose".into()),
            task_description: Some("Read files".into()),
        }))]
    );

    let updated = r#"{"type":"system","subtype":"task_updated","task_id":"a9c","patch":{"status":"completed","end_time":1796725333966}}"#;
    assert_eq!(
        parse_line(updated),
        vec![CliEvent::TaskUpdated {
            task_id: "a9c".into(),
            status: Some("completed".into()),
            end_time: Some(1_796_725_333_966),
            background: false,
        }]
    );

    let notif = r#"{"type":"system","subtype":"task_notification","task_id":"a9c","tool_use_id":"toolu_1","status":"completed","usage":{"tool_uses":6}}"#;
    assert_eq!(
        parse_line(notif),
        vec![
            CliEvent::TaskNotification(TaskNotificationLine {
                task_id: Some("a9c".into()),
                tool_use_id: Some("toolu_1".into()),
                status: Some("completed".into()),
                tool_uses: Some(6),
            }),
            CliEvent::TaskEnded {
                task: "a9c".into(),
                run: None,
                status: ShellStatus::Done,
                exit_code: None,
                output: None,
            },
        ]
    );

    let res = r#"{"type":"user","parent_tool_use_id":null,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"done"}]},"tool_use_result":{"status":"completed","agentId":"a9c","agentType":"general-purpose","resolvedModel":"claude-haiku-5-5","totalToolUseCount":6}}"#;
    assert_eq!(
        parse_line(res),
        vec![
            CliEvent::ToolResult {
                tool_use_id: "toolu_1".into(),
                content: "done".into(),
                is_error: false,
                stopped: None,
                files: vec![],
            },
            CliEvent::SubagentResult(SubagentResultLine {
                tool_use_id: "toolu_1".into(),
                agent_id: Some("a9c".into()),
                agent_type: Some("general-purpose".into()),
                status: Some("completed".into()),
                resolved_model: Some("claude-haiku-5-5".into()),
                total_tool_use_count: Some(6),
            }),
        ]
    );

    // Missing ids or unknown subtypes are ignored, never fatal.
    assert_eq!(
        parse_line(r#"{"type":"system","subtype":"task_started"}"#),
        vec![]
    );
    assert_eq!(
        parse_line(r#"{"type":"system","subtype":"task_updated"}"#),
        vec![]
    );
    assert_eq!(
        parse_line(r#"{"type":"system","subtype":"task_future","x":1}"#),
        vec![]
    );
}

#[test]
fn can_use_tool_says_if_it_needs_the_user_and_which_agent_asks() {
    let l = |flag: &str| {
        format!(
            r#"{{"type":"control_request","request_id":"r","request":{{"subtype":"can_use_tool","tool_name":"X","input":{{}}{flag}}}}}"#
        )
    };
    let flag = |l: String| match parse_line(&l).pop() {
        Some(CliEvent::CanUseTool(a)) => a.requires_user_interaction,
        other => panic!("{other:?}"),
    };
    assert!(flag(l(r#","requires_user_interaction":true"#)));
    assert!(!flag(l("")));
    let agent = |l: String| match parse_line(&l).pop() {
        Some(CliEvent::CanUseTool(a)) => a.agent_id,
        other => panic!("{other:?}"),
    };
    assert_eq!(agent(l(r#","agent_id":"a9c""#)).as_deref(), Some("a9c"));
    assert_eq!(agent(l("")), None);
    // What a newer CLI says beside that is kept by its name.
    let unknown = |l: String| match parse_line(&l).pop() {
        Some(CliEvent::CanUseTool(a)) => a.unknown,
        other => panic!("{other:?}"),
    };
    let more = r#","blocked_path":"/etc/x","permission_suggestions":[],"later":null,
            "decision_reason_type":"subcommandResults","auto_mode_offered":true"#
        .replace('\n', "");
    assert_eq!(
        unknown(l(&more)),
        [("blocked_path".to_owned(), "/etc/x".into())]
    );
    for recorded in ["ask", "deny"] {
        let path = format!(
            "{}/../../dev/fixtures/claude/{recorded}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).unwrap();
        let asks = text.lines().filter(|l| l.contains(r#""can_use_tool""#));
        let asks: Vec<_> = asks.map(|l| unknown(l.to_owned())).collect();
        assert_eq!(asks, [vec![]], "{recorded}");
    }
}

/// Recorded: the type `rule` with `projectSettings`, and `subcommandResults` (CLI 2.1.356).
#[test]
fn an_ask_rule_is_read_wherever_the_cli_says_that_one_asks() {
    let read = |why: &Value| {
        let mut line = json!({"type": "control_request", "request_id": "r", "request":
            {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"}}});
        let request = line["request"].as_object_mut().unwrap();
        request.extend(why.as_object().unwrap().clone());
        match parse_line(&line.to_string()).pop() {
            Some(CliEvent::CanUseTool(a)) => {
                assert_eq!(a.unknown, [], "{why}");
                a.ask_rule
            }
            other => panic!("{other:?}"),
        }
    };
    for (word, source) in [
        ("projectSettings", RuleSource::Project),
        ("localSettings", RuleSource::Local),
        ("userSettings", RuleSource::User),
        ("policySettings", RuleSource::Managed),
        ("mcpServerPolicy", RuleSource::Other),
    ] {
        for rule in [
            json!({"decision_reason_type": "rule", "decision_reason_rule_source": word,
                "server_policy_ask_only": false}),
            json!({"decision_reason_type": "subcommandResults", "ask_rule_source": word}),
            json!({"decision_reason_type": "other", "ask_rule_source": word}),
        ] {
            assert_eq!(read(&rule), Some(source), "{rule}");
        }
    }
    for unsaid in [
        json!({"decision_reason_type": "rule"}),
        json!({"decision_reason_type": "other", "matched_ask_rule": true}),
        json!({"matched_ask_rule": "Bash(python3 *)"}),
    ] {
        assert_eq!(read(&unsaid), Some(RuleSource::Other), "{unsaid}");
    }
    let parts = json!({"decision_reason_type": "subcommandResults"});
    assert_eq!(read(&parts), Some(RuleSource::Unnamed));
    for none in [
        json!({}),
        json!({"matched_ask_rule": false}),
        json!({"decision_reason_type": "asyncAgent"}),
        json!({"decision_reason_type": "other"}),
        json!({"decision_reason_type": "someday"}),
    ] {
        assert_eq!(read(&none), None, "{none}");
    }
}

#[test]
fn rate_limit_event_reads_unified_windows_and_ignores_unknown_or_bad_entries() {
    let line = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"five_hour","status":"allowed_warning","resetsAt":1800000000,"isUsingOverage":false,"overageStatus":"rejected","overageDisabledReason":"redacted","future":42,"unifiedWindows":{"five_hour":{"resetsAt":1800000000,"status":"allowed_warning","surpassedThreshold":0.9,"utilization":0.95},"seven_day":{"resetsAt":1800604800,"status":"allowed","utilization":0.5},"broken":{"resetsAt":"nope","utilization":0.2}}}}"#;
    assert_eq!(
        parse_line(line),
        vec![CliEvent::RateLimit(vec![
            UsageWindow {
                id: "five_hour".into(),
                label: "Current session".into(),
                group: None,
                used: 0.95,
                resets_at: Some(1_800_000_000_000),
            },
            UsageWindow {
                id: "seven_day".into(),
                label: "This week".into(),
                group: None,
                used: 0.5,
                resets_at: Some(1_800_604_800_000),
            },
        ])]
    );
    // Fallback when unifiedWindows is absent, and never fatal on empty/missing info.
    let top = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"five_hour","resetsAt":1800000000,"status":"allowed","utilization":0.4}}"#;
    assert_eq!(
        parse_line(top),
        vec![CliEvent::RateLimit(vec![UsageWindow {
            id: "five_hour".into(),
            label: "Current session".into(),
            group: None,
            used: 0.4,
            resets_at: Some(1_800_000_000_000),
        }])]
    );
    assert_eq!(parse_line(r#"{"type":"rate_limit_event"}"#), vec![]);
    assert_eq!(
        parse_line(r#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{}}}"#),
        vec![]
    );
}

#[test]
fn init_keeps_slash_commands_skills_and_terminal_commands_defensively() {
    let line = r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-haiku-5-5","tools":["Read"],"slash_commands":["compact","verify",42,null],"skills":["verify"],"terminal_slash_commands":["doctor"],"unknown_future":true}"#;
    assert_eq!(
        parse_line(line),
        vec![CliEvent::Init {
            session_id: "s1".into(),
            model: Some("claude-haiku-5-5".into()),
            tools: vec!["Read".into()],
            slash_commands: vec!["compact".into(), "verify".into()],
            skills: vec!["verify".into()],
            terminal_slash_commands: vec!["doctor".into()],
        }]
    );
    // Missing or wrong-typed command arrays default to empty, never fatal.
    let minimal = r#"{"type":"system","subtype":"init","session_id":"s2","slash_commands":"bad"}"#;
    assert_eq!(
        parse_line(minimal),
        vec![CliEvent::Init {
            session_id: "s2".into(),
            model: None,
            tools: vec![],
            slash_commands: vec![],
            skills: vec![],
            terminal_slash_commands: vec![],
        }]
    );
}

#[test]
fn commands_changed_prefers_menu_description_and_ignores_bad_entries() {
    let line = r#"{"type":"system","subtype":"commands_changed","commands":[{"name":"compact","description":"Free up context\nsecond line","argumentHint":"<instructions>"},{"name":"/verify","description":"Very long prompt trigger","menuDescription":"Try your change","argumentHint":""},{"name":""},{"not_a_name":1}]}"#;
    assert_eq!(
        parse_line(line),
        vec![CliEvent::CommandsChanged(vec![
            CommandMeta {
                name: "compact".into(),
                description: Some("Free up context".into()),
                argument_hint: Some("<instructions>".into()),
            },
            CommandMeta {
                name: "verify".into(),
                description: Some("Try your change".into()),
                argument_hint: None,
            },
        ])]
    );
    assert_eq!(
        parse_line(r#"{"type":"system","subtype":"commands_changed","commands":[]}"#),
        vec![]
    );
    assert_eq!(
        parse_line(r#"{"type":"system","subtype":"commands_changed"}"#),
        vec![]
    );
}

#[test]
fn assistant_and_result_extract_actual_reply_model_and_ignore_synthetic() {
    let start = r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-sonnet-5-5"}}}"#;
    assert_eq!(
        parse_line(start),
        vec![CliEvent::AssistantModel("claude-sonnet-5-5".into())]
    );

    let asst = r#"{"type":"assistant","message":{"model":"claude-sonnet-5-5","content":[{"type":"text","text":"OK"}]},"uuid":"u1"}"#;
    assert_eq!(
        parse_line(asst),
        vec![
            CliEvent::AssistantModel("claude-sonnet-5-5".into()),
            CliEvent::AssistantText("OK".into()),
            CliEvent::MessageUuid("u1".into()),
        ]
    );

    // Local commands (`/model`) emit `<synthetic>` — must NOT override the real init model.
    let synth = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"Current model"}]}}"#;
    assert_eq!(
        parse_line(synth),
        vec![CliEvent::AssistantText("Current model".into())]
    );

    let res = r#"{"type":"result","is_error":false,"result":"OK","modelUsage":{"claude-haiku-5-5":{"outputTokens":10,"costUSD":0.001},"claude-sonnet-5-5":{"canonicalModel":"claude-sonnet-5-5","outputTokens":40,"costUSD":0.05}}}"#;
    match parse_line(res).pop() {
        Some(CliEvent::Result { model, .. }) => {
            assert_eq!(model.as_deref(), Some("claude-sonnet-5-5"));
        }
        other => panic!("expected Result, got {other:?}"),
    }
}
