use super::*;

fn me() -> Personal {
    Personal::new(
        Some("/home/alice".into()),
        Some("alice".into()),
        Some("devbox-7".into()),
    )
}

fn line(v: Value) -> String {
    format!("{v}\n")
}

fn init(extra: Value) -> Value {
    let mut v = json!({"type": "system", "subtype": "init", "session_id": "s"});
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    v
}

fn sanitized(v: Value, project: Option<&str>) -> Value {
    let out = sanitize(&line(v), &me(), project.map(Path::new));
    serde_json::from_str(out.trim_end()).unwrap()
}

#[test]
fn the_builtin_lists_hold_plain_names() {
    let lists = builtin_lists();
    assert!(!lists.is_empty());
    for l in &lists {
        assert!(l.commands.contains("clear") && l.agents.contains("Explore"));
        for n in l.commands.iter().chain(&l.agents) {
            assert!(!n.contains(':') && !is_mcp(n) && !n.contains(' '), "{n}");
        }
    }
}

#[test]
fn a_version_without_a_list_is_judged_by_the_newest() {
    let newest = BUILTIN_LISTS.last().unwrap().0;
    assert_eq!(builtin_list(Some("2.1.339")).version, "2.1.339");
    assert_eq!(builtin_list(Some("0.0.1")).version, newest);
    assert_eq!(builtin_list(None).version, newest);
}

#[test]
fn paths_point_at_the_placeholders() {
    let v = json!({
        "cwd": "/tmp/clerse-real-Ab12Cd/proj",
        "memory": "/home/alice/.claude/projects/-tmp-clerse-real-Ab12Cd-proj/memory/",
        "other": "see /home/bob/x and /home/user/y",
    });
    assert_eq!(
        sanitized(v, Some("/tmp/clerse-real-Ab12Cd/proj")),
        json!({
            "cwd": "/tmp/clerse-fixture-proj",
            "memory": "/home/user/.claude/projects/-tmp-clerse-fixture-proj/memory/",
            "other": "see /home/user/x and /home/user/y",
        })
    );
}

#[test]
fn a_path_cut_after_home_is_sanitized() {
    let v = json!({"delta": {"type": "input_json_delta", "partial_json": "/alice/Dev"}});
    let clean = json!({"delta": {"type": "input_json_delta", "partial_json": "/user/Dev"}});
    assert_eq!(sanitized(v, None), clean);
}

#[test]
fn keys_are_sanitized_too() {
    let v = json!({"/home/alice/a": 1});
    assert_eq!(sanitized(v, None), json!({"/home/user/a": 1}));
}

#[test]
fn a_home_dir_outside_home_is_replaced_literally() {
    let me = Personal::new(Some("/var/home/al".into()), None, None);
    let out = sanitize(&line(json!({"p": "/var/home/al/x"})), &me, None);
    assert_eq!(out, line(json!({"p": "/home/user/x"})));
}

#[test]
fn init_keeps_only_the_builtin_names() {
    let v = init(json!({
        "tools": ["Read", "mcp__claude_ai_Gmail__search", "Task"],
        "mcp_servers": [{"name": "claude-mem", "status": "connected"}],
        "slash_commands": ["clear", "caveman:caveman", "my-skill", "compact", "mcp__x__prompt"],
        "terminal_slash_commands": ["doctor", "plug:thing"],
        "skills": ["dataviz", "my-skill", "figma:figma-use"],
        "agents": ["Explore", "caveman:cavecrew-builder", {"name": "my-agent"}],
        "plugins": [
            {"name": "cc-plugin-privacy", "path": "builtin"},
            {"name": "caveman", "path": "/home/alice/.claude/plugins/caveman"},
        ],
    }));
    assert_eq!(
        sanitized(v, None),
        init(json!({
            "tools": ["Read", "Task"],
            "mcp_servers": [],
            "slash_commands": ["clear", "compact"],
            "terminal_slash_commands": ["doctor"],
            "skills": ["dataviz"],
            "agents": ["Explore"],
            "plugins": [{"name": "cc-plugin-privacy", "path": "builtin"}],
        }))
    );
}

#[test]
fn commands_changed_keeps_builtin_entries_the_list_names() {
    // Recorded on 2.1.339: synced claude.ai skills (`docs`) have no `:` and no `builtin`.
    let v = json!({"type": "system", "subtype": "commands_changed", "commands": [
        {"name": "clear", "aliases": ["reset", "new"], "builtin": true},
        {"name": "not-in-any-list", "builtin": true},
        {"name": "p:x", "aliases": ["x"]},
        {"name": "docs", "aliases": ["anthropic-skills:docs"]},
        {"name": "mcp__claude_ai_GitHub__fix"},
    ]});
    assert_eq!(
        sanitized(v, None)["commands"],
        json!([{"name": "clear", "aliases": ["reset", "new"], "builtin": true}])
    );
}

