use super::command::unlisted_tools;
use super::parser::{AskLine, CliEvent, classify, parse_line};
use super::process::Live;
use super::translate::{Out, Translator};
use crate::drivers::event::{AgentLine, CommandsLine, Compacting, DriverEvent, End, Said, TurnEnd};
use crate::execution::pool::Pool;
use crate::execution::turn::per_turn_cost;
use clerse_protocol::{Allow, EndReason, RuleSource, ToolKind};
use serde_json::{Value, json};
use std::process::Stdio;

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

fn raw(name: &str) -> Vec<Value> {
    fixture_text(name)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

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
    let evs = fixture("plan_tasks");
    let Some(CliEvent::Init { tools, .. }) = evs.first() else {
        panic!("init first")
    };
    assert!(tools.iter().any(|t| t == "TaskCreate"), "{tools:?}");
    assert!(unlisted_tools(tools).is_empty(), "{tools:?}");
    let mut more = tools.clone();
    more.push("mcp__x__y".into());
    more.push("mcp__clerse__spawn_agent".into());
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
    let micros_of = |name| -> Vec<i64> {
        turn_costs(&fixture(name))
            .into_iter()
            .map(|c| micros(c.unwrap()))
            .collect()
    };
    assert_eq!(micros_of("resume"), [1051]);
    assert_eq!(micros_of("session_resumed"), [816]);
    assert_eq!(micros_of("multiturn"), [5261, 1047]);
    assert_eq!(micros_of("tasks_btw"), [3601]);
    assert_eq!(micros_of("subagent"), [11148]);
    assert_eq!(micros_of("subagent_forwarded"), [6773]);
    assert_eq!(micros_of("agent_nested"), [9774]);
    assert_eq!(micros_of("agent_background"), [2849, 2097, 0]);
}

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
        (true, Some(403), ApiError),
        (true, Some(500), ApiError),
        (true, None, CliError),
    ] {
        assert_eq!(classify(err, st, "Some words"), want, "{err} {st:?}");
    }
}

#[test]
fn a_login_that_is_not_there_is_an_auth_end() {
    let said = "Not logged in \u{b7} Please run /login";
    let events = told_all("not_logged_in");
    let End::Failed {
        reason: EndReason::Auth,
        api_status: None,
        message,
        ..
    } = &turn_ends(&events)[0].end
    else {
        panic!("{events:?}")
    };
    assert_eq!(message, said, "its own text is kept");
}

#[test]
fn api_error_fixture_maps_to_the_api_error_end() {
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
    assert!(
        !evs.iter()
            .any(|e| matches!(e, CliEvent::AssistantText(_) | CliEvent::TextDelta(_)))
    );
}

#[test]
fn a_btw_result_counts_the_denials_the_cli_recorded() {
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
    for (name, mode) in [
        ("mode_auto", "auto"),
        ("mode_plan", "plan"),
        ("session_fresh", "default"),
        ("tasks_btw", "default"),
    ] {
        assert_eq!(inits(&raw(name), "permissionMode"), [mode], "{name}");
    }
    let evs = fixture("mode_auto");
    assert_eq!(tool_uses(&evs), ["Write", "Bash"]);
    assert_eq!(asks(&evs), 0);
    assert_eq!(result_text(&evs), "DONE");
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
        assert!(result_text(&evs).starts_with(&format!("Current model: `{label}`")));
        assert_eq!(costs(&evs), [0.0], "{name}");
        let result = raw(&name).pop().unwrap();
        assert_eq!(result["local_command"], "model", "{name}");
    }
    let turn = fixture("model_fable_turn");
    assert_eq!(result_text(&turn), "OK");
    let models: Vec<Value> = raw("model_fable_turn")
        .into_iter()
        .filter(|v| v["type"] == "assistant")
        .map(|v| v["message"]["model"].clone())
        .collect();
    assert_eq!(models, ["claude-fable-5-2"]);
}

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
    assert_eq!((results[2].0, results[2].1), ("NONE", Some(ids[1])));
    assert_eq!(micros(results[0].2.unwrap()), 4390);
    assert_eq!(micros(results[2].2.unwrap()), 4414);
}

