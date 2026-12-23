use super::*;
use serde_json::json;

#[test]
fn timeout_is_clamped_and_defaults() {
    assert_eq!(timeout_secs(None), 60.0);
    assert_eq!(timeout_secs(Some(json!("soon"))), 60.0);
    assert_eq!(timeout_secs(Some(json!(0))), 1.0);
    assert_eq!(timeout_secs(Some(json!(-5))), 1.0);
    assert_eq!(timeout_secs(Some(json!(30))), 30.0);
    assert_eq!(timeout_secs(Some(json!(1e12))), 86_400.0);
}

#[test]
fn only_stop_stops_the_turn_on_a_timeout() {
    assert_eq!(on_timeout(None), OnTimeout::Continue);
    assert_eq!(on_timeout(Some(json!("continue"))), OnTimeout::Continue);
    assert_eq!(on_timeout(Some(json!("stop"))), OnTimeout::Stop);
    // Anything else (a value written around `settings.set`) keeps going: never a guess
    // that stops work.
    assert_eq!(on_timeout(Some(json!("STOP"))), OnTimeout::Continue);
    assert_eq!(on_timeout(Some(json!(true))), OnTimeout::Continue);
}

fn test_app() -> (tempfile::TempDir, Arc<App>, ProjectId, NodeId, NodeId) {
    use clerse_protocol::{NodeContent, NodeStatus, Role};
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("perms.db")).unwrap();
    let proj = store.add_project("/p/demo", "demo").unwrap();
    let root = store
        .insert_node(
            proj.id,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent {
                text: "hi".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let asst = store
        .insert_node(
            proj.id,
            Some(root.id),
            Role::Assistant,
            NodeStatus::Streaming,
            NodeContent::default(),
        )
        .unwrap();
    (dir, App::for_test(store), proj.id, root.id, asst.id)
}

/// The computer slept through the deadline: the wall clock is past it, tokio's is not.
#[tokio::test]
async fn a_deadline_passed_while_the_computer_slept_ends_the_wait() {
    use std::sync::atomic::{AtomicI64, Ordering};
    const HOUR: i64 = 3_600_000;
    let reads = AtomicI64::new(0);
    let clock = || reads.fetch_add(1, Ordering::Relaxed) * HOUR; // asleep after the first read
    let wait = wait_for_deadline(HOUR, clock, || true);
    assert!(tokio::time::timeout(CLOCK_CHECK * 5, wait).await.unwrap());
    assert!(!wait_for_deadline(HOUR, || 0, || false).await, "answered");
}

/// The computer slept through the deadline, and a click comes before the timer has looked.
#[tokio::test]
async fn an_answer_after_the_deadline_is_too_late() {
    let (_dir, app, pid, _root, asst) = test_app();
    for decision in [Decision::AllowAlways, Decision::Allow, Decision::Deny] {
        let (turn_tx, mut turn_rx) = unbounded_channel();
        let ask = bash_ask("r", PermissionMode::Auto);
        on_request(&app, pid, asst, turn_tx, ask);
        let id = app.perms.pending()[0].request_id.clone();
        let mut open = app.perms.lock();
        open.pending.get_mut(&id).unwrap().req.deadline_ms = now_ms();
        drop(open);
        let answer = respond(&app, &id, decision, None, None);
        assert_eq!(answer.unwrap_err().code, ErrorCode::NotFound);
        let (update, line) = next(&mut turn_rx);
        assert_eq!(update.unwrap().outcome, PermissionOutcome::TimedOut);
        assert!(line.unwrap().contains("Timed out waiting"));
        assert!(app.perms.pending().is_empty() && turn_rx.try_recv().is_err());
    }
    assert_eq!(app.store.allow_rules().unwrap(), []);
}

/// What the turn gets next: the outcome for its node, and the line Claude would read.
fn next(turn: &mut UnboundedReceiver<Decided>) -> (Option<PermUpdate>, Option<String>) {
    let decided = turn.try_recv().expect("the turn is told");
    let line = |v| crate::drivers::claude::answer_line("r", json!({}), v);
    let line = decided.verdict.map(|v| line(v).as_str().to_owned());
    (decided.update, line)
}

fn bash_ask(request_id: &str, mode: PermissionMode) -> Ask {
    Ask {
        id: AskId::next(),
        driver: Driver::Claude,
        agent_id: None,
        started_by: None,
        tool_use_id: Some(format!("tu_{request_id}")),
        tool_name: "Bash".into(),
        kind: ToolKind::Command,
        input: json!({"command": "ls"}),
        files: vec![],
        details: vec![],
        description: None,
        decision_reason: None,
        ask_rule: None,
        allow: Allow::Always,
        mode,
        outlives: false,
    }
}

/// Who has the session stops its turn, or says the no (`execution::turn`, `execution::pool`). Not
/// the bridge: the turn that runs in the window can be one of another process.
#[tokio::test]
async fn deny_and_stop_goes_to_who_has_the_session_with_the_no_to_say() {
    let (_dir, app, pid, root, asst) = test_app();
    for (setting, stops) in [("continue", false), ("stop", true)] {
        app.store
            .set_setting("global", ON_TIMEOUT_KEY, &json!(setting))
            .unwrap();
        let slot = app.claim_turn(Some(root), 2).unwrap();
        let (turn_tx, mut turn_rx) = unbounded_channel();
        on_request(
            &app,
            pid,
            asst,
            turn_tx,
            bash_ask("r1", PermissionMode::Auto),
        );
        let id = app.perms.pending()[0].request_id.clone();
        on_timeout_expired(&app, &id);
        on_timeout_expired(&app, &id); // answered by now
        let decided = turn_rx.try_recv().expect("the turn is told");
        assert!(turn_rx.try_recv().is_err(), "once");
        assert_eq!(decided.stop, stops);
        assert_eq!(decided.update.unwrap().outcome, PermissionOutcome::TimedOut);
        let line = crate::drivers::claude::answer_line("r", json!({}), decided.verdict.unwrap());
        let line = line.as_str();
        assert!(line.contains("\"behavior\":\"deny\""), "{line}");
        assert!(
            line.contains("Timed out waiting for approval in Clerse"),
            "{line}"
        );
        let stopped = slot.cancel.notified();
        let stopped = tokio::time::timeout(Duration::from_millis(20), stopped).await;
        assert!(stopped.is_err(), "not by the bridge");
    }
}

#[tokio::test]
async fn a_flood_of_requests_is_refused_past_a_limit() {
    let (_dir, app, pid, _root, asst) = test_app();
    let (tx, mut turn) = unbounded_channel();
    let ask = |n: usize| bash_ask(&n.to_string(), PermissionMode::Auto);
    for n in 0..10_000 {
        on_request(&app, pid, asst, tx.clone(), ask(n));
    }
    assert_eq!(app.perms.pending().len(), MAX_OPEN);
    let mut refused = 0;
    while let Ok(decided) = turn.try_recv() {
        assert_eq!(decided.update.unwrap().outcome, PermissionOutcome::Denied);
        let say = decided.verdict.unwrap().into_say();
        assert_eq!(say, Say::Deny(No::TooMany));
        refused += 1;
    }
    assert_eq!(refused, 10_000 - MAX_OPEN);

    // Another chat is not held up, and a place that is free again is used.
    let first = app.perms.pending()[0].request_id.clone();
    let (other, _turn) = unbounded_channel();
    on_request(&app, pid, asst, other, ask(10_000));
    assert_eq!(app.perms.pending().len(), MAX_OPEN + 1);
    respond(&app, &first, Decision::Deny, None, None).unwrap();
    on_request(&app, pid, asst, tx, ask(10_001));
    assert_eq!(app.perms.pending().len(), MAX_OPEN + 1);
}

/// In either mode a `control_request` the CLI sends goes through the permission bridge, never
/// answered by the daemon for the user.
#[tokio::test]
async fn auto_and_bypass_control_requests_go_through_the_bridge() {
    let (_dir, app, pid, _root, asst) = test_app();
    for (req_id, mode) in [
        ("auto1", PermissionMode::Auto),
        ("byp1", PermissionMode::Bypass),
    ] {
        let mut rx = app.events.subscribe();
        let (turn_tx, mut turn_rx) = unbounded_channel();
        on_request(&app, pid, asst, turn_tx, bash_ask(req_id, mode));

        assert!(
            turn_rx.try_recv().is_err(),
            "{mode:?}: daemon must never auto-answer a control_request"
        );
        let pending = app.perms.pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].mode, mode);

        let (_, ev) = rx.try_recv().expect("ControlRequest event emitted");
        match &*ev {
            Event::ControlRequest(req) => {
                assert_eq!(req.mode, mode);
                assert_eq!(req.tool_name, "Bash");
            }
            other => panic!("expected ControlRequest, got {other:?}"),
        }

        let pub_id = pending[0].request_id.clone();
        respond(&app, &pub_id, Decision::Deny, None, None).unwrap();
        let (update, line) = next(&mut turn_rx);
        let line = line.expect("user decision reaches the CLI");
        assert!(line.contains("\"behavior\":\"deny\""), "{line}");
        assert_eq!(update.unwrap().outcome, PermissionOutcome::Denied);
        assert!(app.perms.pending().is_empty());
    }
}

