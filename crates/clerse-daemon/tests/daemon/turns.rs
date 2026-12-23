//! Turns: send, stream, errors, model and effort, context usage, concurrent turns, streaming
//! writes.

use crate::harness::{
    Client, Env, ask_line, assistant_text_line, delta_line, init_line, last_stdin, result_line,
    setting, text_start_line, tool_result_line, tool_use_line, wire_code,
};
use clerse_protocol::{EndReason, ErrorCode, Event, Node, NodeStatus, Outcome, Response, Role};
use serde_json::{Value, json};
use std::time::Duration;

#[tokio::test]
async fn turn_streams_deltas_and_persists_done_node() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call(
            "turn.send",
            json!({"node_id": root, "prompt": "say clerse-ok"}),
        )
        .await;
    assert_eq!(
        started["user_node"]["id"], root,
        "draft is filled, not duplicated"
    );
    let aid = started["assistant_node"]["id"].as_i64().unwrap();

    let mut text = String::new();
    let (mut ev_started, mut ev_finished) = (None, None);
    loop {
        match c.wait_event(|_| true).await {
            Event::AssistantDelta {
                node_id, text: t, ..
            } if node_id == aid => text.push_str(&t),
            Event::ToolUse {
                name, started_at, ..
            } => {
                assert_eq!(name, "Bash");
                ev_started = started_at;
            }
            Event::ToolResult { finished_at, .. } => ev_finished = finished_at,
            Event::Result { node_id, .. } if node_id == aid => break,
            _ => {}
        }
    }
    assert_eq!(text, "clerse-ok");

    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.len(), 2);
    let (u, a) = (&nodes[0], &nodes[1]);
    assert_eq!(
        (u.role, u.status, u.content.text.as_str()),
        (Role::User, NodeStatus::Done, "say clerse-ok")
    );
    assert_eq!(
        (a.role, a.status, a.parent_id),
        (Role::Assistant, NodeStatus::Done, Some(root))
    );
    assert_eq!(a.content.text, "clerse-ok");
    assert_eq!(a.content.end, Some(EndReason::Completed));
    assert!(a.claude_session_id.as_deref().unwrap().starts_with("fake-"));
    assert_eq!(a.content.model.as_deref(), Some("claude-haiku-5-5"));
    assert!(a.content.cost_usd.unwrap() > 0.0);
    assert_eq!(a.content.tools[0].result.as_deref(), Some("clerse-ok"));
    // Timing comes from the daemon clock: tool started <= finished, turn ended after it began.
    let t = &a.content.tools[0];
    let (ts, tf) = (t.started_at.unwrap(), t.finished_at.unwrap());
    let end = a.content.finished_at.unwrap();
    assert!(a.created_at <= ts && ts <= tf && tf <= end, "{a:?}");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!(end <= now);
    assert_eq!(
        (ev_started, ev_finished),
        (Some(ts), Some(tf)),
        "events carry the stored times"
    );
    let first_stdin = env
        .log()
        .lines()
        .find(|l| l.starts_with("stdin "))
        .unwrap()
        .to_owned();
    let msg: Value = serde_json::from_str(&first_stdin["stdin ".len()..]).unwrap();
    assert_eq!(
        msg,
        json!({"type": "user", "message": {"role": "user", "content": "say clerse-ok"}})
    );
}

#[tokio::test]
async fn second_turn_while_running_is_busy() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    // The same chat (the running reply): busy. Another chat is allowed (see the ADR 0008 tests).
    let busy = c
        .try_call("turn.send", json!({"node_id": req.node_id, "prompt": "hi"}))
        .await;
    assert_eq!(busy.unwrap_err().0, "busy");
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
}

#[tokio::test]
async fn bad_input_is_rejected() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let ws = c
        .try_call("turn.send", json!({"node_id": root, "prompt": "  \n\t"}))
        .await;
    assert_eq!(ws.unwrap_err().0, "bad_request");
    let missing = c
        .try_call("turn.send", json!({"node_id": 999, "prompt": "hi"}))
        .await;
    assert_eq!(missing.unwrap_err().0, "not_found");
    // Busy flag released after rejections: a real turn still works.
    c.turn(root, "ok").await;

    let junk = c.raw("this is not json\n").await;
    assert!(
        matches!(junk, Response { id: 0, outcome: Outcome::Error(e) } if e.code == ErrorCode::BadRequest)
    );
    let unknown = c.raw("{\"id\":42,\"method\":\"nope\"}\n").await;
    assert!(matches!(
        unknown,
        Response {
            id: 42,
            outcome: Outcome::Error(_)
        }
    ));
}

#[tokio::test]
async fn spawn_failure_errors_node_and_next_turn_replays_history() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let good = c.turn(root, "remember 42").await;

    let bogus = env.dir.path().join("no-such-claude");
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": bogus}),
    )
    .await;
    let started = c
        .call("turn.send", json!({"node_id": good, "prompt": "and then?"}))
        .await;
    let bad = started["assistant_node"]["id"].as_i64().unwrap();
    let ev = c.wait_event(|e| matches!(e, Event::Error { .. })).await;
    assert!(
        matches!(&ev, Event::Error { node_id: Some(n), message, .. } if *n == bad && message.contains("failed to start")),
        "{ev:?}"
    );
    let n = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == bad)
        .unwrap();
    assert_eq!(n.status, NodeStatus::Error);
    assert!(n.content.finished_at.unwrap() >= n.created_at);
    assert_eq!(n.content.end, Some(EndReason::SpawnFailed));
    assert!(matches!(
        ev,
        Event::Error {
            reason: Some(EndReason::SpawnFailed),
            ..
        }
    ));

    // Continuing from the errored node: no session to resume, so the history is replayed as text.
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": ""}),
    )
    .await;
    c.turn(bad, "retry").await;
    let log = env.log();
    let argv = log.lines().rfind(|l| l.starts_with("argv ")).unwrap();
    assert!(!argv.contains("--resume"), "{argv}");
    let prompt = log
        .lines()
        .rfind(|l| l.starts_with("stdin ") && !l.contains("get_context_usage"))
        .unwrap();
    for part in [
        "Earlier conversation",
        "User: remember 42",
        "Assistant:\\n[tool] ran: ",
        "clerse-ok",
        "User: and then?",
        "retry",
    ] {
        assert!(prompt.contains(part), "missing {part:?} in {prompt}");
    }
}

