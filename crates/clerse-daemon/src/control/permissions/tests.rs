use super::*;
use serde_json::json;

#[test]
fn timeout_is_clamped_and_defaults() {
    assert_eq!(timeout_secs(None), 60.0);
    assert_eq!(timeout_secs(Some(0.0)), 1.0);
    assert_eq!(timeout_secs(Some(-5.0)), 1.0);
    assert_eq!(timeout_secs(Some(30.0)), 30.0);
    assert_eq!(timeout_secs(Some(1e12)), 86_400.0);
}

#[test]
fn only_stop_stops_the_turn_on_a_timeout() {
    assert_eq!(on_timeout(None), OnTimeout::Continue);
    assert_eq!(on_timeout(Some(json!("continue"))), OnTimeout::Continue);
    assert_eq!(on_timeout(Some(json!("stop"))), OnTimeout::Stop);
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

#[tokio::test]
async fn a_deadline_passed_while_the_computer_slept_ends_the_wait() {
    use std::sync::atomic::{AtomicI64, Ordering};
    const HOUR: i64 = 3_600_000;
    let reads = AtomicI64::new(0);
    let clock = || reads.fetch_add(1, Ordering::Relaxed) * HOUR;
    let wait = wait_for_deadline(HOUR, clock, || true);
    assert!(tokio::time::timeout(CLOCK_CHECK * 5, wait).await.unwrap());
    assert!(!wait_for_deadline(HOUR, || 0, || false).await, "answered");
}

#[tokio::test]
async fn an_answer_after_the_deadline_is_too_late() {
    let (_dir, app, pid, _root, asst) = test_app();
    for decision in [Decision::AllowAlways, Decision::Allow, Decision::Deny] {
        let (turn_tx, mut turn_rx) = unbounded_channel();
        let ask = bash_ask("r", PermissionMode::Auto);
        on_request(&app, pid, asst, turn_tx, ask);
        let id = app.perms.pending()[0].request_id.clone();
        let mut open = app.perms.lock();
        open.pending.get_mut(&id).unwrap().req.deadline_ms = Some(now_ms());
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
        opens: None,
        description: None,
        decision_reason: None,
        ask_rule: None,
        allow: Allow::Always,
        mode,
        outlives: false,
    }
}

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
        let deadline = app.perms.pending()[0].deadline_ms.unwrap();
        on_timeout_expired(&app, &id, deadline - 1);
        assert!(turn_rx.try_recv().is_err(), "not yet");
        on_timeout_expired(&app, &id, deadline);
        on_timeout_expired(&app, &id, deadline);
        let decided = turn_rx.try_recv().expect("the turn is told");
        assert!(turn_rx.try_recv().is_err(), "once");
        assert_eq!(decided.stop, stops.then_some(asst));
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

    let first = app.perms.pending()[0].request_id.clone();
    let (other, _turn) = unbounded_channel();
    on_request(&app, pid, asst, other, ask(10_000));
    assert_eq!(app.perms.pending().len(), MAX_OPEN + 1);
    respond(&app, &first, Decision::Deny, None, None).unwrap();
    on_request(&app, pid, asst, tx, ask(10_001));
    assert_eq!(app.perms.pending().len(), MAX_OPEN + 1);
}

#[tokio::test]
async fn a_setting_that_cannot_reach_the_open_questions_is_not_stored() {
    let (_dir, app, pid, _root, asst) = test_app();
    let (tx, _turn) = unbounded_channel();
    on_request(&app, pid, asst, tx, question("q"));
    let mut events = app.events.subscribe();
    let deadline = || app.perms.pending()[0].deadline_ms;
    let stored = || app.store.get_setting("global", QUESTIONS_WAIT_KEY).unwrap();
    app.store
        .set_setting("global", TIMEOUT_KEY, &json!("60"))
        .unwrap();
    let refused = set_questions_wait(&app, &json!(false)).unwrap_err();
    assert!(refused.message.contains(TIMEOUT_KEY), "{refused:?}");
    assert_eq!((stored(), deadline()), (None, None));
    assert!(events.try_recv().is_err());
    app.store
        .set_setting("global", TIMEOUT_KEY, &json!(60))
        .unwrap();
    set_questions_wait(&app, &json!(false)).unwrap();
    assert_eq!(stored(), Some(json!(false)));
    assert!(deadline().is_some());
}