#[tokio::test]
async fn an_ask_the_cli_takes_back_leaves_no_card_and_gets_no_answer() {
    let (_dir, app, pid, _root, asst) = test_app();
    let mut events = app.events.subscribe();
    let (turn_tx, mut turn_rx) = unbounded_channel();
    let ask = bash_ask("r", PermissionMode::Auto);
    let id = ask.id;
    on_request(&app, pid, asst, turn_tx, ask);
    withdraw(&app, AskId::next());
    assert_eq!(app.perms.pending().len(), 1, "another request");
    let public = app.perms.pending()[0].request_id.clone();
    withdraw(&app, id);
    assert!(app.perms.pending().is_empty());
    let (update, line) = next(&mut turn_rx);
    assert_eq!(update.unwrap().outcome, PermissionOutcome::Cancelled);
    assert_eq!(line, None);
    let told = std::iter::from_fn(|| events.try_recv().ok()).any(|(_, e)| {
        matches!(&*e, Event::PermissionResolved { allowed: false, outcome, .. }
            if *outcome == Some(PermissionOutcome::Cancelled))
    });
    assert!(told, "every client drops the card");
    // A late click, and saying it again, do nothing.
    let late = respond(&app, &public, Decision::Allow, None, None);
    assert_eq!(late.unwrap_err().code, ErrorCode::NotFound);
    withdraw(&app, id);
    assert!(turn_rx.try_recv().is_err());
}