#[tokio::test]
async fn send_from_a_non_draft_user_node_is_rejected() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await; // root is now a done user node
    let err = c
        .try_call("turn.send", json!({"node_id": root, "prompt": "again"}))
        .await
        .unwrap_err();
    assert_eq!(err.0, "bad_request");
    assert!(err.1.contains("assistant reply or a draft"), "{err:?}");
    assert_eq!(c.nodes(pid).await.len(), 2); // nothing was created
}

#[tokio::test]
async fn text_tool_text_is_joined_with_a_blank_line() {
    let env = Env::synthetic(&[
        init_line(),
        text_start_line(),
        delta_line("Hello"),
        assistant_text_line("Hello"),
        tool_use_line("t1"),
        tool_result_line("t1"),
        text_start_line(),
        delta_line("Wor"),
        delta_line("ld"),
        assistant_text_line("World"),
        result_line("World"),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let aid = c.turn(root, "go").await;
    // `turn` discarded the events; replay from the stored node instead, and compare to the
    // delta stream of a second turn.
    let stored = c.nodes(pid).await.pop().unwrap().content;
    assert_eq!(stored.text, "Hello\n\nWorld");
    // The call is stored and sent with its place: after "Hello", before the rest.
    assert_eq!(stored.tools[0].text_offset, Some(5));

    let placed = std::cell::Cell::new(None);
    let deltas = std::cell::RefCell::new(String::new());
    let started = c
        .call("turn.send", json!({"node_id": aid, "prompt": "again"}))
        .await;
    let a2 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| {
        if let Event::AssistantDelta { text, .. } = e {
            deltas.borrow_mut().push_str(text);
        }
        if let Event::ToolUse { text_offset, .. } = e {
            placed.set(*text_offset);
        }
        matches!(e, Event::Result { node_id, .. } if *node_id == a2)
    })
    .await;
    assert_eq!(deltas.into_inner(), "Hello\n\nWorld");
    assert_eq!(placed.get(), Some(5));
}

#[tokio::test]
async fn crash_without_result_errors_the_node_with_stderr_tail() {
    let env = Env::synthetic(&[init_line(), text_start_line(), delta_line("partial")]).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    let ev = c.wait_event(|e| matches!(e, Event::Error { .. })).await;
    let Event::Error {
        node_id,
        message,
        reason,
    } = ev
    else {
        unreachable!()
    };
    assert_eq!(node_id, Some(aid));
    assert!(
        message.contains("exited without a result") && message.contains("fixture ended"),
        "{message}"
    );
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Error);
    assert_eq!(a.content.error.as_deref(), Some(message.as_str()));
    assert_eq!(a.content.text, "partial");
    assert!(a.content.finished_at.unwrap() >= a.created_at);
    assert_eq!(a.content.end, Some(EndReason::Crashed));
    assert_eq!(reason, Some(EndReason::Crashed));
}

/// `project_activity` reaches every connection, subscribed or not: a Hub that never loaded a
/// workspace's nodes still sees its turn start (the reply's `created_at`) and end (`null`). It
/// goes out when the value changes, not for every node event of the turn in between.
#[tokio::test]
async fn a_running_turn_is_announced_to_every_connection() {
    let env = Env::synthetic(&[
        init_line(),
        text_start_line(),
        delta_line("ok"),
        result_line("ok"),
    ])
    .await;
    let mut watcher = env.client().await; // never subscribes
    let mut a = env.client().await;
    let (pid, root) = a.setup(&env.proj()).await;
    let aid = a.turn(root, "hi").await;
    let started = a.nodes(pid).await.into_iter().find(|n| n.id == aid);
    let activity = |e: &Event| matches!(e, Event::ProjectActivity { .. });
    assert_eq!(
        watcher.wait_event(activity).await,
        Event::ProjectActivity {
            project_id: pid,
            running_since: Some(started.unwrap().created_at),
        }
    );
    assert_eq!(
        watcher.wait_event(activity).await,
        Event::ProjectActivity {
            project_id: pid,
            running_since: None,
        }
    );
}

#[tokio::test]
async fn error_result_with_api_status_is_typed() {
    // Synthetic: no recorded fixture has an error result yet (shape UNVERIFIED against the real CLI).
    let err = json!({"type":"result","is_error":true,"result":"Overloaded","session_id":"s",
        "api_error_status":529})
    .to_string();
    let env = Env::synthetic(&[init_line(), err]).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let ev = c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert!(
        matches!(
            ev,
            Event::Result {
                is_error: true,
                reason: Some(EndReason::Overloaded),
                ..
            }
        ),
        "{ev:?}"
    );
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Error);
    assert_eq!(a.content.end, Some(EndReason::Overloaded));
    assert_eq!(a.content.api_status, Some(529));
    assert_eq!(a.content.error.as_deref(), Some("Overloaded"));
}

#[tokio::test]
async fn recorded_bad_model_result_is_an_api_error() {
    // Real recording (`--model no-such-model`): result `subtype:"success"` yet `is_error:true`,
    // `api_error_status` 404. Only the status, not the subtype, decides the end reason.
    let env = Env::new("api_error").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let ev = c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert!(
        matches!(
            ev,
            Event::Result {
                is_error: true,
                reason: Some(EndReason::ApiError),
                ..
            }
        ),
        "{ev:?}"
    );
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Error);
    assert_eq!(a.content.end, Some(EndReason::ApiError));
    assert_eq!(a.content.api_status, Some(404));
    assert!(a.content.error.unwrap().contains("no-such-model"));
    assert_eq!(a.content.text, "", "the error is not also the reply text");
}