#[test]
fn a_resumed_fork_remembers_and_a_fresh_session_does_not() {
    let resumed = fixture("session_resumed");
    let clear_first = inits(&raw("session_clear"), "session_id")[0].clone();
    assert_ne!(
        inits(&raw("session_resumed"), "session_id")[0],
        &clear_first
    );
    assert_eq!(result_text(&resumed), "PINEAPPLE");
    assert_eq!(result_text(&fixture("session_fresh")), "NONE");
    let source = costs(&fixture("session_clear"))[0];
    let total = costs(&resumed)[0];
    assert_eq!((micros(source), micros(total)), (4390, 5206));
    assert_eq!(
        micros(per_turn_cost(None, Some(total), Some(source)).unwrap()),
        816
    );
    let chat = costs(&fixture("tasks_chat"))[0];
    let btw = costs(&fixture("tasks_btw"))[0];
    assert_eq!((micros(chat), micros(btw)), (6917, 3601));
}

#[test]
fn resuming_in_place_keeps_the_session_id_and_remembers_across_turns() {
    let names = [
        "resume_in_place_1",
        "resume_in_place_2",
        "resume_in_place_3",
        "resume_in_place_4",
    ];
    let first_id = inits(&raw(names[0]), "session_id")[0].clone();
    for name in &names[1..] {
        assert_eq!(inits(&raw(name), "session_id")[0], &first_id, "{name}");
    }
    assert_eq!(result_text(&fixture(names[0])), "OK");
    assert_eq!(result_text(&fixture(names[1])), "OK");
    let ev3 = fixture(names[2]);
    let step3 = result_text(&ev3);
    assert!(
        step3.contains("PINEAPPLE") && step3.contains("BANANA"),
        "{step3}"
    );
    let ev4 = fixture(names[3]);
    let step4 = result_text(&ev4);
    assert!(
        step4.contains("PINEAPPLE") && step4.contains("BANANA") && step4.contains("CHERRY"),
        "{step4}"
    );
    let totals: Vec<i64> = names
        .iter()
        .map(|n| micros(costs(&fixture(n))[0]))
        .collect();
    let turns: Vec<i64> = names
        .iter()
        .map(|n| micros(turn_costs(&fixture(n))[0].unwrap()))
        .collect();
    assert_eq!(totals, [4436, 4674, 6051, 6415]);
    assert_eq!(turns, [4436, 238, 1377, 364]);
}

#[test]
fn a_session_goes_on_after_a_stopped_and_after_a_killed_reply() {
    let [stop, kill] = ["resume_after_stop", "resume_after_kill"];
    let session = |name| inits(&raw(name), "session_id")[0].clone();
    assert_eq!(session(stop), session(kill));
    assert_eq!(result_text(&fixture(stop)), "PINEAPPLE\nforty-two");
    let after_kill = fixture(kill);
    let said = result_text(&after_kill);
    assert!(
        said.contains("PINEAPPLE") && said.contains("January 1990"),
        "{said}"
    );
}

#[test]
fn a_recorded_compaction_has_its_place_and_both_sizes() {
    let told = told_all("compact");
    let is_end = |e: &&DriverEvent| matches!(e, DriverEvent::TurnEnd(_));
    let compactions: Vec<(usize, Compacting)> = (told.iter().enumerate())
        .filter_map(|(at, e)| match e {
            DriverEvent::Compaction(now) => Some((told[..at].iter().filter(is_end).count(), *now)),
            _ => None,
        })
        .collect();
    let done = |before, after| Compacting::Done { before, after };
    assert_eq!(
        compactions,
        [
            (4, Compacting::Began),
            (4, done(None, None)),
            (4, done(Some(24_981), Some(7511))),
        ]
    );
    let sessions = raw("compact");
    let sessions = inits(&sessions, "session_id");
    assert!(sessions.iter().all(|id| *id == sessions[0]), "{sessions:?}");
}

const COMPACTED: &str = "e15926bc-9671-48fe-ae1b-a3b63ee56f0c";

fn resume_points(events: &[DriverEvent]) -> Vec<&str> {
    let points = events.iter().filter_map(|e| match e {
        DriverEvent::ResumeAt(at) => Some(at.as_str()),
        _ => None,
    });
    points.collect()
}