#[test]
fn config_rules_touch_only_system_and_control_response_lines() {
    let v = json!({"type": "assistant", "skills": ["my-skill"], "agents": ["x"]});
    assert_eq!(sanitized(v.clone(), None), v);
    let v = json!({"type": "tool_use", "input": {"commands": ["ls", "pwd"]}});
    assert_eq!(sanitized(v.clone(), None), v);
}

#[test]
fn the_context_answer_keeps_only_the_clis_and_the_projects_entries() {
    let v = json!({"type": "control_response", "response": {"response": {
        "mcpTools": [{"name": "mcp__x__y", "serverName": "x", "tokens": 5}],
        "mcpInstructions": [{"serverName": "x"}],
        "agents": [{"agentType": "caveman:cavecrew", "tokens": 1}, {"agentType": "Explore"}],
        "skills": {"skillFrontmatter": [
            {"name": "mine", "source": "plugin"}, {"name": "dataviz", "source": "built-in"}]},
        "memoryFiles": [
            {"path": "/home/alice/.claude/CLAUDE.md", "tokens": 9, "type": "User"},
            {"path": "/tmp/clerse-real-x/proj/CLAUDE.md", "tokens": 4, "type": "Project"},
            {"path": "/tmp/clerse-real-x/proj/CLAUDE.local.md", "tokens": 2, "type": "Local"},
        ],
        "tools": ["Read", "mcp__a__b"],
    }}});
    assert_eq!(
        sanitized(v, None)["response"]["response"],
        json!({
            "mcpTools": [],
            "mcpInstructions": [],
            "agents": [{"agentType": "Explore"}],
            "skills": {"skillFrontmatter": [{"name": "dataviz", "source": "built-in"}]},
            "memoryFiles": [
                {"path": "/tmp/clerse-real-x/proj/CLAUDE.md", "tokens": 4, "type": "Project"},
            ],
            "tools": ["Read"],
        })
    );
}

#[test]
fn context_sizes_carry_only_what_is_kept() {
    // Recorded shape (tasks_chat.ndjson's context answer), smaller.
    let cat = |id: &str, name: &str, tokens: i64| json!({"id": id, "name": name, "tokens": tokens});
    let sq = |name: &str, tokens: i64| json!({"categoryName": name, "tokens": tokens});
    let v = json!({"type": "control_response", "response": {"response": {
        "categories": [
            cat("mcp_instructions", "MCP server instructions", 1992),
            cat("mcp_tools_deferred", "MCP tools (deferred)", 56868),
            cat("custom_agents", "Custom agents", 302),
            cat("memory_files", "Memory files", 322),
            cat("skills", "Skills", 9939),
            cat("messages", "Messages", 20131),
        ],
        "gridRows": [[sq("MCP server instructions", 1992), sq("Skills", 9939)],
            [sq("Messages", 20131)]],
        "skills": {"includedSkills": 81, "totalSkills": 81, "tokens": 9939, "skillFrontmatter": [
            {"name": "dataviz", "source": "built-in", "tokens": 482},
            {"name": "mine", "source": "plugin", "tokens": 100}]},
        "agents": [{"agentType": "caveman:x", "source": "plugin", "tokens": 109}],
        "memoryFiles": [{"path": "/home/alice/.claude/CLAUDE.md", "tokens": 3, "type": "User"},
            {"path": "/tmp/clerse-fixture-proj/CLAUDE.md", "tokens": 4, "type": "Project"}],
        "messageBreakdown": {"attachmentsByType": [
            {"name": "mcp_instructions_delta", "tokens": 1596},
            {"name": "hook_success", "tokens": 2601},
            {"name": "skill_listing", "tokens": 8467}]},
        "totalTokens": 37240,
    }}});
    let out = sanitized(v, None);
    let r = &out["response"]["response"];
    let tokens: Vec<i64> = r["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["tokens"].as_i64().unwrap())
        .collect();
    assert_eq!(tokens, [0, 0, 0, 4, 482, 20131]);
    assert_eq!(
        r["gridRows"],
        json!([
            [sq("MCP server instructions", 0), sq("Skills", 482)],
            [sq("Messages", 20131)]
        ])
    );
    assert_eq!(
        (
            &r["skills"]["includedSkills"],
            &r["skills"]["totalSkills"],
            &r["skills"]["tokens"]
        ),
        (&json!(1), &json!(1), &json!(482))
    );
    let att: Vec<i64> = r["messageBreakdown"]["attachmentsByType"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["tokens"].as_i64().unwrap())
        .collect();
    assert_eq!(att, [0, 0, 8467]);
    assert_eq!(r["totalTokens"], 37240, "aggregates are left alone");
}

#[test]
fn a_context_answer_with_nothing_dropped_is_unchanged() {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/fixtures/claude/context_usage.json"),
    )
    .unwrap();
    assert_eq!(sanitize(&text, &me(), None), text);
}