#[tokio::test]
async fn model_and_effort_ride_the_turn_and_are_kept_on_the_user_node() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let (u2, a2) = c
        .turn_with(a1, "second", json!({"model": "opus", "effort": "high"}))
        .await;
    // One argv line holds the fork and both choices.
    let line = env.argv(1);
    for want in [
        "--resume",
        "--fork-session",
        "--model opus",
        "--effort high",
    ] {
        assert!(line.contains(want), "{want} missing in {line}");
    }
    assert!(!env.argv(0).contains("--effort"), "no choice, no flag");
    let check = |nodes: &[Node]| {
        let u = nodes.iter().find(|n| n.id == u2).unwrap();
        assert_eq!(u.content.model.as_deref(), Some("opus"));
        assert_eq!(u.content.effort.as_deref(), Some("high"));
        let a = nodes.iter().find(|n| n.id == a2).unwrap();
        assert_ne!(
            a.content.model.as_deref(),
            Some("opus"),
            "assistant keeps what the CLI reported"
        );
        assert_eq!(a.content.effort, None);
    };
    check(&c.nodes(pid).await);
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    check(&c.nodes(pid).await);

    // A retry asks again with the original's choices.
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let started = c.call("turn.resend", json!({"node_id": u2})).await;
    assert_eq!(started["user_node"]["content"]["model"], "opus");
    assert_eq!(started["user_node"]["content"]["effort"], "high");
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let line = env.argv(2);
    assert!(
        line.contains("--model opus") && line.contains("--effort high"),
        "{line}"
    );
}

#[tokio::test]
async fn the_turns_model_beats_the_global_setting_which_beats_the_cli_default() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "none").await; // no setting, no field
    c.call(
        "settings.set",
        json!({"scope":"global","key":"model","value":"sonnet"}),
    )
    .await;
    let (_, a2) = c.turn_with(a1, "setting", json!({})).await;
    let _ = c.turn_with(a2, "field", json!({"model": "opus"})).await;
    assert!(!env.argv(0).contains("--model"), "{}", env.argv(0));
    assert!(env.argv(1).contains("--model sonnet"), "{}", env.argv(1));
    let third = env.argv(2);
    assert!(
        third.contains("--model opus") && !third.contains("sonnet"),
        "{third}"
    );
}

#[tokio::test]
async fn a_bad_model_is_refused_before_any_node_is_made() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    for bad in ["-p", "a b", ""] {
        let r = c
            .try_call(
                "turn.send",
                json!({"node_id": root, "prompt": "x", "model": bad}),
            )
            .await;
        assert_eq!(r.unwrap_err().0, "bad_request", "{bad:?}");
    }
    // `global/model` reaches argv too: same check on the way in.
    let r = c
        .try_call(
            "settings.set",
            json!({"scope":"global","key":"model","value":"--help"}),
        )
        .await;
    assert_eq!(r.unwrap_err().0, "bad_request");
    assert_eq!(
        c.call("settings.get", json!({"scope":"global","key":"model"}))
            .await,
        Value::Null
    );
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.len(), 1, "only the draft: {nodes:?}");
    assert_eq!(nodes[0].status, NodeStatus::Draft);
    // Not busy afterwards, and the draft still works.
    c.turn(root, "ok").await;
    assert!(env.log().matches("argv ").count() == 1);
}

#[tokio::test]
async fn the_global_model_can_be_cleared_with_null_or_an_empty_string() {
    // The settings sheet clears the model by sending null.
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    for clear in [json!(null), json!("")] {
        c.call(
            "settings.set",
            json!({"scope":"global","key":"model","value":"haiku"}),
        )
        .await;
        c.call(
            "settings.set",
            json!({"scope":"global","key":"model","value":clear}),
        )
        .await;
        let got = c
            .call("settings.get", json!({"scope":"global","key":"model"}))
            .await;
        assert!(got.is_null() || got == json!(""), "{got}");
    }
    // A cleared model sends no --model.
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    assert!(!env.argv(0).contains("--model"), "{}", env.argv(0));
}

/// Real recording: a `get_context_usage` `control_response` sent after a turn's `result`.
const CONTEXT_SAMPLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../dev/fixtures/claude/context_usage.json"
);