#[tokio::test]
async fn a_request_whose_time_cannot_be_read_is_denied() {
    let (_dir, app, pid, _root, asst) = test_app();
    let (tx, mut turn) = unbounded_channel();
    let ask = || bash_ask("b", PermissionMode::Auto);
    let mut refused = || {
        on_request(&app, pid, asst, tx.clone(), ask());
        assert!(app.perms.pending().is_empty());
        turn.try_recv().unwrap().verdict.unwrap().into_say()
    };
    let key = TIMEOUT_KEY;
    app.store
        .set_setting("global", key, &json!("soon"))
        .unwrap();
    assert_eq!(refused(), Say::Deny(No::Unasked));
    app.store.set_setting("global", key, &json!(null)).unwrap();
    app.store.hide_table("settings", true);
    assert_eq!(refused(), Say::Deny(No::Unasked));
    app.store.hide_table("settings", false);
    on_request(&app, pid, asst, tx.clone(), ask());
    assert_eq!(app.perms.pending().len(), 1);
}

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
        match &ev.event {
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
        matches!(&e.event, Event::PermissionResolved { allowed: false, outcome, .. }
            if *outcome == Some(PermissionOutcome::Cancelled))
    });
    assert!(told, "every client drops the card");
    let late = respond(&app, &public, Decision::Allow, None, None);
    assert_eq!(late.unwrap_err().code, ErrorCode::NotFound);
    withdraw(&app, id);
    assert!(turn_rx.try_recv().is_err());
}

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
            if let Event::PermissionResolved { reason, .. } = &events.try_recv().unwrap().1.event {
                break reason.clone();
            }
        };
        assert_eq!(reason, said, "{allow:?}");
    }
}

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
        (
            No::Because("not\nnow".into()),
            "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it \
             was a file edit, the new_string was NOT written to the file). To tell you how to proceed, \
             the user said:\nnot\nnow",
        ),
        (
            No::PutOff,
            "The user put this off: go on without it for now",
        ),
        (No::TimedOut, "Timed out waiting for approval in Clerse"),
        (
            No::Away,
            "The user is away. Decide yourself and say what you assumed. This is not a yes to anything \
             that needs their permission.",
        ),
    ] {
        assert_eq!(
            read(Say::Deny(no)),
            answer(json!({"behavior": "deny", "message": message}))
        );
    }
}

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
    let decided = asks.decided().await;
    assert!(decided.verdict.is_some(), "still to be said to the CLI");
    let second = of("tu_agent's second").unwrap();
    respond(&app, &second, Decision::Allow, None, None).unwrap();
    drop(asks);
    assert!(app.perms.pending().is_empty());
    let decided = decided_in_log(&app);
    let ids: Vec<_> = decided.iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [&answered]);
}

fn question(request_id: &str) -> Ask {
    Ask {
        tool_name: "AskUserQuestion".into(),
        kind: ToolKind::Question,
        input: json!({"questions": [{"question": "Which?", "options": [{"label": "A"}]}]}),
        allow: Allow::Once,
        ..bash_ask(request_id, PermissionMode::Auto)
    }
}

fn only_to_decline(request_id: &str) -> Ask {
    Ask {
        allow: Allow::No,
        ..question(request_id)
    }
}

fn set_wait(app: &Arc<App>, waits: bool) {
    set_questions_wait(app, &json!(waits)).unwrap();
}

#[tokio::test]
async fn only_a_question_of_a_chat_waits() {
    let (_dir, app, pid, _root, asst) = test_app();
    let (tx, _turn) = unbounded_channel();
    let has_deadline = |ask: Ask| {
        on_request(&app, pid, asst, tx.clone(), ask);
        let asked = app.perms.pending().pop().unwrap();
        app.perms.lock().pending.clear();
        asked.deadline_ms.is_some()
    };
    let of_an_agent = || Ask {
        started_by: Some(asst),
        ..question("a")
    };
    assert!(!has_deadline(question("q")));
    assert!(has_deadline(of_an_agent()));
    assert!(has_deadline(bash_ask("b", PermissionMode::Auto)));
    assert!(has_deadline(only_to_decline("d")));
    set_wait(&app, false);
    assert!(has_deadline(question("q")));
    set_wait(&app, true);
    assert!(!has_deadline(question("q")));
}