/// The daemon holds the line itself: a client that offers more than the request takes is
/// refused, and the request keeps waiting.
#[tokio::test]
async fn an_answer_is_never_more_than_the_request_takes() {
    let (_dir, app, pid, _root, asst) = test_app();
    for (allow, always, said) in [
        (Allow::No, false, "denied"),
        (Allow::Once, false, "allowed"),
        (Allow::Always, true, "allowed always"),
    ] {
        let mut events = app.events.subscribe();
        let (turn_tx, mut turn_rx) = unbounded_channel();
        let ask = Ask {
            allow,
            ..bash_ask("r", PermissionMode::Auto)
        };
        on_request(&app, pid, asst, turn_tx, ask);
        let id = app.perms.pending()[0].request_id.clone();
        let answer = respond(&app, &id, Decision::AllowAlways, None, None);
        if allow == Allow::No {
            assert_eq!(answer.unwrap_err().code, ErrorCode::BadRequest);
            assert!(turn_rx.try_recv().is_err(), "nothing went to the CLI");
            assert_eq!(app.perms.pending().len(), 1);
            respond(&app, &id, Decision::Deny, None, None).unwrap();
            assert!(next(&mut turn_rx).1.unwrap().contains("deny"));
        } else {
            answer.unwrap();
            assert!(next(&mut turn_rx).1.unwrap().contains("allow"));
        }
        let rule = (app.store.is_always_allowed(pid, Driver::Claude, "Bash")).unwrap();
        assert_eq!(rule, always, "{allow:?}");
        let reason = loop {
            if let Event::PermissionResolved { reason, .. } = &*events.try_recv().unwrap().1 {
                break reason.clone();
            }
        };
        assert_eq!(reason, said, "{allow:?}");
    }
}