#[tokio::test]
async fn a_finished_turn_stores_its_context_usage_and_clients_are_told() {
    let mut env = Env::with_context("allow", CONTEXT_SAMPLE).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let aid = c.turn(root, "hi").await;
    let ev = c
        .wait_event(|e| matches!(e, Event::ContextUsage { .. }))
        .await;
    assert_eq!(
        ev,
        Event::ContextUsage {
            node_id: aid,
            total_tokens: 19_538,
            max_tokens: 1_000_000
        }
    );
    let u: clerse_protocol::ContextUsage =
        serde_json::from_value(c.call("context.usage", json!({"node_id": aid})).await).unwrap();
    assert_eq!((u.node_id, u.model.as_str()), (aid, "claude-haiku-5-5"));
    assert!((u.categories.iter().flatten()).any(|c| c.id.as_deref() == Some("skills")));
    // The request went to the same process, after the prompt, asking for the summary.
    let log = env.log();
    let (prompt, req) = (
        log.find("stdin {\"message\"")
            .or(log.find("\"role\":\"user\"")),
        log.find("get_context_usage"),
    );
    assert!(prompt.unwrap() < req.unwrap(), "{log}");
    assert!(log.contains(r#""detail":"summary""#), "{log}");
    // The user node and an unknown node have none; unknown is not_found.
    assert_eq!(
        c.call("context.usage", json!({"node_id": root})).await,
        Value::Null
    );
    let missing = c.try_call("context.usage", json!({"node_id": 9999})).await;
    assert_eq!(missing.unwrap_err().0, "not_found");
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let again = c.call("context.usage", json!({"node_id": aid})).await;
    assert_eq!(again["total_tokens"], 19_538);
    assert_eq!(c.nodes(pid).await.len(), 2);
}

#[tokio::test]
async fn an_error_answer_means_no_snapshot_and_a_done_node() {
    // Default fake answer is `subtype: "error"`.
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let aid = c.turn(root, "hi").await;
    assert_eq!(
        c.call("context.usage", json!({"node_id": aid})).await,
        Value::Null
    );
    assert_eq!(c.nodes(pid).await.pop().unwrap().status, NodeStatus::Done);
}

#[tokio::test]
async fn a_cli_that_never_answers_neither_blocks_the_next_turn_nor_hangs() {
    let env = Env::with_context("allow", "silent").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    // The old process is still waiting for its answer (3 s): the new turn is not `busy`, it waits
    // for that process to settle (within the test's 10 s) and continues in it: no second spawn.
    let t = std::time::Instant::now();
    let a2 = c.turn(a1, "two").await;
    assert_ne!(a1, a2);
    assert!(
        t.elapsed() >= Duration::from_secs(2),
        "it waited for the settle"
    );
    assert_eq!(env.log().matches("argv ").count(), 1, "log:\n{}", env.log());
    assert_eq!(
        c.call("context.usage", json!({"node_id": a1})).await,
        Value::Null
    );
}

#[tokio::test]
async fn a_stopped_and_a_failed_turn_store_their_context_too() {
    let failed = json!({"type":"result","is_error":true,"result":"x","session_id":"s"});
    for (last, stop) in [(failed.to_string(), false), (delta_line("half"), true)] {
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("fixture.ndjson");
        std::fs::write(&fixture, [init_line(), text_start_line(), last].join("\n")).unwrap();
        let extra = format!("FAKE_CLAUDE_HOLD=1 FAKE_CLAUDE_CONTEXT='{CONTEXT_SAMPLE}'");
        let env = Env::build(dir, fixture.to_str().unwrap(), &extra).await;
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        let sent = json!({"node_id": root, "prompt": "go"});
        let started = c.call("turn.send", sent).await;
        let id = started["assistant_node"]["id"].as_i64().unwrap();
        if stop {
            c.wait_event(|e| matches!(e, Event::AssistantDelta { .. }))
                .await;
            c.call("turn.cancel", json!({"node_id": id})).await;
        }
        let told = |e: &Event| matches!(e, Event::ContextUsage { node_id, .. } if *node_id == id);
        c.wait_event(told).await;
        let now = c.call("context.usage", json!({"node_id": id})).await;
        assert_eq!(now["total_tokens"], 19_538, "{stop}");
    }
}

#[tokio::test]
async fn a_missing_resume_session_reruns_once_with_the_history_as_text() {
    // Real recording `gone.ndjson`: `--resume` of a session the CLI no longer has.
    a_missed_resume_reruns_once("gone").await;
}

#[tokio::test]
async fn a_missing_resume_message_uuid_reruns_once_with_the_history_as_text() {
    // `gone_uuid.ndjson`: NOT recorded. `gone` with the text the 2.1.332 binary prints for a
    // `--resume-session-at` uuid that is not in the session (taken from its strings).
    a_missed_resume_reruns_once("gone_uuid").await;
}

async fn a_missed_resume_reruns_once(resumed: &str) {
    let env = Env::with_resumed("allow", resumed).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    // A resume miss only happens to a spawned `--resume`; this test needs the second turn to spawn.
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let a1 = c.turn(root, "remember 42").await;
    let a2 = c.turn(a1, "and then?").await;
    let nodes = c.nodes(pid).await;
    let n = nodes.iter().find(|n| n.id == a2).unwrap();
    assert_eq!(n.status, NodeStatus::Done, "{n:?}");
    assert!(n.content.resume_fallback, "marked on the node");
    assert!(
        !nodes
            .iter()
            .find(|n| n.id == a1)
            .unwrap()
            .content
            .resume_fallback
    );
    assert_eq!(n.content.text, "clerse-ok");
    assert_eq!(n.content.end, Some(EndReason::Completed));
    // Cost is this turn's alone (base 0: no session was resumed).
    assert_eq!(n.content.cost_usd, n.content.session_cost_usd);
    // Spawn 0: first turn. Spawn 1: `--resume` (missed). Spawn 2: no `--resume`, history replayed.
    assert!(env.argv(1).contains("--resume"), "{}", env.argv(1));
    assert!(!env.argv(2).contains("--resume"), "{}", env.argv(2));
    let prompt = last_stdin(&env);
    assert!(
        prompt.contains("Earlier conversation") && prompt.contains("remember 42"),
        "{prompt}"
    );
    assert_eq!(env.log().matches("argv ").count(), 3);
}

#[tokio::test]
async fn a_failed_result_without_resume_is_not_retried_and_keeps_its_reason() {
    // The same recording as a FIRST turn: nothing to fall back from. The reason is in `errors[]`.
    let env = Env::new("gone").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "go").await;
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Error);
    assert_eq!(a.content.end, Some(EndReason::CliError));
    assert!(a.content.error.unwrap().contains("No conversation found"));
    assert!(!a.content.resume_fallback);
    assert_eq!(env.log().matches("argv ").count(), 1);
}

#[tokio::test]
async fn stop_during_the_settle_wait_is_honoured_at_once() {
    // The previous turn's context request is never answered (3 s settle). Stop for the
    // next turn took effect only after the wait, after the message had been written to the process.
    let env = Env::with_context("allow", "silent").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let started = c
        .call("turn.send", json!({"node_id": a1, "prompt": "two"}))
        .await;
    let a2 = started["assistant_node"]["id"].as_i64().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let t = std::time::Instant::now();
    c.call("turn.cancel", json!({})).await;
    c.wait_event(|e| matches!(e, Event::Error { node_id: Some(n), .. } if *n == a2))
        .await;
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    let n = c.nodes(pid).await.into_iter().find(|n| n.id == a2).unwrap();
    assert_eq!(n.content.end, Some(EndReason::Cancelled), "{n:?}");
    assert!(!env.log().contains("two"), "never written:\n{}", env.log());
    // Nothing is left busy: the chat takes the next turn.
    c.turn(a1, "three").await;
}