#[tokio::test]
async fn an_open_question_follows_the_setting_at_once() {
    let (_dir, app, pid, _root, asst) = test_app();
    let (tx, mut turn) = unbounded_channel();
    on_request(
        &app,
        pid,
        asst,
        tx.clone(),
        bash_ask("b", PermissionMode::Auto),
    );
    let command = app.perms.pending().remove(0);
    on_request(&app, pid, asst, tx, question("q"));
    let mut events = app.events.subscribe();
    let mut told = || {
        let (_, event) = events.try_recv().ok()?;
        match &event.event {
            Event::PermissionDeadline {
                request_id,
                deadline_ms,
                counts_from,
            } => Some((request_id.clone(), *deadline_ms, *counts_from)),
            other => panic!("{other:?}"),
        }
    };
    let asked = || app.perms.pending().pop().unwrap();
    let id = asked().request_id;
    let before = now_ms();
    set_wait(&app, false);
    let (from, to) = asked().span().unwrap();
    assert!(from >= before && to - from == 60_000, "all of its time");
    assert_eq!(told(), Some((id.clone(), Some(to), Some(from))));
    set_wait(&app, false);
    assert_eq!(
        (told(), asked().span()),
        (None, Some((from, to))),
        "no news"
    );
    set_wait(&app, true);
    assert_eq!(told(), Some((id.clone(), None, None)));
    assert_eq!((asked().deadline_ms, asked().counts_from), (None, None));
    on_timeout_expired(&app, &id, to);
    assert!(turn.try_recv().is_err());
    assert_eq!(app.perms.pending()[0], command, "a permission is as it was");
}

#[tokio::test]
async fn an_unanswered_question_is_handed_back_and_the_turn_goes_on() {
    let (_dir, app, pid, _root, asst) = test_app();
    let stop = json!("stop");
    app.store
        .set_setting("global", ON_TIMEOUT_KEY, &stop)
        .unwrap();
    set_wait(&app, false);
    let (tx, mut turn) = unbounded_channel();
    on_request(&app, pid, asst, tx, question("q"));
    let id = app.perms.pending()[0].request_id.clone();
    on_timeout_expired(&app, &id, i64::MAX);
    let decided = turn.try_recv().unwrap();
    assert_eq!(decided.stop, None);
    assert_eq!(decided.update.unwrap().outcome, PermissionOutcome::TimedOut);
    assert_eq!(decided.verdict.unwrap().into_say(), Say::Deny(No::Away));
}

#[tokio::test]
async fn a_question_that_can_only_be_declined_times_out_as_a_permission() {
    let (_dir, app, pid, _root, asst) = test_app();
    for stop in [false, true] {
        let value = json!(if stop { "stop" } else { "continue" });
        app.store
            .set_setting("global", ON_TIMEOUT_KEY, &value)
            .unwrap();
        let (tx, mut turn) = unbounded_channel();
        on_request(&app, pid, asst, tx, only_to_decline("d"));
        let id = app.perms.pending()[0].request_id.clone();
        on_timeout_expired(&app, &id, i64::MAX);
        let decided = turn.try_recv().expect("it has a deadline");
        assert_eq!(decided.verdict.unwrap().into_say(), Say::Deny(No::TimedOut));
        assert_eq!(decided.stop, stop.then_some(asst));
    }
}

#[tokio::test]
async fn an_always_that_cannot_be_stored_allows_once_and_says_so() {
    let (dir, app, pid, _root, asst) = test_app();
    let db = rusqlite::Connection::open(dir.path().join("perms.db")).unwrap();
    let full = "CREATE TRIGGER full BEFORE INSERT ON allow_rules
                BEGIN SELECT RAISE(ABORT, 'no room'); END";
    db.execute_batch(full).unwrap();
    let (turn_tx, mut turn_rx) = unbounded_channel();
    on_request(
        &app,
        pid,
        asst,
        turn_tx,
        bash_ask("r", PermissionMode::Auto),
    );
    let id = app.perms.pending()[0].request_id.clone();
    let mut events = app.events.subscribe();
    let e = respond(&app, &id, Decision::AllowAlways, None, None).unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
    assert!(e.message.contains("this once") && e.message.contains("no room"));
    assert!(next(&mut turn_rx).1.unwrap().contains("allow"));
    let Event::PermissionResolved { reason, .. } = &events.try_recv().unwrap().1.event else {
        panic!("no rule was made, so none is told");
    };
    assert_eq!(reason, "allowed");
}