#[test]
fn total_deferred_tools_is_zeroed() {
    let v = json!({"type": "user", "tool_use_result": {"matches": ["TaskCreate"],
        "query": "select:TaskCreate", "total_deferred_tools": 157}});
    assert_eq!(
        sanitized(v, None)["tool_use_result"]["total_deferred_tools"],
        0
    );
}

#[test]
fn rate_limit_events_keep_their_shape_with_placeholder_values() {
    // Recorded in aside_deny.ndjson (values changed).
    let v = json!({"type": "rate_limit_event", "rate_limit_info": {
        "status": "allowed_warning", "resetsAt": 1796041800, "rateLimitType": "five_hour",
        "utilization": 0.92, "overageStatus": "allowed", "overageDisabledReason": "out_of_credits",
        "isUsingOverage": true, "surpassedThreshold": 0.8, "overageEnabled": true,
        "unifiedWindows": {
            "five_hour": {"utilization": 0.92, "resetsAt": 1796041800,
                "status": "allowed_warning", "surpassedThreshold": 0.8},
            "seven_day": {"utilization": 0.17, "resetsAt": 1796612400, "status": "allowed"}}},
        "uuid": "90dcef7d-577c-4939-81a6-8ed10bc668dc", "session_id": "s"});
    assert_eq!(
        sanitized(v, None),
        json!({"type": "rate_limit_event", "rate_limit_info": {
            "status": "allowed_warning", "resetsAt": 1_800_000_000, "rateLimitType": "five_hour",
            "utilization": 0.95, "overageStatus": "rejected", "overageDisabledReason": "redacted",
            "isUsingOverage": false, "surpassedThreshold": 0.9, "overageEnabled": false,
            "unifiedWindows": {
                "five_hour": {"utilization": 0.95, "resetsAt": 1_800_000_000,
                    "status": "allowed_warning", "surpassedThreshold": 0.9},
                "seven_day": {"utilization": 0.5, "resetsAt": 1_800_604_800, "status": "allowed"}}},
            "uuid": "90dcef7d-577c-4939-81a6-8ed10bc668dc", "session_id": "s"})
    );
}

#[test]
fn a_reached_limit_names_no_time_zone_and_no_credits() {
    let said =
        "You've hit your 5-hour limit \u{b7} resets 4:10pm (Asia/Tokyo) \u{b7} out of credits";
    let clean = "You've hit your 5-hour limit \u{b7} resets 8am (UTC)";
    let result =
        |text| json!({"type": "result", "api_error": "usage_limit_reached", "result": text});
    let message = |text, resets: i64, reason| {
        json!({"type": "assistant", "api_error": "usage_limit_reached",
            "api_error_params": {"limit_kind": "session", "rate_limit_info": {
                "status": "rejected", "rateLimitType": "five_hour", "resetsAt": resets,
                "overageDisabledReason": reason}},
            "message": {"content": [{"type": "text", "text": text}]}})
    };
    let raw = message(said, 1796041800, "out_of_credits");
    for (raw, want) in [
        (result(said), result(clean)),
        (raw, message(clean, 1_800_000_000, "redacted")),
    ] {
        assert_eq!(findings(&line(raw.clone()), &me()).len(), 1, "{raw}");
        assert_eq!(sanitized(raw, None), want);
        assert_eq!(findings(&line(want), &me()), [""; 0]);
    }
    let other = json!({"type": "result", "result": said});
    assert_eq!(
        sanitized(other.clone(), None),
        other,
        "a model's words stay"
    );
}