/// C24a: replaying `dev/fixtures/claude/subagent.ndjson` emits `agent_updated` events, exposes
/// the tracked agent via `agent.list` (so a new client has it), keeps all 6 subagent tool calls out
/// of top-level `node.content.tools`, and keeps the subagent's own TaskCreate/TaskUpdate steps
/// on the subagent without polluting the main chat's `plan.get`.
#[tokio::test]
async fn an_agents_updates_and_record_leave_the_replys_tools_and_plan_alone() {
    let env = Env::new("subagent").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    let missing = c.try_call("agent.list", json!({"node_id": 99999})).await;
    assert_eq!(missing.unwrap_err().0, wire_code(ErrorCode::NotFound));

    let empty: Vec<clerse_protocol::Agent> =
        serde_json::from_value(c.call("agent.list", json!({"node_id": root})).await).unwrap();
    assert!(empty.is_empty());

    let started = c
        .call(
            "turn.send",
            json!({"node_id": root, "prompt": "run subagent"}),
        )
        .await;
    let asst_id = started["assistant_node"]["id"].as_i64().unwrap();

    let mut agent_events = Vec::new();
    let mut top_tool_events = Vec::new();
    loop {
        let ev = c
            .wait_event(|e| {
                matches!(
                    e,
                    Event::AgentUpdated { .. } | Event::ToolUse { .. } | Event::Result { .. }
                )
            })
            .await;
        match ev {
            Event::AgentUpdated { agent } => {
                assert_eq!((agent.chat_id, agent.parent_node_id), (root, asst_id));
                agent_events.push(agent);
            }
            Event::ToolUse { name, node_id, .. } if node_id == asst_id => {
                top_tool_events.push(name);
            }
            Event::ToolUse { .. } => {} // in the agent's own chat
            Event::Result { .. } => break,
            _ => unreachable!(),
        }
    }

    // Only the top-level Agent spawn appeared as a chat tool event or on the node.
    assert_eq!(top_tool_events, ["Agent"]);
    let nodes = c.nodes(pid).await;
    let asst = nodes.iter().find(|n| n.id == asst_id).unwrap();
    let node_tools: Vec<&str> = asst.content.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(node_tools, ["Agent"]);

    // Main chat's plan was NOT polluted by the subagent's TaskCreate / TaskUpdate.
    let main_plan: Vec<clerse_protocol::PlanTask> =
        serde_json::from_value(c.call("plan.get", json!({"node_id": asst_id})).await).unwrap();
    assert!(main_plan.is_empty());

    // Live updates transitioned from Running to Done.
    assert!(
        agent_events
            .iter()
            .any(|a| a.status == clerse_protocol::AgentStatus::Running)
    );
    assert_eq!(
        agent_events.last().unwrap().status,
        clerse_protocol::AgentStatus::Done
    );

    // Reconnecting client sees the tracked subagent via `agent.list`.
    drop(c);
    let mut c2 = env.client().await;
    let listed: Vec<clerse_protocol::Agent> =
        serde_json::from_value(c2.call("agent.list", json!({"node_id": asst_id})).await).unwrap();
    assert_eq!(listed.len(), 1);
    let ag = &listed[0];
    assert_eq!(ag.id, agent_events[0].id, "one record through all updates");
    assert_eq!(ag.tool_call_id, "toolu_01NrppcXuouNDqJL7sAVrEyr");
    assert_eq!(ag.parent_node_id, asst_id);
    assert_eq!(ag.description, "Read files and report first lines");
    assert_eq!(ag.agent_type.as_deref(), Some("general-purpose"));
    assert_eq!(ag.model.as_deref(), Some("claude-haiku-5-5"));
    assert_eq!(ag.status, clerse_protocol::AgentStatus::Done);
    assert_eq!(ag.tool_call_count, 6);
    assert_eq!(ag.recent_tools.len(), 3);
    assert_eq!(ag.recent_tools[0], "TaskUpdate #1 completed");
    assert_eq!(ag.recent_tools[1], "TaskCreate read files");
    assert!(ag.recent_tools[2].starts_with("Read ") && ag.recent_tools[2].ends_with("b.txt"));
    assert_eq!(ag.steps.len(), 1);
    assert_eq!(ag.steps[0].subject, "read files");
    assert_eq!(ag.steps[0].status, clerse_protocol::TaskStatus::Completed);
    assert!(ag.ended_at.is_some_and(|e| e >= ag.started_at));
}

/// Fallback when a turn only reports its answering model in `result.modelUsage` (no `assistant`
/// line), and preservation of `init.model` when a local command emits `"<synthetic>"`.
#[tokio::test]
async fn result_model_usage_fallback_and_synthetic_model_ignored() {
    let res_only = json!({
        "type": "result",
        "is_error": false,
        "result": "ok",
        "session_id": "s1",
        "modelUsage": {"claude-sonnet-5-5": {"canonicalModel": "claude-sonnet-5-5", "outputTokens": 5}}
    })
    .to_string();
    let env = Env::synthetic(&[init_line(), res_only]).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let aid = c.turn(root, "go").await;
    let nodes = c.nodes(pid).await;
    let asst = nodes.iter().find(|n| n.id == aid).unwrap();
    assert_eq!(asst.content.model.as_deref(), Some("claude-sonnet-5-5"));

    // Local command fixture (`model_haiku.ndjson`) has `<synthetic>` in assistant.message.model:
    // must keep `init`'s `claude-haiku-5-5`.
    let env2 = Env::new("model_haiku").await;
    let mut c2 = env2.client().await;
    let (pid2, root2) = c2.setup(&env2.proj()).await;
    let aid2 = c2.turn(root2, "/model").await;
    let nodes2 = c2.nodes(pid2).await;
    let asst2 = nodes2.iter().find(|n| n.id == aid2).unwrap();
    assert_eq!(asst2.content.model.as_deref(), Some("claude-haiku-5-5"));
}

// ---------- concurrent turns (ADR 0008) ----------

#[tokio::test]
async fn two_chats_stream_at_once_and_one_chat_twice_is_busy() {
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='100'").await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let b = c.new_chat(pid).await;
    let first = c.start(a, "one").await.expect("chat A starts");
    let second = c
        .start(b, "two")
        .await
        .expect("chat B starts at the same time");
    // The same chat again (its draft root, then the running reply): busy.
    let again = c.start(a, "more").await;
    assert_eq!(again.unwrap_err().0, "busy");
    let reply = first["assistant_node"]["id"].as_i64().unwrap();
    let again = c.start(reply, "more").await;
    assert_eq!(again.unwrap_err().0, "busy");
    // Both finish with their own result, in either order (they run side by side, and `wait_event`
    // discards what it skips); the slot comes back.
    let mut left: Vec<i64> = [&first, &second]
        .iter()
        .map(|s| s["assistant_node"]["id"].as_i64().unwrap())
        .collect();
    while !left.is_empty() {
        let ended = |e: &Event| match e {
            Event::Result { node_id, .. }
            | Event::Error {
                node_id: Some(node_id),
                ..
            } => left.iter().position(|id| id == node_id),
            _ => None,
        };
        let e = c.wait_event(|e| ended(e).is_some()).await;
        assert!(matches!(e, Event::Result { .. }), "{e:?}");
        let at = ended(&e).unwrap();
        left.remove(at);
    }
    assert!(c.start(reply, "after").await.is_ok());
}