#[tokio::test]
async fn a_turn_stops_when_it_cannot_be_read_whether_it_should() {
    let (_dir, app, pid, _root, asst) = test_app();
    let (tx, mut turn) = unbounded_channel();
    on_request(&app, pid, asst, tx, bash_ask("r", PermissionMode::Auto));
    let id = app.perms.pending()[0].request_id.clone();
    app.store.hide_table("settings", true);
    on_timeout_expired(&app, &id, i64::MAX);
    assert_eq!(turn.try_recv().unwrap().stop, Some(asst));
}

#[tokio::test]
async fn a_yes_is_forgotten_once_its_call_is_over_and_an_open_ask_is_kept() {
    let (_dir, app, pid, _root, asst) = test_app();
    let mut asks = Asks::new(&app);
    let (said, open) = (
        bash_ask("said", PermissionMode::Auto),
        bash_ask("open", PermissionMode::Auto),
    );
    let said_id = said.id;
    asks.ask(pid, asst, said);
    asks.ask(pid, asst, open);
    let of = |tool: &str| {
        let pending = app.perms.pending();
        let found = pending
            .into_iter()
            .find(|r| r.tool_use_id.as_deref() == Some(tool));
        found.unwrap().request_id
    };
    respond(&app, &of("tu_said"), Decision::Allow, None, None).unwrap();
    assert!(asks.decided().await.verdict.is_some_and(|v| v.is_yes()));
    asks.call_over("tu_said");
    asks.call_over("tu_open");
    assert_eq!(asks.kept(), 1, "the open one stays");
    assert_eq!(asks.yes_not_said(said_id, false, "late"), None);
}

#[tokio::test]
async fn an_ask_that_nobody_answers_is_never_approved() {
    let (_dir, app, pid, _root, asst) = test_app();
    let mut events = app.events.subscribe();
    let ends: [fn(&mut Asks, &Arc<App>); 4] = [
        |asks, _| assert!(asks.turn_over("turn ended").is_empty()),
        |asks, _| asks.call_over("tu_r"),
        |_, app| {
            let id = app.perms.pending()[0].request_id.clone();
            on_timeout_expired(app, &id, i64::MAX);
        },
        |asks, app| {
            let ask = app.perms.lock().pending.values().next().unwrap().ask;
            withdraw(app, ask);
            asks.call_over("tu_r");
        },
    ];
    for end in ends {
        let mut asks = Asks::new(&app);
        asks.ask(pid, asst, bash_ask("r", PermissionMode::Auto));
        end(&mut asks, &app);
        drop(asks);
        assert!(app.perms.pending().is_empty());
    }
    let mut outcomes = vec![];
    while let Ok((_, event)) = events.try_recv() {
        if let Event::PermissionResolved { outcome, .. } = &event.event {
            outcomes.push(*outcome);
        }
    }
    assert_eq!(outcomes.len(), 4, "{outcomes:?}");
    assert!(
        !outcomes.contains(&Some(PermissionOutcome::Allowed)),
        "{outcomes:?}"
    );
    assert_eq!(app.store.allow_rules().unwrap(), []);
}

fn last_told(app: &App) -> (PermissionOutcome, String) {
    let row = app.store.logged("permission_resolved").unwrap().remove(0);
    match serde_json::from_str(&row).unwrap() {
        Event::PermissionResolved {
            allowed: false,
            outcome: Some(outcome),
            reason,
            ..
        } => (outcome, reason),
        other => panic!("{other:?}"),
    }
}

fn on_phone() -> (PermissionOutcome, String) {
    (PermissionOutcome::Unknown, "answered on your phone".into())
}

fn outcome_of(update: Option<PermUpdate>) -> Option<PermissionOutcome> {
    update.map(|update| update.outcome)
}