#[test]
fn hook_lines_are_dropped_and_credentials_too() {
    let hook = json!({"type": "system", "subtype": "hook_response", "output": "my notes",
        "hook_name": "SessionStart:startup", "exit_code": 0});
    let text = [hook, json!({"type": "result", "credential_expires_at": 5})]
        .map(line)
        .concat();
    assert_eq!(
        sanitize(&text, &me(), None),
        line(json!({"type": "result"}))
    );
    let v = init(json!({"messaging_socket_path": "/run/user/1000/cc-socks/9f3.sock"}));
    assert_eq!(sanitized(v, None)["messaging_socket_path"], SOCKET);
}

#[test]
fn a_rewritten_line_keeps_every_number_exactly() {
    // Recorded in attach.ndjson; serde_json's default parser reads it one ULP off.
    let raw = r#"{"type":"result","total_cost_usd":0.0021376200000000002,"n":-12,"big":18446744073709551615,"e":1e-7,"credential_expires_at":"x"}"#;
    let out = sanitize(raw, &me(), None);
    assert_eq!(
        out,
        r#"{"big":18446744073709551615,"e":1e-7,"n":-12,"total_cost_usd":0.0021376200000000002,"type":"result"}"#
    );
}

#[test]
fn parse_exact_reads_what_serde_json_reads() {
    for s in [
        r#"{"a":[1,-2,true,false,null,{"b":"c\"d\\eé😀"}],"k":"ünï"}"#,
        "  [ ] ",
        "{}",
        r#"{"x": 0.5, "y": 3.25e2}"#,
    ] {
        assert_eq!(parse_exact(s), serde_json::from_str::<Value>(s).ok(), "{s}");
    }
    for s in ["not json", "{\"a\":1", "[1,]", "{\"a\" 1}", "1 2", ""] {
        assert_eq!(parse_exact(s), None, "{s}");
    }
    let exact = parse_exact("0.0021376200000000002").unwrap();
    assert_eq!(
        exact.as_f64(),
        Some("0.0021376200000000002".parse().unwrap())
    );
}

#[test]
fn unchanged_lines_are_kept_byte_for_byte_and_sanitize_is_idempotent() {
    let raw = "{\"type\": \"x\", \"b\": 1, \"a\": 2}\nnot json\n\n{\"p\":\"/home/alice\"}";
    let once = sanitize(raw, &me(), None);
    assert_eq!(
        once,
        "{\"type\": \"x\", \"b\": 1, \"a\": 2}\nnot json\n\n{\"p\":\"/home/user\"}"
    );
    assert_eq!(sanitize(&once, &me(), None), once);
}

#[test]
fn a_rewritten_line_has_sorted_keys() {
    let raw = "{\"z\": 1, \"p\": \"/home/alice\", \"a\": {\"y\": 2, \"b\": 3}}";
    assert_eq!(
        sanitize(raw, &me(), None),
        r#"{"a":{"b":3,"y":2},"p":"/home/user","z":1}"#
    );
}

fn found(v: Value) -> Vec<String> {
    findings(&line(v), &me())
}

#[test]
fn a_clean_line_has_no_findings() {
    let v = json!({"type": "assistant", "uuid": "9632e90c-70c8-4f8d-83b6-65f8311bfddc",
        "message": {"id": "msg_011ChR7ep6a6qApAqnmXYEBA", "content": [
            {"type": "tool_use", "id": "toolu_01D6qovRJjU4wBhZcuYrtmkG", "name": "Read",
             "input": {"file_path": "/home/user/.claude/plans/plan-adding-a-file-peaceful-peach-of-c69ad8e5-0e19-4be1"}},
            {"type": "text", "text": "Not about malice or palaces."}]},
        "plugin": "cc-plugin-telemetry@builtin"});
    assert_eq!(found(v), Vec::<String>::new());
}

#[test]
fn home_user_host_and_other_homes_are_found() {
    assert_eq!(found(json!({"p": "/home/alice/x"})).len(), 3);
    assert_eq!(found(json!({"p": "/home/bob/x"})).len(), 1);
    assert_eq!(found(json!({"git": "Alice Example"})).len(), 1);
    assert_eq!(found(json!({"k": "alice"})).len(), 1);
    assert_eq!(found(json!({"alice": 1})).len(), 1, "keys too");
    assert_eq!(found(json!({"h": "ssh DevBox-7 now"})).len(), 1);
    assert_eq!(found(json!({"h": "devbox-77"})).len(), 0, "only as a word");
}

#[test]
fn mcp_names_and_servers_are_found_anywhere() {
    assert_eq!(
        found(json!({"type": "user", "text": "use mcp__claude_ai_Gmail__x"})).len(),
        1
    );
    let f = found(init(json!({"mcp_servers": [{"name": "s"}]})));
    assert_eq!(f, ["line 1: `mcp_servers` echoes the user's config: s"]);
}