#[tokio::test]
async fn cancelling_one_chat_leaves_the_other_running() {
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='100'").await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let b = c.new_chat(pid).await;
    let sa = c.start(a, "one").await.unwrap();
    let sb = c.start(b, "two").await.unwrap();
    let (aa, ab) = (
        sa["assistant_node"]["id"].as_i64().unwrap(),
        sb["assistant_node"]["id"].as_i64().unwrap(),
    );
    // Any node of the chat names it.
    c.call("turn.cancel", json!({"node_id": aa})).await;
    assert!(matches!(
        c.finished(aa).await,
        Event::Error {
            reason: Some(clerse_protocol::EndReason::Cancelled),
            ..
        }
    ));
    assert!(matches!(c.finished(ab).await, Event::Result { .. }));
}

#[tokio::test]
async fn turn_cancel_without_a_node_stops_every_turn() {
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='100'").await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let b = c.new_chat(pid).await;
    let ids: Vec<i64> = {
        let sa = c.start(a, "one").await.unwrap();
        let sb = c.start(b, "two").await.unwrap();
        [sa, sb]
            .iter()
            .map(|s| s["assistant_node"]["id"].as_i64().unwrap())
            .collect()
    };
    c.call("turn.cancel", json!({})).await;
    let mut left = ids;
    while !left.is_empty() {
        let e = c
            .wait_event(|e| {
                matches!(
                    e,
                    Event::Error {
                        reason: Some(clerse_protocol::EndReason::Cancelled),
                        ..
                    }
                )
            })
            .await;
        let Event::Error {
            node_id: Some(n), ..
        } = e
        else {
            unreachable!()
        };
        left.retain(|id| *id != n);
    }
    let unknown = c.try_call("turn.cancel", json!({"node_id": 9999})).await;
    assert_eq!(unknown.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn the_concurrent_turn_cap_is_a_setting_defaulting_to_ten() {
    // `deny` parks every turn on a permission, so all of them stay running.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    c.start(a, "1").await.unwrap();
    for n in 2..=10 {
        let chat = c.new_chat(pid).await;
        c.start(chat, &n.to_string()).await.expect("ten fit");
    }
    let next = c.new_chat(pid).await;
    let (code, why) = c.start(next, "11").await.unwrap_err();
    assert_eq!(code, "busy");
    assert!(why.starts_with("10 chats reply already"), "{why}");
    // Out-of-range values are refused; raised to 11, the eleventh chat fits and a twelfth does not.
    let set = |n| json!({"scope": "global", "key": "max_concurrent_turns", "value": n});
    for (n, ok) in [(0, false), (13, false), (12, true)] {
        let answer = c.try_call("settings.set", set(n)).await;
        assert_eq!(
            answer.map_err(|e| e.0),
            if ok {
                Ok(Value::Null)
            } else {
                Err("bad_request".into())
            },
            "{n}"
        );
    }
    c.call("settings.set", set(11)).await;
    c.start(next, "11").await.expect("the eleventh chat fits");
    let last = c.new_chat(pid).await;
    assert_eq!(c.start(last, "12").await.unwrap_err().0, "busy");
}

/// A chat whose first turn is done, and an empty branch made at its reply. Every turn waits for
/// an answer to its permission request (`deny`): it runs until it gets one. (project, reply, branch)
pub async fn chat_and_branch(env: &Env, c: &mut Client) -> (i64, i64, i64) {
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c.start(root, "one").await.unwrap();
    let a1 = started["assistant_node"]["id"].as_i64().unwrap();
    deny_next(c, a1).await;
    let b = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await;
    (pid, a1, b["id"].as_i64().unwrap())
}

/// Answer the request of running reply `aid` and wait for its end.
async fn deny_next(c: &mut Client, aid: i64) {
    let [ask] = asks(c, [aid]).await;
    deny(c, &ask, aid).await;
}

/// The permission requests of the running replies `aids`, in whichever order they come.
pub async fn asks<const N: usize>(c: &mut Client, aids: [i64; N]) -> [String; N] {
    let mut ids = [const { String::new() }; N];
    while ids.iter().any(String::is_empty) {
        let r = c.control_request().await;
        let at = aids.iter().position(|&a| a == r.node_id);
        ids[at.expect("one of these turns asks")] = r.request_id;
    }
    ids
}

async fn deny(c: &mut Client, request_id: &str, aid: i64) {
    c.call(
        "permission.respond",
        json!({"request_id": request_id, "decision": "deny"}),
    )
    .await;
    assert!(matches!(c.finished(aid).await, Event::Result { .. }));
}

#[tokio::test]
async fn a_chat_and_its_branch_stream_at_once() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, a1, b) = chat_and_branch(&env, &mut c).await;
    let main = c.start(a1, "two").await.expect("the chat goes on");
    let main = main["assistant_node"]["id"].as_i64().unwrap();
    let branch = c.start(b, "instead").await.expect("beside its branch");
    let branch = branch["assistant_node"]["id"].as_i64().unwrap();
    // A second message in either is refused.
    for running in [main, branch] {
        assert_eq!(c.start(running, "more").await.unwrap_err().0, "busy");
    }
    let [of_main, of_branch] = asks(&mut c, [main, branch]).await;
    // The branch left the session at the reply it was made at, not in the middle of the turn that
    // the chat runs in it (ADR 0008). Read once both have asked: before that the
    // second process may not have written down how it was started.
    assert!(
        env.argv(1).contains("--resume-session-at"),
        "{}",
        env.argv(1)
    );
    deny(&mut c, &of_main, main).await;
    deny(&mut c, &of_branch, branch).await;
}

#[tokio::test]
async fn stop_names_one_window() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, a1, b) = chat_and_branch(&env, &mut c).await;
    let id = |started: Value| started["assistant_node"]["id"].as_i64().unwrap();
    let main = id(c.start(a1, "two").await.unwrap());
    let branch = id(c.start(b, "instead").await.unwrap());
    let [of_main, _] = asks(&mut c, [main, branch]).await;
    c.call("turn.cancel", json!({"node_id": branch})).await;
    let ended = c.finished(branch).await;
    assert!(
        matches!(
            ended,
            Event::Error {
                reason: Some(EndReason::Cancelled),
                ..
            }
        ),
        "{ended:?}"
    );
    deny(&mut c, &of_main, main).await;
}