/// The whole way from a decision to what Claude reads: a yes is for this one call.
#[test]
fn a_verdict_is_one_line_for_one_request() {
    let read = |say| -> Value {
        let ask = AskId::next();
        let verdict = Verdict { ask, say };
        assert_eq!(verdict.ask(), ask);
        let line = crate::drivers::claude::answer_line("r7", json!({"command": "ls"}), verdict);
        assert!(line.as_str().ends_with('\n') && line.as_str().lines().count() == 1);
        serde_json::from_str(line.as_str()).unwrap()
    };
    let answer = |response: Value| {
        json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": "r7", "response": response}})
    };
    assert_eq!(
        read(Say::Allow { input: None }),
        answer(json!({"behavior": "allow", "updatedInput": {"command": "ls"}}))
    );
    let input = json!({"answers": {"Which?": "Blue"}});
    assert_eq!(
        read(Say::Allow {
            input: Some(input.clone())
        }),
        answer(json!({"behavior": "allow", "updatedInput": input}))
    );
    for (no, message) in [
        (No::Plain, "User denied in Clerse"),
        (No::Unanswered, "The user declined to answer"),
        (No::Because("not\nnow".into()), "not\nnow"),
        (
            No::PutOff,
            "The user put this off: go on without it for now",
        ),
        (No::TimedOut, "Timed out waiting for approval in Clerse"),
    ] {
        assert_eq!(
            read(Say::Deny(no)),
            answer(json!({"behavior": "deny", "message": message}))
        );
    }
}

/// A background agent asks: the end of the turn closes the reply's own requests only, and an
/// answer that crosses with it is not lost.
#[tokio::test]
async fn an_agents_request_outlives_the_turn_and_ends_with_the_session() {
    let (_dir, app, pid, _root, asst) = test_app();
    let mut asks = Asks::new(&app);
    let mut ask = |request: &str, outlives| {
        let ask = Ask {
            outlives,
            ..bash_ask(request, PermissionMode::Auto)
        };
        asks.ask(pid, asst, ask);
        app.perms.pending().len()
    };
    ask("own", false);
    ask("agent's", true);
    assert_eq!(ask("agent's second", true), 3);
    let of = |tool: &str| {
        let pending = app.perms.pending();
        let mut found = pending
            .iter()
            .filter(|r| r.tool_use_id.as_deref() == Some(tool));
        found.next().map(|r| r.request_id.clone())
    };
    let answered = of("tu_agent's").unwrap();
    respond(&app, &answered, Decision::Allow, None, None).unwrap();
    assert!(asks.turn_over("turn ended").is_empty());
    assert_eq!(of("tu_own"), None);
    assert!(of("tu_agent's second").is_some());
    let decided = asks.decided().await.unwrap();
    assert!(decided.verdict.is_some(), "still to be said to the CLI");
    // The session is over before anybody takes this one: it was never said.
    let second = of("tu_agent's second").unwrap();
    respond(&app, &second, Decision::Allow, None, None).unwrap();
    drop(asks);
    assert!(app.perms.pending().is_empty());
    let decided = inbox(&app, 0).unwrap().decided;
    let ids: Vec<_> = decided.iter().map(|d| &d.request.request_id).collect();
    assert_eq!(ids, [&answered]);
}