#[test]
fn init_lists_with_names_off_the_list_are_found() {
    let mut f = found(init(json!({
        "slash_commands": ["clear", "caveman:caveman", "my-skill"],
        "plugins": [{"name": "x", "path": "/opt/x"}],
    })));
    f.sort();
    assert_eq!(
        f,
        [
            "line 1: `plugins` echoes the user's config: x",
            "line 1: `slash_commands` echoes the user's config: caveman:caveman, my-skill",
        ],
        "{f:?}"
    );
}

#[test]
fn line_rules_still_to_apply_are_found() {
    let hook = json!({"type": "system", "subtype": "hook_started", "hook_name": "x"});
    assert_eq!(
        found(hook),
        ["line 1: a hook line: it names the user's hooks"]
    );
    let rate = json!({"type": "rate_limit_event",
        "rate_limit_info": {"status": "allowed", "utilization": 0.12}});
    assert_eq!(
        found(rate),
        ["line 1: `rate_limit_event` holds the account's values"]
    );
    let ctx = json!({"type": "control_response", "response": {"response": {
        "categories": [{"id": "mcp_tools", "name": "MCP tools", "tokens": 5}]}}});
    assert_eq!(
        found(ctx),
        ["line 1: context sizes count the user's config"]
    );
    let tool = json!({"type": "user", "tool_use_result": {"total_deferred_tools": 9}});
    assert_eq!(
        found(tool),
        ["line 1: `total_deferred_tools` counts the user's tools"]
    );
}

#[test]
fn keys_that_may_name_the_account_are_found() {
    for k in [
        "organization_name",
        "accountUuid",
        "email",
        "org_id",
        "billing_uuid",
    ] {
        assert_eq!(found(json!({ k: "x" })).len(), 1, "{k}");
    }
    for k in [
        "uuid",
        "user_message_uuid",
        "report_message_uuids",
        "logical_parent_uuid",
        "anchor_uuid",
        "head_uuid",
        "tail_uuid",
        "uuids",
        "all_uuids",
        "session_id",
    ] {
        assert_eq!(found(json!({ k: "x" })), Vec::<String>::new(), "{k}");
    }
}

#[test]
fn emails_are_found_but_plugin_sources_are_not() {
    assert_eq!(
        found(json!({"a": "write to bob.x+y@mail.example.org."})).len(),
        1
    );
    assert_eq!(found(json!({"a": "cc-plugin-privacy@builtin"})).len(), 0);
    assert_eq!(found(json!({"a": "a @ b.com, x@y"})).len(), 0);
}

#[test]
fn token_looking_strings_are_found() {
    let key = format!("sk-ant-oat01-{}", "x".repeat(10));
    for s in [
        key.as_str(),
        "Authorization uses OAuth here",
        "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEf",
        "deadbeef00deadbeef00deadbeef00deadbeef00",
    ] {
        assert_eq!(found(json!({ "t": s })).len(), 1, "{s}");
    }
    for s in [
        "a-perfectly-ordinary-long-file-name-with-many-words.txt",
        "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbC",
        "the 9632e90c-70c8-4f8d-83b6-65f8311bfddc uuid",
    ] {
        assert_eq!(found(json!({ "t": s })), Vec::<String>::new(), "{s}");
    }
}

#[test]
fn blobs_are_not_scanned_for_tokens_or_names() {
    let blob = "EqQBCkYIBxgCKkB/alice+AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEf";
    for v in [
        json!({"type": "thinking", "thinking": "hm", "signature": blob}),
        json!({"type": "signature_delta", "signature": blob}),
        json!({"type": "base64", "media_type": "image/png", "data": blob}),
        json!({"type": "redacted_thinking", "data": blob}),
        json!({"type": "image/png", "base64": blob}),
    ] {
        assert_eq!(found(v.clone()), Vec::<String>::new(), "{v}");
    }
    assert_eq!(found(json!({"type": "text", "signature": blob})).len(), 2);
}

#[test]
fn non_json_lines_are_scanned_as_text() {
    assert_eq!(findings("cut off /home/alice/x", &me()).len(), 3);
}

#[test]
fn placeholders_are_never_findings() {
    let me = Personal::new(
        Some("/".into()),
        Some("user".into()),
        Some("localhost".into()),
    );
    assert_eq!(
        findings(
            &line(json!({"p": "/home/user/x", "u": "user", "h": "localhost"})),
            &me
        ),
        Vec::<String>::new()
    );
}