#[test]
fn a_recorded_compaction_is_resumed_at_its_compacted_line_and_other_turns_at_their_messages() {
    let told = told_all("compact");
    let turns: Vec<Vec<&str>> = told
        .split_inclusive(|e| matches!(e, DriverEvent::TurnEnd(_)))
        .map(resume_points)
        .collect();
    let lines = raw("compact");
    let mut messages: Vec<Vec<&str>> = lines
        .split_inclusive(|v| v["type"] == "result")
        .map(|turn| {
            let said = turn.iter().filter(|v| v["type"] == "assistant");
            said.map(|v| v["uuid"].as_str().unwrap()).collect()
        })
        .collect();
    assert_eq!(messages[4], [""; 0], "a compaction prints no message");
    messages[4] = vec![COMPACTED];
    assert_eq!(turns, messages);
}

#[test]
fn only_the_compacted_line_after_a_boundary_of_the_same_turn_is_a_place_to_resume() {
    let lines = raw("compact");
    let of = |field: &str, value: &str| lines.iter().find(|v| v[field] == value).unwrap().clone();
    let (init, boundary) = (of("subtype", "init"), of("subtype", "compact_boundary"));
    let (success, compacted) = (of("compact_result", "success"), of("uuid", COMPACTED));
    let (message, result) = (of("type", "assistant"), of("local_command", "compact"));
    let but = |line: &Value, pointer: &str, value: Value| {
        let mut line = line.clone();
        *line.pointer_mut(pointer).unwrap() = value;
        line
    };
    let words = "/message/content";
    let text = compacted.pointer(words).unwrap();
    let other = "<local-command-stdout>Current model: `Haiku 5.5`</local-command-stdout>";
    let block = json!([{"type": "text", "text": text}]);
    let tool = json!([{"type": "tool_result", "tool_use_id": "t1", "content": text}]);
    let failed = but(&success, "/compact_result", "failed".into());
    let of_another = but(&compacted, words, other.into());
    let by_a_person = but(&compacted, words, block);
    let by_a_tool = but(&compacted, words, tool);
    let not_replayed = but(&compacted, "/isReplay", false.into());
    let of_an_agent = but(&compacted, "/parent_tool_use_id", "t1".into());
    let mut own_result = result.clone();
    own_result["origin"] = json!({"kind": "task-notification"});
    let message_at = message["uuid"].as_str().unwrap();

    let cases: [(&str, Vec<&Value>, &[&str]); 12] = [
        ("compact", vec![&init, &boundary, &compacted], &[COMPACTED]),
        (
            "a message after it",
            vec![&init, &boundary, &compacted, &message],
            &[COMPACTED, message_at],
        ),
        (
            "in the middle of a reply",
            vec![&init, &boundary, &message],
            &[message_at],
        ),
        ("no boundary", vec![&init, &success, &compacted], &[]),
        (
            "the boundary of the turn before",
            vec![&init, &boundary, &result, &init, &compacted],
            &[],
        ),
        (
            "the boundary of a turn of the CLI's own",
            vec![&init, &boundary, &own_result, &init, &compacted],
            &[],
        ),
        ("failed", vec![&failed, &init, &compacted], &[]),
        ("another command", vec![&init, &boundary, &of_another], &[]),
        (
            "not from the CLI",
            vec![&init, &boundary, &not_replayed],
            &[],
        ),
        ("a person", vec![&init, &boundary, &by_a_person], &[]),
        ("a tool", vec![&init, &boundary, &by_a_tool], &[]),
        ("an agent", vec![&init, &boundary, &of_an_agent], &[]),
    ];
    for (name, lines, want) in cases {
        let (mut t, mut out) = (chat(), Out::default());
        t.begin();
        for line in lines {
            if t.idle() {
                t.begin();
            }
            for ev in parse_line(&line.to_string()) {
                t.push(ev, &mut out);
            }
        }
        assert_eq!(resume_points(&Vec::from(out.events)), want, "{name}");
    }
}