/// `/clear` of the chat makes a chat of its branch while that runs a turn: Stop still finds it.
#[tokio::test]
async fn stop_finds_the_turn_of_a_branch_that_a_clear_detached() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, a1, b) = chat_and_branch(&env, &mut c).await;
    let reply = c.start(b, "instead").await.unwrap()["assistant_node"]["id"]
        .as_i64()
        .unwrap();
    c.call("chat.clear", json!({"node_id": a1})).await;
    let nodes = c.nodes(pid).await;
    assert!(nodes.iter().find(|n| n.id == b).unwrap().is_chat());
    c.call("turn.cancel", json!({"node_id": b})).await;
    let ended = c.finished(reply).await;
    assert!(
        matches!(
            ended,
            Event::Error {
                reason: Some(EndReason::Cancelled),
                ..
            }
        ),
        "{ended:?}"
    );
}

/// A send that makes a new window counts too (from an older reply, the daemon forks).
#[tokio::test]
async fn two_new_branches_count_against_the_cap() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let two = json!({"scope": "global", "key": "max_concurrent_turns", "value": 2});
    c.call("settings.set", two).await;
    let (pid, a1, _) = chat_and_branch(&env, &mut c).await;
    let main = c.start(a1, "two").await.unwrap();
    deny_next(&mut c, main["assistant_node"]["id"].as_i64().unwrap()).await;
    c.start(a1, "fork one").await.expect("a first fork");
    c.start(a1, "fork two").await.expect("a second beside it");
    let before = c.nodes(pid).await.len();
    let third = c.start(a1, "fork three").await.unwrap_err();
    assert_eq!(third.0, "busy");
    assert!(third.1.starts_with("2 chats reply already"), "{third:?}");
    assert_eq!(c.nodes(pid).await.len(), before, "refused before any node");
}

#[tokio::test]
async fn two_live_turns_each_park_their_own_permission_request() {
    // The recorded `deny` stream asks to Write with the same CLI request id every time: two live
    // processes send the same id, and the daemon must tell them apart (ADR 0008).
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let b = c.new_chat(pid).await;
    let sa = c.start(a, "one").await.unwrap();
    let sb = c.start(b, "two").await.unwrap();
    let (aa, ab) = (
        sa["assistant_node"]["id"].as_i64().unwrap(),
        sb["assistant_node"]["id"].as_i64().unwrap(),
    );
    let r1 = c.control_request().await;
    let r2 = c.control_request().await;
    assert_ne!(r1.request_id, r2.request_id, "ids collide across turns");
    let mut nodes = [r1.node_id, r2.node_id];
    nodes.sort();
    assert_eq!(nodes, [aa.min(ab), aa.max(ab)]);
    // Answering one resumes only its turn; the other stays parked on its own request.
    c.call(
        "permission.respond",
        json!({"request_id": r1.request_id, "decision": "deny"}),
    )
    .await;
    c.finished(r1.node_id).await;
    let pending = c.call("events.subscribe", json!({"project_id": pid})).await;
    let ids: Vec<_> = pending
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["request_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, std::slice::from_ref(&r2.request_id));
    c.call(
        "permission.respond",
        json!({"request_id": r2.request_id, "decision": "deny"}),
    )
    .await;
    c.finished(r2.node_id).await;
}

// ---------- streaming writes ----------

#[tokio::test]
async fn text_is_saved_at_block_end_while_a_permission_is_pending() {
    let env = Env::synthetic(&[
        init_line(),
        text_start_line(),
        delta_line("Hel"),
        delta_line("lo"),
        assistant_text_line("Hello"),
        ask_line("r1"),
        result_line("Hello"),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    c.control_request().await;
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Streaming);
    assert_eq!(a.content.text, "Hello");
}

/// Counts every UPDATE of a `nodes` row from now on (a trigger in the daemon's own DB file).
fn count_node_writes(env: &Env) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TABLE node_writes(node_id INTEGER);
         CREATE TRIGGER count_node_writes AFTER UPDATE ON nodes
         BEGIN INSERT INTO node_writes VALUES (NEW.id); END;",
    )
    .unwrap();
    db
}

#[tokio::test]
async fn text_deltas_stream_to_clients_but_are_saved_per_block_not_per_delta() {
    let env = Env::new("plan_tasks").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let db = count_node_writes(&env);
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "plan it"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    let streamed = std::cell::RefCell::new((0usize, String::new()));
    c.wait_event(|e| {
        if let Event::AssistantDelta { node_id, text, offset } = e
            && *node_id == aid
        {
            let mut s = streamed.borrow_mut();
            s.0 += 1;
            assert_eq!(*offset, u32::try_from(s.1.len()).ok(), "the text before it");
            s.1.push_str(text);
        }
        matches!(e, Event::NodeUpdated { node } if node.id == aid && node.status == NodeStatus::Done)
    })
    .await;
    let (deltas, text) = streamed.into_inner();
    let writes: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM node_writes WHERE node_id = ?1",
            [aid],
            |r| r.get(0),
        )
        .unwrap();
    // Every delta still reaches the client; the row is written at block, tool and turn ends
    // (this fixture: 10 tool calls + results, 1 text block, the end: 23 writes; 55 when every
    // delta was saved).
    assert!(deltas >= 30, "fixture streams many deltas: {deltas}");
    assert!(
        (writes as usize) < deltas,
        "{writes} node writes for {deltas} deltas: saved per delta?"
    );
    let stored = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == aid)
        .unwrap();
    assert_eq!(
        stored.content.text, text,
        "what the client was shown is saved"
    );
}

