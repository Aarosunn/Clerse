//! Tests that read recorded `fixtures/claude/*.ndjson` and span the parser and the turn logic.

use super::command::unlisted_tools;
use super::parser::{CliEvent, parse_line};
use super::turn::{classify, per_turn_cost};
use clerse_protocol::EndReason;

fn fixture(name: &str) -> Vec<CliEvent> {
    let path = format!(
        "{}/../../fixtures/claude/{name}.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .flat_map(parse_line)
        .collect()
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
    let first = per_turn_cost(Some(totals[0]), 0.0).unwrap();
    let second = per_turn_cost(Some(totals[1]), totals[0]).unwrap();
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
    let turn = per_turn_cost(Some(resumed), base).unwrap();
    assert!(turn > 0.0 && turn < resumed);
    assert!((turn + base - resumed).abs() < 1e-12);

    assert_eq!(per_turn_cost(None, 1.0), None);
    assert_eq!(per_turn_cost(Some(1.0), 2.0), Some(0.0), "never negative");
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
        (true, Some(403), Auth),
        (true, Some(500), ApiError),
        (true, None, CliError),
    ] {
        assert_eq!(classify(err, st), want, "{err} {st:?}");
    }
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
    assert_eq!(classify(true, Some(404)), EndReason::ApiError);
    // The synthetic assistant line carries the same text: it is not reply text.
    assert!(
        !evs.iter()
            .any(|e| matches!(e, CliEvent::AssistantText(_) | CliEvent::TextDelta(_)))
    );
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