#[test]
fn task_tools_are_never_asked_under_the_daemons_flags() {
    let chat = fixture("tasks_chat");
    assert_eq!(tool_uses(&chat), ["ToolSearch", "TaskCreate", "TaskUpdate"]);
    assert_eq!(asks(&chat), 0);
    let btw = fixture("tasks_btw");
    assert_eq!(tool_uses(&btw), ["ToolSearch", "TaskUpdate"]);
    assert_eq!(asks(&btw), 0);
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

fn told_all(name: &str) -> Vec<DriverEvent> {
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
        if name == "agent_nested_ask"
            && let Some(DriverEvent::Ask(ask)) = out.events.back()
        {
            t.close_ask(ask.id, true);
        }
        sent = !over
            || match name {
                "tasks_chat"
                | "agent_background"
                | "agent_nested_ask"
                | "interrupt_agents"
                | "moved_to_background"
                | "usage_limit" => true,
                "own_turn_interrupted" => !own,
                "own_turn_first" => own,
                _ => false,
            };
    }
    out.events.into()
}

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
                DriverEvent::Filled(_) | DriverEvent::ToolComing(_) => return None,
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
                DriverEvent::SelfTurn => "self-turn",
                DriverEvent::ToolOutput { .. } => "output",
                DriverEvent::AskGone(_) => "ask gone",
                DriverEvent::PhoneAnswered(_) => "phone answered",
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

const TOLD: [(&str, &str); 52] = [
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
        "compact",
        "opened model start text end completed opened model start text end completed \
         opened model start text end completed opened model start text end completed \
         compact opened model compact completed opened model thinking end start text end completed \
         opened model start text end completed",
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
    ("resume_after_kill", "opened model start text end completed"),
    ("resume_after_stop", "opened model start text end completed"),
    ("resume_in_place_1", "opened model start text end completed"),
    ("resume_in_place_2", "opened model start text end completed"),
    ("resume_in_place_3", "opened model start text end completed"),
    ("resume_in_place_4", "opened model start text end completed"),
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
    ("usage_limit", "opened model error context"),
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
        let mut lines = raw(name);
        if *name == "moved_to_background" {
            let over = lines.iter().position(|v| v["type"] == "result").unwrap();
            lines.truncate(over);
        }
        let last_init = |lines: &[Value]| {
            let init = lines.iter().rposition(|v| v["subtype"] == "init");
            init.unwrap()
        };
        if *name == "agent_background" {
            lines.truncate(last_init(&lines));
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
        ..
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
            message: "claude reported an error".into(),
            log: Some("claude reported an error".into()),
        }
    );
}

#[test]
fn an_error_without_a_text_is_logged_and_the_words_of_claude_are_not() {
    for (text, why) in [
        ("", Some("claude reported an error")),
        ("Quittenbaum", None),
    ] {
        let mut t = chat();
        t.begin();
        let line = json!({ "type": "result", "subtype": "error_during_execution",
            "is_error": true, "result": text });
        crate::log::take_said();
        let evs: Vec<_> = told(&mut t, parse_line(&line.to_string())).events.into();
        let End::Failed { log, .. } = &turn_ends(&evs)[0].end else {
            panic!("{evs:?}")
        };
        assert_eq!(log.as_deref(), why);
        assert_eq!(crate::log::take_said(), [""; 0]);
    }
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
fn a_reached_limit_ends_the_turn_and_is_shown_as_used_up() {
    let events = told_all("usage_limit");
    let ends = turn_ends(&events);
    assert_eq!(ends.len(), 1);
    let End::Failed {
        reason: EndReason::RateLimited,
        api_status: Some(429),
        message,
        ..
    } = &ends[0].end
    else {
        panic!("{events:?}")
    };
    assert_eq!(
        message,
        "You've hit your 5-hour limit \u{b7} resets 8am (UTC)"
    );
    let limits = events.iter().find_map(|e| match e {
        DriverEvent::Limits(windows) => Some(windows),
        _ => None,
    });
    let used: Vec<_> = (limits.unwrap().iter())
        .map(|w| (w.id.as_str(), w.used))
        .collect();
    assert_eq!(used, [("five_hour", 1.0), ("seven_day", 0.5)]);
}

#[test]
fn thinking_is_told_once_and_each_stretch_ends() {
    let mut t = chat();
    t.begin();
    let evs = vec![
        CliEvent::ThinkingStart,
        CliEvent::ThinkingDelta("a".into()),
        CliEvent::ThinkingDelta("b".into()),
        CliEvent::ThinkingStart,
        CliEvent::ThinkingDelta("c".into()),
        CliEvent::AssistantThinking("c".into()),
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
        (
            json!({"suppress_always_allow_rule": "for this command"}),
            vec![lasting],
        ),
        (json!({"suppress_always_allow_rule": 1}), vec![lasting]),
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
        json!({"decision_reason_type": "other", "suppress_always_allow_rule": null}),
        json!({"decision_reason_type": "someday"}),
    ] {
        assert_eq!(ask(&why), (Allow::Always, vec![]), "{why}");
    }
}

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
        response: Ok(serde_json::json!({"totalTokens": 5, "maxTokens": 10})),
    };
    let mut t = chat();
    t.begin();
    let first = asked(&told(&mut t, fixture("resume")), "get_context_usage");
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
        response: Ok(response),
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
    let mut t = chat();
    let (to, mut usage) = oneshot::channel();
    let (_, about_usage) = id(t.ask(Question::Usage(to)));
    told(&mut t, vec![answer(about_usage, sizes())]);
    assert_eq!(usage.try_recv(), Err(oneshot::error::TryRecvError::Closed));
}