#[tokio::test]
async fn a_daemon_shutdown_mid_block_keeps_the_streamed_text() {
    let mut env = Env::synthetic(&[
        init_line(),
        text_start_line(),
        delta_line("Hel"),
        delta_line("lo"),
        ask_line("r1"),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    c.control_request().await;
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.content.text, "Hello");
    assert_eq!(a.content.end, Some(EndReason::DaemonRestarted));
}

/// What a crash leaves is the row: the text of a block that is still open gets there by itself.
#[tokio::test]
async fn the_text_of_an_open_block_is_stored_within_seconds() {
    let lines = [
        init_line(),
        text_start_line(),
        delta_line("Hel"),
        delta_line("lo"),
        ask_line("r1"),
    ];
    let env = Env::synthetic(&lines).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    c.control_request().await;
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let text = "SELECT json_extract(content_json, '$.text') FROM nodes WHERE status = 'streaming'";
    let stored = || db.query_row(text, [], |r| r.get::<_, String>(0)).unwrap();
    let there = async {
        while stored() != "Hello" {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let limit = Duration::from_secs(10);
    (tokio::time::timeout(limit, there).await).expect("stored while the block is open");
}

/// R36: the first reply of a chat can run for many minutes before the CLI's full answer.
#[tokio::test]
async fn what_fills_the_window_is_told_after_each_call_to_the_model() {
    let call = |read: u64| {
        json!({"type":"stream_event","parent_tool_use_id":null,"event":{"type":"message_delta",
            "delta":{},"usage":{"input_tokens":2,"cache_read_input_tokens":read,"output_tokens":8}}})
        .to_string()
    };
    let env = Env::synthetic(&[
        init_line(),
        call(1_000),
        call(1_000),
        call(2_000),
        ask_line("r1"),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let seen = std::cell::RefCell::new(vec![]);
    c.wait_event(|e| {
        if let Event::ContextFill { tokens, .. } = e {
            seen.borrow_mut().push(*tokens);
        }
        matches!(e, Event::ControlRequest(_))
    })
    .await;
    assert_eq!(seen.into_inner(), [1_010, 2_010], "the same is said once");
    let live = c.nodes(pid).await.pop().unwrap();
    assert_eq!(live.content.context_tokens, Some(2_010));
}

#[tokio::test]
async fn a_compaction_is_told_as_it_runs_and_kept_in_its_place() {
    let status = |rest: Value| {
        let mut line = json!({"type":"system","subtype":"status","status":null});
        (line.as_object_mut().unwrap()).extend(rest.as_object().unwrap().clone());
        line.to_string()
    };
    let compacting = || status(json!({"status":"compacting","compact_output_chars":0}));
    let boundary = json!({"type":"system","subtype":"compact_boundary",
        "compact_metadata":{"trigger":"auto","pre_tokens":67590,"post_tokens":17679}});
    let mut env = Env::synthetic(&[
        init_line(),
        text_start_line(),
        delta_line("Hi."),
        tool_use_line("t1"),
        tool_result_line("t1"),
        compacting(),
        compacting(), // the CLI says it again when it takes longer
        status(json!({"compact_result":"success"})),
        boundary.to_string(),
        text_start_line(),
        delta_line("On."),
        compacting(),
        status(json!({"compact_result":"failed","compact_error":"too_few_groups"})),
        ask_line("r1"),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let seen = std::cell::RefCell::new(vec![]);
    c.wait_event(|e| {
        if let Event::Compaction {
            index, compaction, ..
        } = e
        {
            let over = compaction.finished_at.is_some();
            seen.borrow_mut()
                .push((*index, over, compaction.failed, compaction.after_tokens));
        }
        matches!(e, Event::ControlRequest(_))
    })
    .await;
    assert_eq!(
        seen.into_inner(),
        [
            (0, false, false, None),
            (0, false, false, None),
            (0, true, false, None),
            (0, true, false, Some(17_679)),
            (1, false, false, None),
            (1, true, true, None),
        ]
    );
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let kept = c.nodes(pid).await.pop().unwrap().content.compactions;
    let shape: Vec<_> = (kept.iter())
        .map(|c| (c.text_offset, c.tools_before, c.failed, c.before_tokens))
        .collect();
    assert_eq!(
        shape,
        [(3, 1, false, Some(67_590)), (8, 1, true, None)],
        "the database has it"
    );
}

#[tokio::test]
async fn thinking_streams_in_its_place_and_survives_a_restart() {
    let line = |event: Value| {
        json!({"type":"stream_event","parent_tool_use_id":null,"event":event}).to_string()
    };
    let start = || line(json!({"type":"content_block_start","content_block":{"type":"thinking"}}));
    let think = |t: &str| {
        line(json!({"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":t}}))
    };
    let mut env = Env::synthetic(&[
        init_line(),
        start(),
        think("Let me"),
        think(" see."),
        json!({"type":"assistant","parent_tool_use_id":null,
            "message":{"content":[{"type":"thinking","thinking":"Let me see."}]}})
        .to_string(),
        text_start_line(),
        delta_line("Hi."),
        tool_use_line("t1"),
        tool_result_line("t1"),
        start(),
        think("And"),
        ask_line("r1"),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let seen = std::cell::RefCell::new(vec![]);
    c.wait_event(|e| {
        if let Event::ThinkingDelta {
            index,
            text,
            offset,
            started_at,
            ..
        } = e
        {
            seen.borrow_mut()
                .push((*index, text.clone(), *offset, started_at.is_some()));
        }
        matches!(e, Event::ControlRequest(_))
    })
    .await;
    assert_eq!(
        seen.into_inner(),
        [
            (0, "Let me".to_owned(), Some(0), true),
            (0, " see.".to_owned(), Some(6), false),
            (1, "And".to_owned(), Some(0), true),
        ],
        "the whole block repeats nothing"
    );
    let shape = |n: &Node| -> Vec<(String, u32, u32, bool)> {
        (n.content.thinking.iter())
            .map(|t| {
                let over = t.finished_at.is_some();
                (t.text.clone(), t.text_offset, t.tools_before, over)
            })
            .collect()
    };
    let live = c.nodes(pid).await.pop().unwrap();
    assert_eq!(
        shape(&live),
        [
            ("Let me see.".to_owned(), 0, 0, true),
            ("And".to_owned(), 3, 1, false),
        ],
        "a client that joins now sees what is not saved yet"
    );
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let kept = c.nodes(pid).await.pop().unwrap();
    let texts: Vec<_> = kept.content.thinking.iter().map(|t| &t.text).collect();
    assert_eq!(texts, ["Let me see.", "And"]);
    let over = |t: &clerse_protocol::Thinking| t.finished_at.is_some_and(|at| at >= t.started_at);
    assert!(
        kept.content.thinking.iter().all(over),
        "nothing thinks any more"
    );
}