#[tokio::test]
async fn an_answer_on_the_phone_takes_its_own_card_only_and_makes_no_rule() {
    let (_dir, app, pid, _root, asst) = test_app();
    let (mut asks, mut others) = (Asks::new(&app), Asks::new(&app));
    let (ask, other) = (
        bash_ask("r", PermissionMode::Auto),
        bash_ask("other", PermissionMode::Auto),
    );
    let (id, other_id) = (ask.id, other.id);
    asks.ask(pid, asst, ask);
    others.ask(pid, asst, other);
    assert_eq!(asks.phone_answered(other_id), None, "of another chat");
    assert_eq!(asks.phone_answered(AskId::next()), None);
    assert_eq!(app.perms.pending().len(), 2);

    let (node, update) = asks.phone_answered(id).unwrap();
    assert_eq!((node, update.tool_use_id.as_str()), (asst, "tu_r"));
    assert_eq!(update.outcome, PermissionOutcome::Unknown);
    assert_eq!(last_told(&app), on_phone());
    let left = app.perms.pending();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].tool_use_id.as_deref(), Some("tu_other"));
    assert!(asks.rx.try_recv().is_err(), "nothing to say to the CLI");
    let late = respond(
        &app,
        &public_id(asst, id),
        Decision::AllowAlways,
        None,
        None,
    );
    assert_eq!(late.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(app.store.allow_rules().unwrap(), []);
}

#[tokio::test]
async fn when_both_sides_answer_it_is_the_phones_and_only_the_users_always_makes_a_rule() {
    type Ends = fn(&mut Asks) -> Option<PermUpdate>;
    let ends: [Ends; 3] = [
        |asks| {
            let decided = asks.rx.try_recv().unwrap();
            let decided = asks.unless_by_phone(decided);
            assert!(decided.verdict.is_none() && decided.stop.is_none());
            decided.update
        },
        |asks| {
            asks.call_over("tu_r");
            asks.turn_over("turn ended").pop()
        },
        |asks| {
            *asks = Asks::new(&asks.app);
            None
        },
    ];
    for decision in [Decision::Allow, Decision::AllowAlways, Decision::Deny] {
        for (i, end) in ends.iter().enumerate() {
            let (_dir, app, pid, _root, asst) = test_app();
            let mut asks = Asks::new(&app);
            let ask = bash_ask("r", PermissionMode::Auto);
            let id = ask.id;
            asks.ask(pid, asst, ask);
            respond(&app, &public_id(asst, id), decision, None, None).unwrap();
            let (_, update) = asks.phone_answered(id).unwrap();
            assert_eq!(update.outcome, PermissionOutcome::Unknown);
            let update = end(&mut asks);
            if i < 2 {
                assert_eq!(outcome_of(update), Some(PermissionOutcome::Unknown));
            }
            assert_eq!(last_told(&app), on_phone(), "{decision:?}, {i}");
            let rules = app.store.allow_rules().unwrap().len();
            assert_eq!(rules, usize::from(decision == Decision::AllowAlways));
        }
    }
}

#[tokio::test]
async fn a_yes_that_was_said_or_not_changes_nothing_after_the_phones_answer() {
    let (_dir, app, pid, _root, asst) = test_app();
    let mut asks = Asks::new(&app);
    let ask = bash_ask("r", PermissionMode::Auto);
    let id = ask.id;
    asks.ask(pid, asst, ask);
    respond(&app, &public_id(asst, id), Decision::Allow, None, None).unwrap();
    let said = asks.decided().await;
    assert!(said.verdict.is_some_and(|v| v.is_yes()));
    let (_, update) = asks.phone_answered(id).unwrap();
    assert_eq!(update.outcome, PermissionOutcome::Unknown);
    assert_eq!(asks.yes_not_said(id, false, "the process ended"), None);
    assert_eq!(last_told(&app), on_phone());
}

#[tokio::test]
async fn an_answer_on_the_phone_leaves_a_call_that_was_asked_anew() {
    let (_dir, app, pid, _root, asst) = test_app();
    let mut asks = Asks::new(&app);
    let first = bash_ask("r", PermissionMode::Auto);
    let id = first.id;
    asks.ask(pid, asst, first);
    asks.ask(pid, asst, bash_ask("r", PermissionMode::Auto));
    assert_eq!(asks.phone_answered(id), None);
    assert_eq!(last_told(&app), on_phone());
    assert_eq!(app.perms.pending().len(), 1, "the new one waits");
}