#[test]
fn a_context_answer_without_sizes_ends_the_wait_with_nothing() {
    for response in [
        Err("no session".to_owned()),
        Ok(serde_json::json!({"totalTokens": 5, "maxTokens": 0})),
        Ok(serde_json::json!({"maxTokens": 10})),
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
    let mut t = chat();
    t.begin();
    told(&mut t, fixture("resume"));
    let out = told(&mut t, fixture("bg_idle"));
    assert!(out.interrupt, "it is ended as soon as it begins");
    assert_eq!(in_short(&Vec::from(out.events)), "agent own turn", "once");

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

    let evs = Vec::from(
        told(
            &mut t,
            vec![
                CliEvent::RateLimit(vec![]),
                CliEvent::CommandsChanged(vec![]),
                CliEvent::TaskUpdated {
                    task_id: "b1".into(),
                    status: Some("completed".into()),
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
    told(&mut t, fixture("resume"));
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
            DriverEvent::ToolEnd(end) => Some(end),
            _ => None,
        });
        let end = end.unwrap();
        assert_eq!(end.whole.as_ref(), Some(&long));
        end.output
    };
    let (ran, read) = (kept("Bash"), kept("Read"));
    assert!(ran.len() <= 4096 && read.len() <= 4096);
    assert!(ran.starts_with("FIRST\n") && ran.ends_with("LAST"), "{ran}");
    assert_eq!(ran.matches("\n[truncated by clerse]\n").count(), 1);
    assert!(read.starts_with("FIRST\n") && read.ends_with("\n[truncated by clerse]"));
}

#[test]
fn a_call_is_told_when_claude_begins_to_write_it() {
    let text = fixture_text("allow");
    let lines: Vec<&str> = text.lines().collect();
    let told = |lines: &[&str]| {
        let (mut t, mut out) = (Translator::new(false), Out::default());
        t.begin();
        for ev in lines.iter().flat_map(|l| parse_line(l)) {
            t.push(ev, &mut out);
        }
        let calls = out.events.into_iter().filter_map(|e| match e {
            DriverEvent::ToolComing(None) => Some("none".to_owned()),
            DriverEvent::ToolComing(Some(t)) => Some(format!("{} {}", t.name, t.input)),
            DriverEvent::ToolStart(t) => Some(format!("whole {}", t.input)),
            _ => None,
        });
        calls.collect::<Vec<_>>()
    };
    let all = told(&lines);
    let whole = r#"whole {"command":"echo clerse-ok","description":"Echo clerse-ok"}"#;
    assert_eq!(
        all[..4],
        [
            "Bash {}",
            r#"Bash {"command":"echo clerse-ok"}"#,
            &whole.replace("whole", "Bash"),
            whole,
        ]
    );
    let start = |l: &&str| l.contains(r#""message_start""#);
    let first = lines.iter().position(start).unwrap();
    let call = lines
        .iter()
        .position(|l| l.contains("input_json_delta"))
        .unwrap();
    let mut again = lines[..=call].to_vec();
    again.push(lines[first]);
    assert_eq!(
        told(&again),
        ["Bash {}", "none"],
        "the message is begun anew"
    );
}

fn process(script: &str) -> Live {
    let mut cmd = tokio::process::Command::new("sh");
    cmd.args(["-c", script]).process_group(0);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    Live::spawn(cmd.stderr(Stdio::piped())).unwrap()
}

#[tokio::test]
async fn a_process_that_ended_by_itself_counts_as_ended_before_we_let_go_of_it() {
    let mut waited = process("exit 0");
    waited.child.wait().await.unwrap();
    assert!(waited.life().has_ended());

    let mut looked_at = process("exit 0");
    let limit = std::time::Duration::from_secs(10);
    let exited = async {
        while !looked_at.exited() {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(limit, exited).await.unwrap();
    assert!(looked_at.life().has_ended());
}

#[tokio::test]
async fn a_session_whose_old_process_has_an_unknown_end_is_copied_and_not_waited_for() {
    let pool = Pool::default();
    let lost = process("exit 0");
    let pid = lost.pid().unwrap().cast_signed();
    pool.writes("lost", lost.life());
    // SAFETY: a child of ours; without a place for its status none is written.
    let taken = unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
    assert_eq!(taken, pid);
    drop(lost);

    let outside = process("exit 0");
    pool.writes("outside", outside.life());
    std::thread::spawn(|| drop(outside)).join().unwrap();

    pool.writes("another", process("exit 0").life());
    let limit = std::time::Duration::from_secs(10);
    for session in ["lost", "outside"] {
        let alone = tokio::time::timeout(limit, pool.alone(session, |tip| tip == 1)).await;
        assert_eq!(alone, Ok(false), "{session}");
    }
}

fn is_reaped(pid: Option<u32>) -> bool {
    let asks = format!("kill -0 {} 2> /dev/null", pid.unwrap());
    let asked = std::process::Command::new("sh")
        .args(["-c", &asks])
        .status();
    !asked.unwrap().success()
}

#[tokio::test]
async fn a_process_counts_as_ended_only_when_the_system_has_taken_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("gate");
    let held = process(&format!(
        "cat > /dev/null; until [ -e '{}' ]; do :; done",
        gate.display()
    ));
    let (life, pid) = (held.life().clone(), held.pid());
    let closing = tokio::spawn(held.close());
    let early = std::time::Duration::from_millis(300);
    let ended = tokio::time::timeout(early, life.surely_ended()).await;
    assert!(ended.is_err() && !life.has_ended() && !is_reaped(pid));
    std::fs::write(&gate, "").unwrap();
    let limit = std::time::Duration::from_secs(10);
    let ended = tokio::time::timeout(limit, life.surely_ended()).await;
    assert!(ended == Ok(true) && is_reaped(pid));
    let closed = tokio::time::timeout(limit, closing).await;
    closed.expect("it is closed in time").unwrap();

    let dropped = process("exec tail -f /dev/null");
    let (life, pid) = (dropped.life().clone(), dropped.pid());
    drop(dropped);
    assert!(!life.has_ended() && !is_reaped(pid));
    let ended = tokio::time::timeout(limit, life.surely_ended()).await;
    assert!(ended == Ok(true) && is_reaped(pid));
}

#[tokio::test]
async fn a_process_that_is_being_closed_counts_as_told_to_end() {
    let live = process("exec tail -f /dev/null");
    let life = live.life().clone();
    assert!(!life.is_told_to_end());
    let closing = tokio::spawn(live.close());
    tokio::task::yield_now().await;
    assert!(life.is_told_to_end() && !life.has_ended());
    closing.abort();
    let limit = std::time::Duration::from_secs(10);
    let ended = tokio::time::timeout(limit, life.surely_ended()).await;
    assert_eq!(ended, Ok(true), "the system has taken it back");
}
