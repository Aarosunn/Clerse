//! Tests that read recorded `dev/fixtures/claude/*.ndjson` and span the parser and the turn logic.

use super::command::unlisted_tools;
use super::parser::{AskLine, CliEvent, classify, parse_line};
use super::translate::{Out, Translator};
use crate::drivers::event::{AgentLine, CommandsLine, DriverEvent, End, Said, TurnEnd};
use crate::execution::turn::per_turn_cost;
use clerse_protocol::{Allow, EndReason, RuleSource, ToolKind};
use serde_json::{Value, json};

fn fixture_text(name: &str) -> String {
    let path = format!(
        "{}/../../dev/fixtures/claude/{name}.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).unwrap()
}

fn fixture(name: &str) -> Vec<CliEvent> {
    fixture_text(name).lines().flat_map(parse_line).collect()
}

/// The fixture's lines as JSON, for fields the parser does not keep.
fn raw(name: &str) -> Vec<Value> {
    fixture_text(name)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// The `system:init` lines' `field`, in order.
fn inits<'a>(lines: &'a [Value], field: &str) -> Vec<&'a Value> {
    lines
        .iter()
        .filter(|v| v["type"] == "system" && v["subtype"] == "init")
        .map(|v| &v[field])
        .collect()
}

fn tool_uses(evs: &[CliEvent]) -> Vec<&str> {
    evs.iter()
        .filter_map(|e| match e {
            CliEvent::ToolUse { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

fn asks(evs: &[CliEvent]) -> usize {
    evs.iter()
        .filter(|e| matches!(e, CliEvent::CanUseTool(_)))
        .count()
}

fn deltas(evs: &[CliEvent]) -> String {
    evs.iter()
        .filter_map(|e| match e {
            CliEvent::TextDelta(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn result_text(evs: &[CliEvent]) -> &str {
    match evs.last() {
        Some(CliEvent::Result {
            text,
            is_error: false,
            session_id: Some(_),
            ..
        }) => text,
        other => panic!("last event should be a successful result, got {other:?}"),
    }
}

#[test]
fn allow_fixture_streams_a_bash_call_and_its_output() {
    let evs = fixture("allow");
    assert!(matches!(&evs[0], CliEvent::Init { model: Some(m), .. } if m == "claude-haiku-5-5"));
    assert!(
        evs.iter()
            .any(|e| matches!(e, CliEvent::ToolUse { name, .. } if name == "Bash"))
    );
    assert!(evs.iter().any(|e| matches!(e,
            CliEvent::ToolResult { content, is_error: false, .. } if content == "clerse-ok")));
    assert!(!evs.iter().any(|e| matches!(e, CliEvent::CanUseTool(_))));
    assert_eq!(deltas(&evs), "clerse-ok");
    assert_eq!(result_text(&evs), "clerse-ok");
}

#[test]
fn recorded_init_tools_are_all_in_the_allowlist_and_extras_are_named() {
    // plan_tasks.ndjson was recorded with `--tools TOOLS` (WebFetch is listed but not exposed).
    let evs = fixture("plan_tasks");
    let Some(CliEvent::Init { tools, .. }) = evs.first() else {
        panic!("init first")
    };
    assert!(tools.iter().any(|t| t == "TaskCreate"), "{tools:?}");
    assert!(unlisted_tools(tools).is_empty(), "{tools:?}");
    let mut more = tools.clone();
    more.push("mcp__x__y".into());
    more.push("mcp__clerse__spawn_agent".into()); // ours (ADR 0031)
    assert_eq!(unlisted_tools(&more), ["mcp__x__y"]);
}

#[test]
fn deny_fixture_asks_for_write() {
    let evs = fixture("deny");
    let ask = evs.iter().find_map(|e| match e {
        CliEvent::CanUseTool(a) => Some(a),
        _ => None,
    });
    let ask = ask.expect("control request");
    assert_eq!(ask.tool_name, "Write");
    assert_eq!(ask.input["content"], "hello");
    assert_eq!(ask.description.as_deref(), Some("note.txt"));
    assert!(
        evs.iter()
            .any(|e| matches!(e, CliEvent::ToolResult { is_error: true, .. }))
    );
    assert_eq!(result_text(&evs), "denied");
}

#[test]
fn ask_fixture_is_an_ordinary_can_use_tool() {
    let evs = fixture("ask");
    let ask = evs.iter().find_map(|e| match e {
        CliEvent::CanUseTool(a) => Some(a),
        _ => None,
    });
    let ask = ask.expect("control request");
    assert_eq!(ask.tool_name, "AskUserQuestion");
    assert!(ask.input["questions"].is_array());
    assert_eq!(result_text(&evs), "Blue");
}

fn costs(evs: &[CliEvent]) -> Vec<f64> {
    evs.iter()
        .filter_map(|e| match e {
            CliEvent::Result { cost_usd, .. } => *cost_usd,
            _ => None,
        })
        .collect()
}

#[test]
fn per_turn_cost_subtracts_the_source_sessions_total() {
    // multiturn.ndjson: two turns in ONE live session, so the totals are cumulative.
    let totals = costs(&fixture("multiturn"));
    assert_eq!(totals.len(), 2);
    let first = per_turn_cost(None, Some(totals[0]), Some(0.0)).unwrap();
    let second = per_turn_cost(None, Some(totals[1]), Some(totals[0])).unwrap();
    assert_eq!(first, totals[0]);
    assert!((second - (totals[1] - totals[0])).abs() < 1e-12 && second > 0.0 && second < first);
    assert!(
        (first + second - totals[1]).abs() < 1e-12,
        "turns add up to the session total"
    );

    // resume.ndjson: a resumed session reports the source's total plus its own turn. The base
    // here is invented (the fixture does not record its source): the fix is just the subtraction.
    let resumed = costs(&fixture("resume"))[0];
    let base = 0.005;
    let turn = per_turn_cost(None, Some(resumed), Some(base)).unwrap();
    assert!(turn > 0.0 && turn < resumed);
    assert!((turn + base - resumed).abs() < 1e-12);

    assert_eq!(per_turn_cost(None, None, Some(1.0)), None);
    assert_eq!(
        per_turn_cost(None, Some(1.0), None),
        None,
        "a session whose total we never saw"
    );
    assert_eq!(
        per_turn_cost(None, Some(1.0), Some(2.0)),
        None,
        "a total that started again: unknown, not free"
    );
}

/// Each recorded `result`'s own cost for its turn.
fn turn_costs(events: &[CliEvent]) -> Vec<Option<f64>> {
    events
        .iter()
        .filter_map(|e| match e {
            CliEvent::Result {
                cost_usd,
                turn_cost_usd,
                ..
            } => Some(per_turn_cost(*turn_cost_usd, *cost_usd, Some(f64::MAX))),
            _ => None,
        })
        .collect()
}

#[test]
fn a_turns_cost_is_the_clis_figure_whether_or_not_the_total_is_inherited() {
    // A base of `f64::MAX` would clamp the subtraction to 0: the reported figure is what counts.
    let micros_of = |name| -> Vec<i64> {
        turn_costs(&fixture(name))
            .into_iter()
            .map(|c| micros(c.unwrap()))
            .collect()
    };
    // Resumed sessions whose totals (7041, 5206) include their source's.
    assert_eq!(micros_of("resume"), [1051]);
    assert_eq!(micros_of("session_resumed"), [816]);
    // Two turns of one live process: the second total is 6308.
    assert_eq!(micros_of("multiturn"), [5261, 1047]);
    // A btw forked from a live chat: its total starts again, below the chat's.
    assert_eq!(micros_of("tasks_btw"), [3601]);
    // The subagent's own spend is part of the turn's: the figure is the whole total.
    assert_eq!(micros_of("subagent"), [11148]);
    assert_eq!(micros_of("subagent_forwarded"), [6773]);
    assert_eq!(micros_of("agent_nested"), [9774]);
    // What an agent in the background spends after the turn is in the CLI's own next one.
    assert_eq!(micros_of("agent_background"), [2849, 2097, 0]);
}

/// Recorded with `--forward-subagent-text`: its task and its words come as its own.
#[test]
fn a_forwarded_subagent_says_what_it_was_told_and_what_it_answers() {
    let said: Vec<Said> = (told_all("subagent_forwarded").into_iter())
        .filter_map(|ev| match ev {
            DriverEvent::Agent(AgentLine::Said { call, said }) => {
                assert_eq!(call, "toolu_01DKoaXx2Df7BeTRHxp4Maye");
                Some(said)
            }
            _ => None,
        })
        .collect();
    let task = "Think about and answer: what is 12*13? Reply with the number only.";
    let want = [
        Said::Prompt(task.into()),
        Said::TextStart,
        Said::Text("144".into()),
        Said::BlockEnd,
    ];
    assert_eq!(said, want);
}

#[test]
fn classify_covers_every_result_shape() {
    use EndReason::*;
    for (err, st, want) in [
        (false, None, Completed),
        (false, Some(529), Completed),
        (true, Some(529), Overloaded),
        (true, Some(429), RateLimited),
        (true, Some(401), Auth),
        // Refused with a login that is there.
        (true, Some(403), ApiError),
        (true, Some(500), ApiError),
        (true, None, CliError),
    ] {
        assert_eq!(classify(err, st, "Some words"), want, "{err} {st:?}");
    }
}

/// Recorded with an empty config folder.
#[test]
fn a_login_that_is_not_there_is_an_auth_end() {
    let said = "Not logged in \u{b7} Please run /login";
    let events = told_all("not_logged_in");
    let End::Failed {
        reason: EndReason::Auth,
        api_status: None,
        message,
    } = &turn_ends(&events)[0].end
    else {
        panic!("{events:?}")
    };
    assert_eq!(message, said, "its own text is kept");
}

#[test]
fn api_error_fixture_maps_to_the_api_error_end() {
    // Real bad-model recording: `subtype:"success"` but `is_error:true`, `api_error_status` 404.
    let evs = fixture("api_error");
    let Some(CliEvent::Result {
        is_error: true,
        api_status: Some(404),
        text,
        ..
    }) = evs.last()
    else {
        panic!(
            "last event should be the 404 error result, got {:?}",
            evs.last()
        );
    };
    assert!(text.contains("no-such-model"));
    assert_eq!(classify(true, Some(404), text), EndReason::ApiError);
    // The synthetic assistant line carries the same text: it is not reply text.
    assert!(
        !evs.iter()
            .any(|e| matches!(e, CliEvent::AssistantText(_) | CliEvent::TextDelta(_)))
    );
}

#[test]
fn a_btw_result_counts_the_denials_the_cli_recorded() {
    // `aside_deny`: the CLI denied the btw's Write and Bash; `allow` was never denied anything.
    assert!(matches!(
        fixture("aside_deny").last(),
        Some(CliEvent::Result { denials: 2, .. })
    ));
    assert!(matches!(
        fixture("allow").last(),
        Some(CliEvent::Result { denials: 0, .. })
    ));
}

#[test]
fn gone_fixture_takes_its_reason_from_errors() {
    // Real `--resume` of a missing session: `error_during_execution`, no `result` text.
    match fixture("gone").last() {
        Some(CliEvent::Result {
            is_error: true,
            text,
            api_status: None,
            ..
        }) => assert!(text.contains("No conversation found"), "{text}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn resume_fixture_is_plain_text() {
    let evs = fixture("resume");
    assert_eq!(deltas(&evs), "note.txt");
    assert_eq!(result_text(&evs), "note.txt");
}

// ---------- CLI 2.1.339 captures (B4; dev/fixtures/claude/README.md) ----------

#[test]
fn subagent_fixture_shows_only_the_spawn_at_the_top_level() {
    // `--tools Task` exposes `Task` in the init, but the call is named `Agent`.
    let evs = fixture("subagent");
    assert!(matches!(&evs[0], CliEvent::Init { tools, .. } if tools.iter().any(|t| t == "Task")));
    assert_eq!(
        tool_uses(&evs),
        ["Agent"],
        "the subagent's own calls are dropped"
    );
    let Some(CliEvent::ToolUse { id, input, .. }) =
        evs.iter().find(|e| matches!(e, CliEvent::ToolUse { .. }))
    else {
        unreachable!()
    };
    assert_eq!(input["subagent_type"], "general-purpose");
    assert_eq!(input["model"], "haiku");
    assert!(evs.iter().any(|e| matches!(e,
        CliEvent::ToolResult { tool_use_id, is_error: false, .. } if tool_use_id == id)));
    assert_eq!(asks(&evs), 0, "Glob and Read in the project are not asked");
    assert_eq!(result_text(&evs), "a.txt: `alpha`, b.txt: `bravo`");

    // What the parser drops: the subagent's lines carry the spawn's id.
    let lines = raw("subagent");
    let sub: Vec<&Value> = lines
        .iter()
        .filter(|v| v["parent_tool_use_id"] == *id)
        .collect();
    let calls: Vec<&str> = sub
        .iter()
        .flat_map(|v| v["message"]["content"].as_array().into_iter().flatten())
        .filter(|b| b["type"] == "tool_use")
        .filter_map(|b| b["name"].as_str())
        .collect();
    assert_eq!(
        calls,
        [
            "ToolSearch",
            "Glob",
            "Read",
            "Read",
            "TaskCreate",
            "TaskUpdate"
        ]
    );
    assert!(sub.iter().all(|v| v["type"] == "user"
        || v["type"] == "assistant" && v["message"]["model"] == "claude-haiku-5-5"));
    // Its lifecycle comes as top-level `system` lines keyed by the same tool_use_id.
    let task = |subtype: &str| {
        lines
            .iter()
            .find(|v| v["type"] == "system" && v["subtype"] == subtype)
            .unwrap_or_else(|| panic!("no {subtype}"))
    };
    assert_eq!(task("task_started")["tool_use_id"], *id);
    assert_eq!(task("task_started")["task_type"], "local_agent");
    assert_eq!(task("task_notification")["status"], "completed");
    assert_eq!(task("task_updated")["patch"]["status"], "completed");
    // The spawn's tool_use_result names the model; no subagent effort is reported: past the
    // init's `per_turn_effort_active`, no line has an effort key.
    let done = lines
        .iter()
        .find(|v| v["tool_use_result"]["agentType"] == "general-purpose")
        .unwrap();
    assert_eq!(done["tool_use_result"]["resolvedModel"], "claude-haiku-5-5");
    fn has_effort_key(v: &Value) -> bool {
        match v {
            Value::Object(m) => m
                .iter()
                .any(|(k, v)| k.to_lowercase().contains("effort") || has_effort_key(v)),
            Value::Array(a) => a.iter().any(has_effort_key),
            _ => false,
        }
    }
    assert_eq!(inits(&lines, "per_turn_effort_active"), [true]);
    assert!(
        !lines
            .iter()
            .filter(|v| v["subtype"] != "init")
            .any(has_effort_key)
    );
}

#[test]
fn permission_mode_fixtures_echo_the_mode_in_init() {
    // The daemon's `--permission-mode manual` reads back as "default".
    for (name, mode) in [
        ("mode_auto", "auto"),
        ("mode_plan", "plan"),
        ("session_fresh", "default"),
        ("tasks_btw", "default"),
    ] {
        assert_eq!(inits(&raw(name), "permissionMode"), [mode], "{name}");
    }
    // Auto: the Write and the Bash ran with no control_request.
    let evs = fixture("mode_auto");
    assert_eq!(tool_uses(&evs), ["Write", "Bash"]);
    assert_eq!(asks(&evs), 0);
    assert_eq!(result_text(&evs), "DONE");
    // Plan with `--model haiku`: the init says Haiku, the reply comes from Sonnet.
    let plan = raw("mode_plan");
    assert_eq!(inits(&plan, "model"), ["claude-haiku-5-5"]);
    let models: Vec<&Value> = plan
        .iter()
        .filter(|v| v["type"] == "assistant")
        .map(|v| &v["message"]["model"])
        .collect();
    assert_eq!(models, ["claude-sonnet-5-5"]);
}

#[test]
fn model_alias_fixtures_echo_the_resolved_model() {
    for (alias, model, label) in [
        ("haiku", "claude-haiku-5-5", "Haiku 5.5"),
        ("sonnet", "claude-sonnet-5-5", "Sonnet 5.5"),
        ("opus", "claude-opus-5-5", "Opus 5.5"),
        ("fable", "claude-fable-5-2", "Fable 5.2"),
    ] {
        let name = format!("model_{alias}");
        let evs = fixture(&name);
        assert!(
            matches!(&evs[0], CliEvent::Init { model: Some(m), .. } if m == model),
            "{name}"
        );
        // `/model` is answered locally: a result with no model call.
        assert!(result_text(&evs).starts_with(&format!("Current model: `{label}`")));
        assert_eq!(costs(&evs), [0.0], "{name}");
        let result = raw(&name).pop().unwrap();
        assert_eq!(result["local_command"], "model", "{name}");
    }
    // `/model` never reached the API; one real turn on `--model fable` did, and was answered.
    let turn = fixture("model_fable_turn");
    assert_eq!(result_text(&turn), "OK");
    let models: Vec<Value> = raw("model_fable_turn")
        .into_iter()
        .filter(|v| v["type"] == "assistant")
        .map(|v| v["message"]["model"].clone())
        .collect();
    assert_eq!(models, ["claude-fable-5-2"]);
}

/// A recorded `total_cost_usd` in micro-dollars, as the ledger counts it.
fn micros(usd: f64) -> i64 {
    (usd * 1e6).round() as i64
}

#[test]
fn clear_starts_a_new_session_in_the_same_process() {
    let lines = raw("session_clear");
    let ids: Vec<&str> = inits(&lines, "session_id")
        .into_iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert!(ids[0] != ids[1] && ids[1] == ids[2], "{ids:?}");
    let reset = lines
        .iter()
        .position(|v| v["type"] == "conversation_reset")
        .unwrap();
    assert_eq!(lines[reset]["trigger"], "clear");
    // The `/clear` itself ends with an empty, free, local result in the new session.
    let evs = fixture("session_clear");
    let results: Vec<_> = evs
        .iter()
        .filter_map(|e| match e {
            CliEvent::Result {
                text,
                session_id,
                cost_usd,
                ..
            } => Some((text.as_str(), session_id.as_deref(), *cost_usd)),
            _ => None,
        })
        .collect();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].1, Some(ids[0]));
    assert_eq!(results[1], ("", Some(ids[1]), Some(0.0)));
    // The new session's totals start again: 0.00441356 is its own turn, not 0.00438981 + it.
    assert_eq!((results[2].0, results[2].1), ("NONE", Some(ids[1])));
    assert_eq!(micros(results[0].2.unwrap()), 4390);
    assert_eq!(micros(results[2].2.unwrap()), 4414);
}

#[test]
fn a_resumed_fork_remembers_and_a_fresh_session_does_not() {
    // session_resumed: `--resume <first session of session_clear> --fork-session`.
    let resumed = fixture("session_resumed");
    let clear_first = inits(&raw("session_clear"), "session_id")[0].clone();
    assert_ne!(
        inits(&raw("session_resumed"), "session_id")[0],
        &clear_first
    );
    assert_eq!(result_text(&resumed), "PINEAPPLE");
    assert_eq!(result_text(&fixture("session_fresh")), "NONE");
    // A fork resumed after its source process exited: its total includes the source session's
    // (0.00438981 there, 0.00520582 here; output tokens 66 there, 76 here).
    let source = costs(&fixture("session_clear"))[0];
    let total = costs(&resumed)[0];
    assert_eq!((micros(source), micros(total)), (4390, 5206));
    assert_eq!(
        micros(per_turn_cost(None, Some(total), Some(source)).unwrap()),
        816
    );
    // A btw forked from a live chat (its process parked, ADR 0009) does not: tasks_btw's total
    // 0.00360085 is below tasks_chat's 0.00691687, so it is the btw's own turn only.
    let chat = costs(&fixture("tasks_chat"))[0];
    let btw = costs(&fixture("tasks_btw"))[0];
    assert_eq!((micros(chat), micros(btw)), (6917, 3601));
}

#[test]
fn task_tools_are_never_asked_under_the_daemons_flags() {
    let chat = fixture("tasks_chat");
    assert_eq!(tool_uses(&chat), ["ToolSearch", "TaskCreate", "TaskUpdate"]);
    assert_eq!(asks(&chat), 0);
    let btw = fixture("tasks_btw");
    assert_eq!(tool_uses(&btw), ["ToolSearch", "TaskUpdate"]);
    assert_eq!(asks(&btw), 0);
    // The btw forked the chat's session, so task #1 was there to update.
    assert!(btw.iter().any(|e| matches!(e,
        CliEvent::ToolResult { content, is_error: false, .. } if content == "Updated task #1 status")));
}

#[test]
fn recorded_rate_limit_events_parse_every_unified_window() {
    let windows = |name: &str| -> Vec<clerse_protocol::UsageWindow> {
        fixture(name)
            .into_iter()
            .filter_map(|e| match e {
                CliEvent::RateLimit(w) => Some(w),
                _ => None,
            })
            .flatten()
            .collect()
    };
    let deny = windows("aside_deny");
    assert_eq!(
        deny,
        vec![
            clerse_protocol::UsageWindow {
                id: "five_hour".into(),
                label: "Current session".into(),
                group: None,
                used: 0.95,
                resets_at: Some(1_800_000_000_000),
            },
            clerse_protocol::UsageWindow {
                id: "seven_day".into(),
                label: "This week".into(),
                group: None,
                used: 0.5,
                resets_at: Some(1_800_604_800_000),
            },
        ]
    );
    let fable = windows("model_fable_turn");
    assert_eq!(
        fable.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
        ["five_hour", "seven_day", "seven_day_overage_included"]
    );
}

#[test]
fn recorded_init_and_commands_changed_keep_slash_commands_and_skills() {
    let evs = fixture("subagent");
    let Some(CliEvent::Init {
        slash_commands,
        skills,
        terminal_slash_commands,
        ..
    }) = evs.first()
    else {
        panic!("init first");
    };
    assert!(slash_commands.iter().any(|c| c == "compact"));
    assert!(slash_commands.iter().any(|c| c == "simplify"));
    assert!(skills.iter().any(|s| s == "verify"));
    assert!(terminal_slash_commands.iter().any(|t| t == "doctor"));

    let changed = evs.iter().find_map(|e| match e {
        CliEvent::CommandsChanged(c) => Some(c),
        _ => None,
    });
    let changed = changed.expect("commands_changed parsed");
    let verify = changed.iter().find(|c| c.name == "verify").unwrap();
    assert_eq!(
        verify.description.as_deref(),
        Some("Try your change and report if it works")
    );
    let compact = changed.iter().find(|c| c.name == "compact").unwrap();
    assert!(compact.argument_hint.is_some());
}

#[test]
fn subagent_fixture_parses_lifecycle_and_subagent_tool_calls() {
    let evs = fixture("subagent");
    // Top-level tool uses still contain ONLY the spawn `Agent` call.
    assert_eq!(tool_uses(&evs), ["Agent"]);
    let started = evs
        .iter()
        .find_map(|e| match e {
            CliEvent::TaskStarted(s) => Some(s),
            _ => None,
        })
        .expect("task_started");
    assert_eq!(started.task_type.as_deref(), Some("local_agent"));
    assert_eq!(started.subagent_type.as_deref(), Some("general-purpose"));
    assert_eq!(
        started.description.as_deref(),
        Some("Read files and report first lines")
    );

    let sub_tools: Vec<&str> = evs
        .iter()
        .filter_map(|e| match e {
            CliEvent::SubagentToolUse(t) => Some(t.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        sub_tools,
        [
            "ToolSearch",
            "Glob",
            "Read",
            "Read",
            "TaskCreate",
            "TaskUpdate"
        ]
    );

    let sub_results = evs
        .iter()
        .filter(|e| matches!(e, CliEvent::SubagentToolResult(_)))
        .count();
    assert_eq!(sub_results, 6);

    assert!(evs.iter().any(|e| matches!(
        e,
        CliEvent::TaskUpdated {
            status: Some(s),
            ..
        } if s == "completed"
    )));
    assert!(evs.iter().any(|e| matches!(
        e,
        CliEvent::TaskNotification(n) if n.status.as_deref() == Some("completed") && n.tool_uses == Some(6)
    )));
    assert!(evs.iter().any(|e| matches!(
        e,
        CliEvent::SubagentResult(r)
            if r.resolved_model.as_deref() == Some("claude-haiku-5-5")
                && r.total_tool_use_count == Some(6)
    )));
}

// ---------- what the daemon is told about each recording (`translate.rs`) ----------

/// A chat's process: it is asked for its context after each turn.
fn chat() -> Translator {
    Translator::new(true)
}

fn told(t: &mut Translator, evs: Vec<CliEvent>) -> Out {
    let mut out = Out::default();
    for ev in evs {
        t.push(ev, &mut out);
    }
    out
}

/// The recording `name` as events. A message was sent before its first line and before each later
/// init, except where the CLI woke up by itself: in `bg_idle`, after the first result of
/// `agent_background`, `agent_nested_ask` and `moved_to_background`, and in the turns of `own_turn_…` whose result has an origin.
fn told_all(name: &str) -> Vec<DriverEvent> {
    // The one recorded context answer is from its process's second turn; here it is the first.
    let text = fixture_text(name).replace("clerse-ctx-2", "clerse-ctx-1");
    let (mut t, mut out) = (chat(), Out::default());
    let mut sent = false;
    for ev in text.lines().flat_map(parse_line) {
        if !sent && name != "bg_idle" {
            t.begin();
        }
        let over = matches!(ev, CliEvent::Result { .. });
        let own = matches!(
            ev,
            CliEvent::Result {
                origin: Some(_),
                ..
            }
        );
        t.push(ev, &mut out);
        // The yes that was sent.
        if name == "agent_nested_ask"
            && let Some(DriverEvent::Ask(ask)) = out.events.back()
        {
            t.close_ask(ask.id, true);
        }
        // The line after a result starts the next turn, unless it answers our own question.
        sent = !over
            || match name {
                "tasks_chat"
                | "agent_background"
                | "agent_nested_ask"
                | "interrupt_agents"
                | "moved_to_background" => true,
                "own_turn_interrupted" => !own,
                "own_turn_first" => own, // the message was sent before it
                _ => false,
            };
    }
    out.events.into()
}

/// How the calls of a recording ended that a Stop ended, and what is kept of the CLI's words: it
/// tells the model that the user rejected them.
#[test]
fn a_call_that_a_stop_ended_says_so_and_not_that_it_was_rejected() {
    use clerse_protocol::ToolStop::{BeforeRun, DuringRun};
    for (name, ends) in [
        ("interrupt_tool", vec![DuringRun]),
        ("interrupt_ask", vec![BeforeRun]),
        ("interrupt_agents", vec![DuringRun; 2]),
        ("interrupt_agent_ask", vec![DuringRun]),
        ("deny", vec![]),
    ] {
        let mut told = vec![];
        for event in fixture(name) {
            let (stopped, content) = match event {
                CliEvent::ToolResult {
                    stopped, content, ..
                } => (stopped, content),
                CliEvent::SubagentToolResult(l) => (l.stopped, l.content),
                _ => continue,
            };
            if let Some(stop) = stopped {
                assert_eq!(content, "", "{name}");
                told.push(stop);
            }
        }
        assert_eq!(told, ends, "{name}");
    }
}

/// The events in short, repeated ones once. Left out: what is said beside the conversation.
fn in_short(evs: &[DriverEvent]) -> String {
    let mut words: Vec<&str> = evs
        .iter()
        .filter_map(|e| {
            Some(match e {
                DriverEvent::Opened { .. } => "opened",
                DriverEvent::Model(_) => "model",
                DriverEvent::TextStart => "start",
                DriverEvent::Text(_) => "text",
                DriverEvent::Thinking(_) => "thinking",
                DriverEvent::BlockEnd => "end",
                DriverEvent::Compaction(_) => "compact",
                DriverEvent::Filled(_) => return None,
                DriverEvent::ToolStart(t) => &t.name,
                DriverEvent::ToolEnd(t) if t.is_error => "failed",
                DriverEvent::ToolEnd(_) => "done",
                DriverEvent::Ask(_) => "ask",
                DriverEvent::Agent(_) => "agent",
                DriverEvent::Context(_) => "context",
                DriverEvent::TurnEnd(t) => match t.end {
                    End::Completed => "completed",
                    End::Interrupted => "stopped",
                    End::Failed { .. } => "error",
                    End::SessionGone => "gone",
                },
                DriverEvent::OwnTurn { .. } => "own turn",
                DriverEvent::Woken(_) => "woken",
                DriverEvent::Background(_) => "background",
                // Claude has none of these.
                DriverEvent::SelfTurn => "self-turn",
                DriverEvent::ToolOutput { .. } => "output",
                DriverEvent::AskGone(_) => "ask gone",
                DriverEvent::YesNotSaid { .. } => "yes not said",
                DriverEvent::Warning(_) => "warning",
                DriverEvent::Notice(_) => "notice",
                DriverEvent::Plan(_) => "plan",
                DriverEvent::Commands(_) | DriverEvent::Limits(_) | DriverEvent::ResumeAt(_) => {
                    return None;
                }
            })
        })
        .collect();
    words.dedup();
    words.join(" ")
}

/// Every recording, with what it has to say. The right side was read off the recordings, not
/// printed by the code under test.
const TOLD: [(&str, &str); 44] = [
    (
        "ask_rule",
        "opened model Bash ask done start text end completed opened model Bash ask done start text end \
         completed opened model Bash done start text end completed opened model Bash ask done start \
         text end completed opened model thinking end Bash done start text end completed",
    ),
    (
        "agent_background",
        "opened model thinking end Agent agent background done agent start text end completed agent \
         background woken background opened model start text end completed own turn",
    ),
    (
        "agent_nested",
        "opened model thinking end Agent agent done agent thinking end start text end completed",
    ),
    (
        "agent_nested_ask",
        "opened model Agent agent background done agent start text end completed agent ask agent \
         background woken background opened model start text end completed",
    ),
    ("allow", "opened model Bash done start text end completed"),
    ("api_error", "opened model error"),
    ("aside_A", "opened model start text end completed"),
    (
        "aside_deny",
        "opened model Write failed start text end Bash failed start text end completed",
    ),
    (
        "ask",
        "opened model AskUserQuestion ask done start text end completed",
    ),
    ("attach", "opened model Read done start text end completed"),
    ("bg_idle", "agent own turn"),
    (
        "btw_fork_notasks",
        "opened model TaskUpdate done TaskList done start text end completed",
    ),
    (
        "btw_tasks",
        "opened model TaskUpdate done start text end completed",
    ),
    (
        "deny",
        "opened model Write ask failed start text end completed",
    ),
    ("fork_at", "opened model start text end completed"),
    ("gone", "gone"),
    ("gone_uuid", "gone"),
    (
        "interrupt_agent_ask",
        "opened model Agent agent background done agent start text end completed agent ask \
         opened model ask gone agent background agent stopped",
    ),
    (
        "interrupt_agents",
        "opened model Agent agent background done agent Agent agent background done agent Agent \
         agent background done agent ask agent start text end agent completed agent background \
         woken background opened model ask gone agent background agent background agent stopped",
    ),
    (
        "interrupt_ask",
        "opened model Bash agent background done background Write ask ask gone failed stopped",
    ),
    (
        "interrupt_text",
        "opened model start text end stopped opened model start text end completed",
    ),
    (
        "interrupt_tool",
        "opened model Bash failed stopped opened model start text end completed",
    ),
    (
        "mode_auto",
        "opened model Write done Bash done start text end completed",
    ),
    ("mode_plan", "opened model start text end completed"),
    ("model_fable", "opened model start text end completed"),
    ("model_fable_turn", "opened model start text end completed"),
    ("model_haiku", "opened model start text end completed"),
    ("model_opus", "opened model start text end completed"),
    ("model_sonnet", "opened model start text end completed"),
    (
        "moved_to_background",
        "opened model Bash agent background done background thinking end start text end completed \
         agent background own turn",
    ),
    (
        "multiturn",
        "opened model start text end completed opened model start text end completed",
    ),
    ("not_logged_in", "opened model error"),
    (
        "own_turn_first",
        "opened model Bash agent background done background start text end completed agent \
         background own turn opened model start text end completed",
    ),
    (
        "own_turn_interrupted",
        "opened model Agent agent background done agent start text end completed \
         agent background woken background opened model stopped opened model start text end completed",
    ),
    (
        "plan",
        "opened model Write done ToolSearch done start text end completed",
    ),
    (
        "plan_tasks",
        "opened model ToolSearch done TaskCreate done TaskUpdate done TaskUpdate done \
         TaskUpdate done TaskUpdate done start text end completed",
    ),
    ("resume", "opened model start text end completed"),
    (
        "session_clear",
        "opened model start text end completed opened model completed \
         opened model start text end completed",
    ),
    ("session_fresh", "opened model start text end completed"),
    ("session_resumed", "opened model start text end completed"),
    (
        "subagent",
        "opened model Agent agent done agent start text end completed",
    ),
    (
        "subagent_forwarded",
        "opened model thinking end Agent agent done agent thinking end start text end completed",
    ),
    (
        "tasks_btw",
        "opened model ToolSearch done TaskUpdate done start text end completed",
    ),
    (
        "tasks_chat",
        "opened model ToolSearch done TaskCreate done TaskUpdate done start text end completed \
         context",
    ),
];

#[test]
fn every_recording_is_told_in_the_neutral_events() {
    for (name, want) in TOLD {
        assert_eq!(in_short(&told_all(name)), want, "{name}");
    }
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude");
    let recorded = std::fs::read_dir(dir).unwrap().filter(|f| {
        let path = f.as_ref().unwrap().path();
        path.extension().is_some_and(|e| e == "ndjson")
    });
    assert_eq!(
        recorded.count(),
        TOLD.len(),
        "a recording is not in the table"
    );
}

#[test]
fn a_told_turn_has_its_text_once_its_last_uuid_and_the_model_that_answered() {
    for (name, _) in
        (TOLD.iter()).filter(|(_, told)| told.contains("completed") && !told.ends_with("stopped"))
    {
        let evs = told_all(name);
        // As the runner joins them: a paragraph between two pieces.
        let (mut text, mut resume_at, mut model) = (String::new(), None, None);
        for ev in &evs {
            match ev {
                DriverEvent::Opened { .. } => text.clear(),
                DriverEvent::TextStart if !text.is_empty() => text.push_str("\n\n"),
                DriverEvent::Text(t) => text.push_str(t),
                DriverEvent::ResumeAt(at) => resume_at = Some(at.as_str()),
                DriverEvent::Model(m) => model = Some(m.as_str()),
                _ => {}
            }
        }
        // The recorded whole blocks of the last turn: nothing twice, nothing missing.
        let mut lines = raw(name);
        if *name == "moved_to_background" {
            let over = lines.iter().position(|v| v["type"] == "result").unwrap();
            lines.truncate(over); // then the CLI wakes up by itself, for a shell
        }
        let last_init = |lines: &[Value]| {
            let init = lines.iter().rposition(|v| v["subtype"] == "init");
            init.unwrap()
        };
        if *name == "agent_background" {
            lines.truncate(last_init(&lines)); // the empty turn after the agent's report
        }
        let last_init = last_init(&lines);
        let replies: Vec<&Value> = lines[last_init..]
            .iter()
            .filter(|v| v["type"] == "assistant" && v["parent_tool_use_id"].is_null())
            .collect();
        let blocks: Vec<&str> = replies
            .iter()
            .flat_map(|v| v["message"]["content"].as_array().unwrap())
            .filter_map(|b| b["text"].as_str())
            .collect();
        assert_eq!(text, blocks.join("\n\n"), "{name}");
        assert_eq!(
            resume_at,
            replies.last().unwrap()["uuid"].as_str(),
            "{name}"
        );
        let answered = replies
            .iter()
            .filter_map(|v| v["message"]["model"].as_str())
            .rfind(|m| *m != "<synthetic>");
        if answered.is_some() {
            assert_eq!(model, answered, "{name}");
        }
    }
}

#[test]
fn a_turn_says_its_model_only_when_it_changes() {
    let models = |name| -> Vec<String> {
        told_all(name)
            .into_iter()
            .filter_map(|e| match e {
                DriverEvent::Model(m) => Some(m),
                _ => None,
            })
            .collect()
    };
    assert_eq!(models("allow"), ["claude-haiku-5-5"]);
    // The init names what was asked for, the reply what answered.
    assert_eq!(
        models("mode_plan"),
        ["claude-haiku-5-5", "claude-sonnet-5-5"]
    );
}

fn turn_ends(evs: &[DriverEvent]) -> Vec<&TurnEnd> {
    evs.iter()
        .filter_map(|e| match e {
            DriverEvent::TurnEnd(t) => Some(t),
            _ => None,
        })
        .collect()
}

#[test]
fn a_turns_end_says_why_what_it_cost_and_what_was_refused() {
    let evs = told_all("api_error");
    let end = turn_ends(&evs)[0];
    let End::Failed {
        reason: EndReason::ApiError,
        api_status: Some(404),
        message,
    } = &end.end
    else {
        panic!("{end:?}")
    };
    assert!(message.contains("no-such-model"));
    assert!(end.context_follows, "the process is still there to ask");

    let evs = told_all("multiturn");
    let ends = turn_ends(&evs);
    assert!(ends.iter().all(|e| e.context_follows && e.denied == 0));
    assert!(
        ends[1].cost_session > ends[0].cost_session,
        "the session's total grows"
    );
    assert!(
        ends[1].cost_turn < ends[0].cost_turn,
        "a turn's cost is its own"
    );
    assert_eq!(turn_ends(&told_all("aside_deny"))[0].denied, 2);
}

#[test]
fn an_error_without_a_text_still_has_a_message() {
    let mut t = chat();
    t.begin();
    let evs = parse_line(r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#);
    let out = told(&mut t, evs);
    let [DriverEvent::TurnEnd(end)] = &Vec::from(out.events)[..] else {
        panic!("one event")
    };
    assert_eq!(
        end.end,
        End::Failed {
            reason: EndReason::CliError,
            api_status: None,
            message: "claude reported an error".into()
        }
    );
}

#[test]
fn a_session_is_gone_only_while_the_turn_has_said_nothing() {
    let gone = || fixture("gone");
    let mut t = chat();
    t.begin();
    told(&mut t, vec![CliEvent::TextDelta("I looked".into())]);
    let evs: Vec<_> = told(&mut t, gone()).events.into();
    assert!(
        matches!(turn_ends(&evs)[0].end, End::Failed { .. }),
        "sending again would do the work twice"
    );
    t.begin();
    let evs: Vec<_> = told(&mut t, gone()).events.into();
    assert_eq!(turn_ends(&evs)[0].end, End::SessionGone);
}

#[test]
fn thinking_is_told_once_and_each_stretch_ends() {
    let mut t = chat();
    t.begin();
    let evs = vec![
        // Two thoughts as deltas; the first one's whole block never comes.
        CliEvent::ThinkingStart,
        CliEvent::ThinkingDelta("a".into()),
        CliEvent::ThinkingDelta("b".into()),
        CliEvent::ThinkingStart,
        CliEvent::ThinkingDelta("c".into()),
        CliEvent::AssistantThinking("c".into()),
        // One that did not come as deltas.
        CliEvent::AssistantThinking("d".into()),
    ];
    let think = |s: &str| DriverEvent::Thinking(s.into());
    assert_eq!(
        Vec::from(told(&mut t, evs).events),
        [
            think("a"),
            think("b"),
            DriverEvent::BlockEnd,
            think("c"),
            DriverEvent::BlockEnd,
            think("d"),
            DriverEvent::BlockEnd,
        ]
    );
}

#[test]
fn an_ask_says_what_may_be_answered() {
    let allow = |kind, requires_user_interaction, ask_rule| {
        let mut t = chat();
        t.begin();
        let ask = CliEvent::CanUseTool(AskLine {
            request_id: "r".into(),
            tool_use_id: Some("t".into()),
            tool_name: "X".into(),
            kind,
            input: Value::Null,
            description: None,
            decision_reason: None,
            ask_rule,
            hook_asked: false,
            safety_check: false,
            no_always: false,
            requires_user_interaction,
            agent_id: Some("a9c".into()),
            unknown: vec![
                ("blocked_path".into(), "/etc/x".into()),
                ("later".into(), "x".into()),
            ],
        });
        match told(&mut t, vec![ask]).events.pop_front() {
            Some(DriverEvent::Ask(a)) => {
                assert_eq!(
                    (a.tool_id.as_deref(), a.agent.as_deref()),
                    (Some("t"), Some("a9c"))
                );
                let says = [
                    "Asks because of this path: /etc/x",
                    "Clerse does not know this part: later = \"x\"",
                ];
                assert_eq!(
                    (a.details, a.ask_rule),
                    (says.map(String::from).into(), ask_rule)
                );
                a.allow
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(allow(ToolKind::Command, false, None), Allow::Always);
    assert_eq!(allow(ToolKind::Command, true, None), Allow::Once);
    assert_eq!(allow(ToolKind::Question, false, None), Allow::Once);
    let rule = Some(RuleSource::Project);
    assert_eq!(allow(ToolKind::Command, false, rule), Allow::Once);
}

/// By the CLI's own texts for these fields (2.1.356), what the host allowed before answers none of these.
#[test]
fn a_hook_or_the_safety_check_asks_though_the_tool_is_always_allowed() {
    let ask = |why: &Value| {
        let mut request = json!({"subtype": "can_use_tool", "tool_name": "Bash",
            "tool_use_id": "t", "input": {"command": "rm -rf x"}});
        let parts = why.as_object().unwrap().clone();
        request.as_object_mut().unwrap().extend(parts);
        let line = json!({"type": "control_request", "request_id": "r", "request": request});
        let mut t = chat();
        t.begin();
        match told(&mut t, parse_line(&line.to_string()))
            .events
            .pop_front()
        {
            Some(DriverEvent::Ask(a)) => (a.allow, a.details),
            other => panic!("{other:?}"),
        }
    };
    let hook = "Asks because a hook wants it, even if Bash is always allowed";
    let check = "Asks because of Claude's own safety check, even if Bash is always allowed";
    let lasting =
        "Asks because Claude takes no lasting yes for this, even if Bash is always allowed";
    for (why, says) in [
        (json!({"decision_reason_type": "hook"}), vec![hook]),
        (
            json!({"decision_reason_type": "other", "hook_asked": true}),
            vec![hook],
        ),
        (
            json!({"decision_reason_type": "safetyCheck", "classifier_approvable": false}),
            vec![check],
        ),
        (
            json!({"decision_reason_type": "hook", "classifier_approvable": false}),
            vec![hook, check],
        ),
        (
            json!({"decision_reason_type": "other", "suppress_always_allow_rule": true}),
            vec![lasting],
        ),
    ] {
        assert_eq!(
            ask(&why),
            (Allow::Once, says.into_iter().map(String::from).collect()),
            "{why}"
        );
    }
    for why in [
        json!({}),
        json!({"decision_reason_type": "safetyCheck", "classifier_approvable": true}),
        json!({"decision_reason_type": "mode"}),
        json!({"decision_reason_type": "other", "suppress_always_allow_rule": false}),
        json!({"decision_reason_type": "someday"}),
    ] {
        assert_eq!(ask(&why), (Allow::Always, vec![]), "{why}");
    }
}

/// The `request_id` of the one line in `out`, which must be a `request`.
fn asked(out: &Out, request: &str) -> String {
    let [line] = &out.lines[..] else {
        panic!("one line, got {:?}", out.lines)
    };
    let v: Value = serde_json::from_str(line.as_str()).unwrap();
    assert_eq!(v["request"]["subtype"], request);
    v["request_id"].as_str().unwrap().to_owned()
}

#[test]
fn the_context_answer_counts_for_its_own_turn_only() {
    let answer = |id: &str| CliEvent::ControlResponse {
        request_id: id.into(),
        response: Some(serde_json::json!({"totalTokens": 5, "maxTokens": 10})),
    };
    let mut t = chat();
    t.begin();
    let first = asked(&told(&mut t, fixture("resume")), "get_context_usage");
    // The next message is sent before the answer to the first question comes.
    t.begin();
    assert_eq!(told(&mut t, vec![answer(&first)]).events, [], "too late");
    let second = asked(&told(&mut t, fixture("resume")), "get_context_usage");
    assert_ne!(first, second);
    assert_eq!(told(&mut t, vec![answer(&first)]).events, []);
    let evs = Vec::from(told(&mut t, vec![answer(&second)]).events);
    let [DriverEvent::Context(Some(now))] = &evs[..] else {
        panic!("{evs:?}")
    };
    assert_eq!((now.used, now.max), (5, 10));
    assert_eq!(
        told(&mut t, vec![answer(&second)]).events,
        [],
        "answered once"
    );
}

/// A question may be asked at any time; one about the context is over with the next message, one about
/// the account is not.
#[test]
fn questions_are_answered_to_who_asked_and_never_told_as_events() {
    use crate::drivers::Question;
    use tokio::sync::oneshot;
    let id = |line: super::lines::Line| {
        let v: Value = serde_json::from_str(line.as_str()).unwrap();
        (
            v["request"]["subtype"].as_str().unwrap().to_owned(),
            v["request_id"].as_str().unwrap().to_owned(),
        )
    };
    let answer = |id: String, response: Value| CliEvent::ControlResponse {
        request_id: id,
        response: Some(response),
    };
    let sizes = || serde_json::json!({"totalTokens": 5, "maxTokens": 10});
    let limits = || {
        serde_json::json!({"rate_limits": {
            "five_hour": {"utilization": 50, "resets_at": null}}})
    };
    for begins in [false, true] {
        let mut t = chat();
        let (to, mut context) = oneshot::channel();
        let (subtype, about_context) = id(t.ask(Question::Context(to)));
        assert_eq!(subtype, "get_context_usage");
        let (to, mut usage) = oneshot::channel();
        let (subtype, about_usage) = id(t.ask(Question::Usage(to)));
        assert_eq!(subtype, "get_usage");
        if begins {
            t.begin();
        }
        let out = told(
            &mut t,
            vec![
                answer(about_context, sizes()),
                answer(about_usage, limits()),
            ],
        );
        assert!(out.events.is_empty() && out.lines.is_empty() && !out.interrupt);
        assert_eq!(context.try_recv().is_ok(), !begins);
        assert_eq!(usage.try_recv().unwrap()[0].used, 0.5);
    }
    // What we cannot read is no answer: whoever waits hears that at once.
    let mut t = chat();
    let (to, mut usage) = oneshot::channel();
    let (_, about_usage) = id(t.ask(Question::Usage(to)));
    told(&mut t, vec![answer(about_usage, sizes())]);
    assert_eq!(usage.try_recv(), Err(oneshot::error::TryRecvError::Closed));
}

#[test]
fn a_context_answer_without_sizes_ends_the_wait_with_nothing() {
    for response in [
        None,
        Some(serde_json::json!({"totalTokens": 5, "maxTokens": 0})),
        Some(serde_json::json!({"maxTokens": 10})),
    ] {
        let mut t = chat();
        t.begin();
        let request_id = asked(&told(&mut t, fixture("resume")), "get_context_usage");
        let ev = CliEvent::ControlResponse {
            request_id,
            response,
        };
        assert_eq!(told(&mut t, vec![ev]).events, [DriverEvent::Context(None)]);
    }
}

#[test]
fn what_only_a_turn_prints_is_a_turn_of_its_own_once_ours_is_over() {
    // Recorded: a turn, then what a finished background shell makes the CLI do.
    let mut t = chat();
    t.begin();
    told(&mut t, fixture("resume"));
    let out = told(&mut t, fixture("bg_idle"));
    assert!(out.interrupt, "it is ended as soon as it begins");
    // The end of the task comes first, and is none of it.
    assert_eq!(in_short(&Vec::from(out.events)), "agent own turn", "once");

    // An ask nobody waits for gets no card and no answer; the CLI must not be told anything.
    for name in ["deny", "ask"] {
        let ask: Vec<_> = fixture(name)
            .into_iter()
            .filter(|e| matches!(e, CliEvent::CanUseTool(_)))
            .collect();
        let out = told(&mut t, ask);
        assert_eq!(out.events, [], "{name}");
        assert!(t.own_turn());
        assert!(out.lines.is_empty());
    }

    // Windows, commands and the bookkeeping of tasks may come at any time.
    let evs = Vec::from(
        told(
            &mut t,
            vec![
                CliEvent::RateLimit(vec![]),
                CliEvent::CommandsChanged(vec![]),
                CliEvent::TaskUpdated {
                    task_id: "b1".into(),
                    status: Some("completed".into()),
                    end_time: None,
                    background: false,
                },
            ],
        )
        .events,
    );
    assert!(matches!(
        &evs[..],
        [
            DriverEvent::Limits(_),
            DriverEvent::Commands(CommandsLine::About(_)),
            DriverEvent::Agent(_)
        ]
    ));
}

#[test]
fn an_unknown_question_of_the_cli_is_answered_with_unsupported() {
    let mut t = chat();
    t.begin();
    let ev = CliEvent::OtherControl {
        request_id: "q1".into(),
    };
    let out = told(&mut t, vec![ev]);
    assert_eq!(out.events, []);
    assert_eq!(out.lines, [super::lines::unsupported_line("q1")]);
}

#[test]
fn an_ask_is_open_until_it_is_answered_or_its_turn_ends() {
    let mut t = chat();
    let ask = |t: &mut Translator| {
        t.begin();
        let evs = fixture("deny")
            .into_iter()
            .filter(|e| matches!(e, CliEvent::CanUseTool(_)));
        match told(t, evs.collect()).events.pop_front() {
            Some(DriverEvent::Ask(a)) => a,
            other => panic!("{other:?}"),
        }
    };
    let first = ask(&mut t);
    let open = t.close_ask(first.id, true).expect("it waits");
    let recorded = fixture("deny").into_iter().find_map(|e| match e {
        CliEvent::CanUseTool(a) => Some((a.request_id, a.input)),
        _ => None,
    });
    assert_eq!(Some((open.request_id, open.input)), recorded);
    assert!(t.close_ask(first.id, true).is_none(), "answered once");

    let second = ask(&mut t);
    assert_ne!(
        first.id, second.id,
        "the CLI's own id is the same in both turns"
    );
    told(&mut t, fixture("resume")); // its turn ends
    assert!(t.close_ask(second.id, true).is_none(), "too late");
}

#[test]
fn a_stopped_turn_has_its_own_cost_and_the_session_remembers_it() {
    for (name, cost) in [("interrupt_text", 0.005548), ("interrupt_tool", 0.00311497)] {
        let evs = told_all(name);
        let ends = turn_ends(&evs);
        assert_eq!(ends[0].end, End::Interrupted, "{name}");
        assert_eq!(ends[0].cost_turn, Some(cost), "{name}");
        assert!(ends[0].context_follows, "{name}");
        assert_eq!(ends[1].end, End::Completed, "{name}");
        assert_eq!(ends[0].session_id, ends[1].session_id, "{name}");
    }
    // It was counting when it was stopped, and was then asked for the last number it wrote.
    let evs = told_all("interrupt_text");
    let cut = evs
        .iter()
        .position(|e| matches!(e, DriverEvent::TurnEnd(_)));
    let said: String = evs[..cut.unwrap()]
        .iter()
        .filter_map(|e| match e {
            DriverEvent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(said.lines().last(), Some(turn_ends(&evs)[1].text.trim()));
}

#[test]
fn a_turn_is_interrupted_only_while_it_works() {
    let mut t = chat();
    assert!(!t.can_interrupt(), "no turn");
    t.begin();
    assert!(!t.can_interrupt(), "the CLI has not begun with it");
    let mut asked = None;
    for ev in fixture("deny") {
        let ends = matches!(ev, CliEvent::Result { .. });
        for ev in told(&mut t, vec![ev]).events {
            match ev {
                DriverEvent::Opened { .. } => assert!(t.can_interrupt()),
                DriverEvent::Ask(a) => asked = Some(a.id),
                _ => {}
            }
        }
        if let Some(id) = asked.take() {
            assert!(t.can_interrupt(), "it waits for an answer");
            t.close_ask(id, false);
            assert!(t.can_interrupt());
        }
        assert!(!ends || !t.can_interrupt(), "the turn is over");
    }
}

/// The end of a long output says how the command went; a file's lines are kept from the first on.
#[test]
fn a_command_keeps_the_end_of_a_long_output_and_a_read_its_start() {
    let long = format!("FIRST\n{}LAST", "line\n".repeat(2000));
    let kept = |name: &str| {
        let call = json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "t", "name": name, "input": {}}]}});
        let result = json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t", "content": long}]}});
        let mut t = chat();
        t.begin();
        let lines = [call, result].map(|l| l.to_string());
        let out = told(&mut t, lines.iter().flat_map(|l| parse_line(l)).collect());
        let end = out.events.into_iter().find_map(|e| match e {
            DriverEvent::ToolEnd(end) => Some(end.output),
            _ => None,
        });
        end.unwrap()
    };
    let (ran, read) = (kept("Bash"), kept("Read"));
    assert!(ran.len() <= 4096 && read.len() <= 4096);
    assert!(ran.starts_with("FIRST\n") && ran.ends_with("LAST"), "{ran}");
    assert_eq!(ran.matches("\n[truncated by clerse]\n").count(), 1);
    assert!(read.starts_with("FIRST\n") && read.ends_with("\n[truncated by clerse]"));
}
