//! The permission bridge: ask, allow always, deny, timeouts, inbox, and the permission modes.

use crate::harness::{
    Client, Env, ask_line, clerse_now, delta_line, init_line, perm_of, result_line, spawns,
    text_start_line, tool_result_line, tool_use_line, wire_code,
};
use clerse_protocol::{Allow, EndReason, ErrorCode, Event, NodeStatus, PermissionOutcome};
use serde_json::{Value, json};

#[tokio::test]
async fn deny_ends_turn_gracefully() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    assert_eq!(
        (req.tool_name.as_str(), req.node_id),
        ("Write", started["assistant_node"]["id"].as_i64().unwrap())
    );
    // A second client sees it as pending on subscribe.
    let mut c2 = env.client().await;
    let pending = c2
        .call("events.subscribe", json!({"project_id": pid}))
        .await;
    assert_eq!(pending[0]["request_id"], json!(req.request_id));
    // Mid-wait, node.list shows the tool as pending, linked to the request by tool_use_id.
    let mid = c.nodes(pid).await;
    assert_eq!(perm_of(&mid).outcome, PermissionOutcome::Pending);
    let tid = req.tool_use_id.clone().expect("request names its tool");
    assert!(mid[1].content.tools.iter().any(|t| t.id == tid));

    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    let resolved = c
        .wait_event(|e| matches!(e, Event::PermissionResolved { .. }))
        .await;
    let Event::PermissionResolved {
        allowed,
        tool_use_id,
        outcome,
        resolved_at,
        ..
    } = resolved
    else {
        unreachable!()
    };
    assert!(!allowed);
    assert_eq!(
        (tool_use_id.as_deref(), outcome),
        (Some(tid.as_str()), Some(PermissionOutcome::Denied))
    );
    c.wait_event(|e| {
        matches!(
            e,
            Event::Result {
                is_error: false,
                ..
            }
        )
    })
    .await;
    assert!(
        env.log().contains(r#""behavior":"deny""#),
        "log:\n{}",
        env.log()
    );
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes[1].status, NodeStatus::Done);
    let p = perm_of(&nodes);
    assert_eq!(p.outcome, PermissionOutcome::Denied);
    assert_eq!(p.message, None, "nothing was written");
    assert_eq!(p.resolved_at, resolved_at);
    assert!(p.resolved_at.unwrap() >= p.requested_at);
    let again = c
        .try_call(
            "permission.respond",
            json!({"request_id": req.request_id, "decision": "allow"}),
        )
        .await;
    assert_eq!(again.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn ask_user_question_answers_pass_through() {
    let env = Env::new("ask").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "ask me"}))
        .await;
    let req = c.control_request().await;
    assert_eq!(req.tool_name, "AskUserQuestion");
    assert_eq!(req.allow, clerse_protocol::Allow::Once);
    let mut input = req.input.clone();
    input["answers"] = json!({"Do you prefer red or blue?": "Blue"});
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "allow", "updated_input": input}),
    )
    .await;
    assert!(c.resolved().await.0);
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert_eq!(
        perm_of(&c.nodes(pid).await).outcome,
        PermissionOutcome::Allowed
    );
    let log = env.log();
    let resp = log
        .lines()
        .find(|l| l.contains("control_response"))
        .expect("response logged");
    assert!(
        resp.contains(r#""behavior":"allow""#)
            && resp.contains(r#""answers":{"Do you prefer red or blue?":"Blue"}"#),
        "{resp}"
    );
}

#[tokio::test]
async fn unanswered_request_is_denied_after_timeout() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "permission_timeout_secs", "value": 1}),
    )
    .await;
    assert_eq!(
        c.call(
            "settings.get",
            json!({"scope": "global", "key": "permission_timeout_secs"})
        )
        .await,
        json!(1)
    );
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    let (from, to) = req.span().expect("it has a deadline");
    assert!(to - clerse_now() <= 1100);
    // The request says when it was asked: its whole span is the 1 s timeout (H6's bar).
    assert_eq!((req.requested_at, to - from), (Some(from), 1000));
    let (allowed, reason) = c.resolved().await;
    assert!(!allowed && reason.contains("timed out"), "{reason}");
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert_eq!(
        perm_of(&c.nodes(pid).await).outcome,
        PermissionOutcome::TimedOut
    );
    assert!(
        env.log().contains("Timed out waiting for approval"),
        "log:\n{}",
        env.log()
    );
}

#[tokio::test]
async fn allow_always_auto_allows_next_request() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "allow_always"}),
    )
    .await;
    let a1 = c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let Event::Result { node_id: a1, .. } = a1 else {
        unreachable!()
    };

    c.call("turn.send", json!({"node_id": a1, "prompt": "write again"}))
        .await;
    let ev = c
        .wait_event(|e| {
            matches!(
                e,
                Event::ControlRequest(_) | Event::PermissionResolved { allowed: true, .. }
            )
        })
        .await;
    assert!(
        matches!(
            ev,
            Event::PermissionResolved {
                outcome: Some(PermissionOutcome::Allowed),
                ..
            }
        ),
        "should not ask again: {ev:?}"
    );
    // The auto-allowed path publishes the same namespaced id as an asked one.
    let Event::PermissionResolved { request_id, .. } = &ev else {
        unreachable!()
    };
    assert!(
        request_id
            .split_once(':')
            .is_some_and(|(n, _)| n.parse::<i64>().is_ok()),
        "node-prefixed id expected, got {request_id}"
    );
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    // The auto-allowed call (second turn) is `allowed` on its own node.
    let nodes = c.nodes(pid).await;
    let second = nodes.last().unwrap();
    let p = second.content.tools[0].permission.as_ref().unwrap();
    assert_eq!(p.outcome, PermissionOutcome::Allowed);
    assert_eq!(
        env.log().matches(r#""behavior":"allow""#).count(),
        2,
        "log:\n{}",
        env.log()
    );
}

#[tokio::test]
async fn allow_always_is_never_remembered_for_questions() {
    let env = Env::new("ask").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let mut parent = root;
    for _ in 0..2 {
        c.call("turn.send", json!({"node_id": parent, "prompt": "ask me"}))
            .await;
        // Both turns must prompt: the first answer said allow_always, which must not stick.
        let req = c.control_request().await;
        let mut input = req.input.clone();
        input["answers"] = json!({"Do you prefer red or blue?": "Blue"});
        c.call(
            "permission.respond",
            json!({"request_id": req.request_id, "decision": "allow_always", "updated_input": input}),
        )
        .await;
        let Event::Result { node_id, .. } =
            c.wait_event(|e| matches!(e, Event::Result { .. })).await
        else {
            unreachable!()
        };
        parent = node_id;
    }
}

/// What the real CLI asked in the recording `name`, in its order.
fn recorded_asks(name: &str) -> Vec<Value> {
    let path = format!(
        "{}/../../dev/fixtures/claude/{name}.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    let lines = std::fs::read_to_string(path).unwrap();
    let lines = lines.lines().map(|l| serde_json::from_str(l).unwrap());
    lines
        .filter(|l: &Value| l["type"] == "control_request")
        .map(|mut l| l["request"].take())
        .collect()
}

/// Real requests, only their ids are ours. The project's settings had `"ask": ["Bash(python3 *)"]`:
/// python3 alone and as a part of a command is a card each time, although Bash is always allowed by
/// then, and the tool stays allowed for what comes after.
#[tokio::test]
async fn an_ask_rule_of_the_settings_makes_a_card_for_a_tool_always_allowed() {
    let ask = |id: &str, mut request: Value| {
        request["tool_use_id"] = json!(id);
        json!({"type": "control_request", "request_id": id, "request": request}).to_string()
    };
    // Recorded, CLI 2.1.355.
    let usual = json!({"subtype": "can_use_tool", "tool_name": "Bash", "display_name": "Bash",
        "input": {"command": "sh check.sh", "description": "Run check.sh once in the demo directory"},
        "description": "Run check.sh once in the demo directory",
        "permission_suggestions": [{"type": "addRules",
            "rules": [{"toolName": "Bash", "ruleContent": "sh check.sh"}],
            "behavior": "allow", "destination": "localSettings"}],
        "decision_reason": "This command requires approval", "decision_reason_type": "other"});
    let [alone, after_touch, in_a_pipe] = recorded_asks("ask_rule").try_into().unwrap();
    let mut lines = vec![init_line()];
    for (id, request) in [
        ("t1", usual.clone()),
        ("t2", alone),
        ("t3", after_touch),
        ("t4", in_a_pipe),
        ("t5", usual),
    ] {
        lines.extend([tool_use_line(id), ask(id, request)]);
    }
    lines.push(result_line("done"));
    let env = Env::synthetic(&lines).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let always = |id: &str| json!({"request_id": id, "decision": "allow_always"});

    let plain = c.control_request().await;
    assert_eq!((plain.allow, plain.ask_rule), (Allow::Always, None));
    c.call("permission.respond", always(&plain.request_id))
        .await;
    assert_eq!(c.resolved().await, (true, "allowed always".into()));

    for (command, whose) in [
        ("python3 -c 'print(1)'", "project"),
        ("touch a.txt && python3 -c 'print(1)'", "unnamed"),
        ("echo hi | python3 -c 'print(2)'", "unnamed"),
    ] {
        let by_rule = c.control_request().await;
        assert_eq!(by_rule.input["command"], command);
        assert_eq!(by_rule.allow, Allow::Once, "{command}");
        assert_eq!(json!(by_rule.ask_rule), whose, "{command}");
        assert_eq!(by_rule.details, [""; 0]);
        c.call("permission.respond", always(&by_rule.request_id))
            .await;
        assert_eq!(c.resolved().await, (true, "allowed".into()));
    }

    let after = c
        .wait_event(|e| {
            matches!(
                e,
                Event::ControlRequest(_) | Event::PermissionResolved { .. }
            )
        })
        .await;
    assert!(
        matches!(&after, Event::PermissionResolved { reason, .. } if reason.contains("always allowed")),
        "{after:?}"
    );
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let rules = c.call("allow_rule.list", json!({})).await;
    assert_eq!(rules.as_array().unwrap().len(), 1, "{rules}");
    assert_eq!(rules[0]["project_id"], pid);
}

/// H7b (ADR 0012): an "allow always" answer is a stored rule. Every connection hears the list,
/// subscribed or not; the rule still answers after a restart; `allow_rule.delete` and
/// `.restore` change it by id.
#[tokio::test]
async fn allow_always_is_kept_across_a_restart_until_it_is_removed() {
    let mut env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut watcher = env.client().await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "allow_always"}),
    )
    .await;
    let rules_of = |e: Event| match e {
        Event::AllowRulesUpdated { rules } => rules,
        _ => unreachable!(),
    };
    let is_rules = |e: &Event| matches!(e, Event::AllowRulesUpdated { .. });
    let rules = rules_of(watcher.wait_event(is_rules).await);
    assert_eq!(
        rules
            .iter()
            .map(|r| (r.project_id, r.tool.as_str()))
            .collect::<Vec<_>>(),
        [(pid, "Write")]
    );
    let Event::Result { node_id: a1, .. } =
        c.wait_event(|e| matches!(e, Event::Result { .. })).await
    else {
        unreachable!()
    };
    drop((c, watcher));

    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let listed: Vec<clerse_protocol::AllowRule> =
        serde_json::from_value(c.call("allow_rule.list", json!({})).await).unwrap();
    assert_eq!(listed, rules);
    c.call("turn.send", json!({"node_id": a1, "prompt": "write again"}))
        .await;
    let ev = c
        .wait_event(|e| {
            matches!(
                e,
                Event::ControlRequest(_) | Event::PermissionResolved { .. }
            )
        })
        .await;
    assert!(
        matches!(
            ev,
            Event::PermissionResolved {
                outcome: Some(PermissionOutcome::Allowed),
                ..
            }
        ),
        "the rule answers after a restart: {ev:?}"
    );
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;

    let id = rules[0].id;
    c.call("allow_rule.delete", json!({"rule_id": id})).await;
    assert_eq!(rules_of(c.wait_event(is_rules).await), []);
    let again = c
        .try_call("allow_rule.delete", json!({"rule_id": id}))
        .await;
    assert_eq!(again.unwrap_err().0, wire_code(ErrorCode::NotFound));
    c.call("allow_rule.restore", json!({"rule_id": id})).await;
    assert_eq!(rules_of(c.wait_event(is_rules).await), rules);
    let unknown = c
        .try_call("allow_rule.restore", json!({"rule_id": id + 100}))
        .await;
    assert_eq!(unknown.unwrap_err().0, wire_code(ErrorCode::NotFound));
}

/// H7b: `global/permission_on_timeout = stop` ("Deny and stop") times the request out AND stops
/// its turn, the CLI never answered; anything but `continue`, `stop` or null is refused.
#[tokio::test]
async fn a_timeout_set_to_stop_denies_the_request_and_stops_the_turn() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let set = |v: Value| json!({"scope": "global", "key": "permission_on_timeout", "value": v});
    let bad = c.try_call("settings.set", set(json!("later"))).await;
    assert_eq!(bad.unwrap_err().0, wire_code(ErrorCode::BadRequest));
    c.call("settings.set", set(Value::Null)).await;
    c.call("settings.set", set(json!("stop"))).await;
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "permission_timeout_secs", "value": 1}),
    )
    .await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    c.control_request().await;
    let (allowed, reason) = c.resolved().await;
    assert!(!allowed && reason.contains("timed out"), "{reason}");
    let end = c
        .wait_event(|e| matches!(e, Event::Error { .. } | Event::Result { .. }))
        .await;
    assert!(
        matches!(
            end,
            Event::Error {
                reason: Some(EndReason::Cancelled),
                ..
            }
        ),
        "{end:?}"
    );
    let nodes = c.nodes(pid).await;
    let a = nodes.last().unwrap();
    assert_eq!(
        (a.status, a.content.end),
        (NodeStatus::Error, Some(EndReason::Cancelled))
    );
    assert_eq!(perm_of(&nodes).outcome, PermissionOutcome::TimedOut);
    assert!(
        !env.log().contains("control_response"),
        "the CLI got no answer to act on:\n{}",
        env.log()
    );
}

/// What reads a setting would stop at a value of another type, so it is refused with what it must be.
#[tokio::test]
async fn a_setting_of_the_wrong_type_is_refused() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let boolean = ("true, false or null", json!(false));
    for (key, (must_be, right), wrong) in [
        (
            "permission_timeout_secs",
            ("a number or null", json!(30)),
            json!("60"),
        ),
        (
            "permission_on_timeout",
            (r#""continue", "stop" or null"#, json!("stop")),
            json!(1),
        ),
        ("questions_wait", boolean.clone(), json!("no")),
        ("context_by_resume", boolean, json!(0)),
        ("claude_bin", ("a string or null", json!("/x")), json!(1)),
    ] {
        let set = |value: Value| json!({"scope": "global", "key": key, "value": value});
        let (code, why) = c.try_call("settings.set", set(wrong)).await.unwrap_err();
        assert_eq!(code, wire_code(ErrorCode::BadRequest));
        assert_eq!(why, format!("{key} must be {must_be}"));
        for value in [right, Value::Null] {
            c.call("settings.set", set(value.clone())).await;
            let get = json!({"scope": "global", "key": key});
            assert_eq!(c.call("settings.get", get).await, value);
        }
    }
}

/// A question waits; a client that comes back sees it so. Turned to "Don't wait" by another client,
/// everybody hears its deadline, then the CLI that the user is away, and the reply ends well.
#[tokio::test]
async fn a_question_waits_until_another_client_says_it_should_not() {
    let env = Env::new("ask").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let set = |key: &str, value: Value| json!({"scope": "global", "key": key, "value": value});
    for (key, value) in [
        ("permission_timeout_secs", json!(1)),
        ("permission_on_timeout", json!("stop")),
    ] {
        c.call("settings.set", set(key, value)).await;
    }
    c.call("turn.send", json!({"node_id": root, "prompt": "ask me"}))
        .await;
    let req = c.control_request().await;
    assert_eq!(req.deadline_ms, None);
    let mut other = env.client().await;
    let subscribe = json!({"project_id": pid});
    let pending = other.call("events.subscribe", subscribe.clone()).await;
    assert!(pending[0].get("deadline_ms").is_none(), "{pending}");
    other
        .call("settings.set", set("questions_wait", json!(false)))
        .await;
    let told = c.wait_event(|e| matches!(e, Event::PermissionDeadline { .. }));
    let Event::PermissionDeadline {
        request_id,
        deadline_ms: Some(at),
        counts_from: Some(from),
    } = told.await
    else {
        panic!("no deadline")
    };
    assert_eq!((&request_id, at - from), (&req.request_id, 1000));
    let (allowed, reason) = c.resolved().await;
    assert!(!allowed && reason.contains("timed out"), "{reason}");
    let end = c.wait_event(|e| matches!(e, Event::Error { .. } | Event::Result { .. }));
    let end = end.await;
    assert!(
        matches!(
            end,
            Event::Result {
                is_error: false,
                ..
            }
        ),
        "{end:?}"
    );
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.last().unwrap().status, NodeStatus::Done);
    assert_eq!(perm_of(&nodes).outcome, PermissionOutcome::TimedOut);
    let says = r#""message":"The user is away. Decide yourself and say what you assumed. This is not a yes to anything that needs their permission.""#;
    assert!(env.log().contains(says), "log:\n{}", env.log());
}

#[tokio::test]
async fn cancel_during_pending_permission_then_new_turn_works() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    // Nothing running: no-op.
    assert_eq!(c.call("turn.cancel", json!({})).await, Value::Null);

    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    c.control_request().await;
    assert_eq!(c.call("turn.cancel", json!({})).await, Value::Null);

    let (allowed, reason) = c.resolved().await;
    assert!(!allowed && reason == "turn cancelled", "{reason}");
    let ev = c.wait_event(|e| matches!(e, Event::Error { .. })).await;
    assert!(
        matches!(&ev, Event::Error { node_id: Some(n), message, .. } if *n == aid && message == "cancelled")
    );
    let a = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == aid)
        .unwrap();
    assert_eq!(a.status, NodeStatus::Error);
    assert_eq!(a.content.error.as_deref(), Some("cancelled"));
    assert!(a.content.finished_at.unwrap() >= a.created_at);
    assert_eq!(a.content.end, Some(EndReason::Cancelled));
    let p = a.content.tools[0].permission.as_ref().unwrap();
    assert_eq!(
        p.outcome,
        PermissionOutcome::Cancelled,
        "asked, never answered"
    );
    assert!(p.resolved_at.unwrap() >= p.requested_at);
    assert!(matches!(
        ev,
        Event::Error {
            reason: Some(EndReason::Cancelled),
            ..
        }
    ));
    assert_eq!(c.call("turn.cancel", json!({})).await, Value::Null);

    // Busy was released before the error event, so a new turn starts at once.
    c.call("turn.send", json!({"node_id": aid, "prompt": "again"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
}

#[tokio::test]
async fn permission_events_cross_projects_and_node_list_is_live() {
    let env = Env::synthetic(&[
        init_line(),
        text_start_line(),
        delta_line("Hel"),
        delta_line("lo"),
        ask_line("r1"),
    ])
    .await;
    let mut a = env.client().await;
    let (pid_a, root) = a.setup(&env.proj()).await;
    // Second client views another project.
    let other = env.dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let mut b = env.client().await;
    let pid_b = b.call("project.add", json!({"path": other})).await["id"]
        .as_i64()
        .unwrap();
    assert_ne!(pid_a, pid_b);
    b.call("events.subscribe", json!({"project_id": pid_b}))
        .await;

    a.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let req = b.control_request().await;
    let node = format!("{}:", req.node_id);
    let ours = req.request_id.strip_prefix(&node).expect(&req.request_id);
    assert!(ours.parse::<u64>().is_ok(), "not the CLI's id: {ours}");

    // Mid-turn, mid-block: node.list text is the deltas so far.
    let nodes = a.nodes(pid_a).await;
    assert_eq!(nodes.last().unwrap().content.text, "Hello");

    // subscribe returns pending from other projects.
    let pending = b
        .call("events.subscribe", json!({"project_id": pid_b}))
        .await;
    assert_eq!(pending[0]["request_id"], json!(req.request_id));

    // B answers A's request; both see it resolved.
    b.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    assert!(!b.resolved().await.0);
    assert!(!a.resolved().await.0);
}

/// It missed the card's event, and was told nothing: the turn waited for an answer nobody was
/// asked for.
#[tokio::test]
async fn a_client_that_fell_behind_is_disconnected_and_finds_the_card_when_it_is_back() {
    let pieces: Vec<String> = (0..6000).map(|i| format!("{i:0500}")).collect();
    let mut lines = vec![init_line(), text_start_line()];
    lines.extend(pieces.iter().map(|p| delta_line(p)));
    lines.push(ask_line("r1"));
    let env = Env::synthetic(&lines).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut slow = env.client().await;
    let subscribe = json!({"project_id": pid});
    slow.call("events.subscribe", subscribe.clone()).await;

    c.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let req = c.control_request().await;
    // It reads now: what was on its way, and then the end instead of a gap. The last line may be cut.
    let mut got = 0;
    while let Ok(Some(line)) = slow.lines.next_line().await {
        assert!(!line.contains("control_request"), "{line}");
        got += usize::from(line.contains("assistant_delta"));
    }
    assert!(0 < got && got < pieces.len(), "{got}");

    let mut back = env.client().await;
    let pending = back.call("events.subscribe", subscribe).await;
    assert_eq!(pending[0]["request_id"], json!(req.request_id));
    let reply = back.nodes(pid).await.pop().unwrap();
    assert_eq!(reply.content.text, pieces.concat());
}

#[tokio::test]
async fn a_request_without_tool_use_id_still_works() {
    // Synthetic: a can_use_tool line the CLI sent without `tool_use_id` (or for an unknown tool,
    // as a subagent's would be). Nothing is annotated; the turn still completes.
    let ask = json!({"type":"control_request","request_id":"r1","request":{
        "subtype":"can_use_tool","tool_name":"Bash","input":{"command":"x"}}})
    .to_string();
    let env = Env::synthetic(&[init_line(), tool_use_line("t1"), ask, result_line("done")]).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let req = c.control_request().await;
    assert_eq!(req.tool_use_id, None);
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "allow"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Done);
    assert!(a.content.tools.iter().all(|t| t.permission.is_none()));
}

#[tokio::test]
async fn a_request_that_arrives_before_its_tool_use_is_still_recorded_on_the_tool() {
    // Synthetic order: can_use_tool, (answered), then the tool_use and a denied result:
    // the request found no tool on the node, so no `permission` was ever stored.
    let ask = json!({"type":"control_request","request_id":"r1","request":{
        "subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"t1","input":{"command":"x"}}})
    .to_string();
    let env = Env::synthetic(&[
        init_line(),
        ask,
        tool_use_line("t1"),
        tool_result_line("t1"),
        result_line("done"),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let p = perm_of(&c.nodes(pid).await);
    assert_eq!(p.outcome, PermissionOutcome::Denied);
    assert!(p.resolved_at.unwrap() >= p.requested_at);
}

#[tokio::test]
async fn deny_with_written_reason_reaches_the_cli() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "run cmd"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();

    let Event::ControlRequest(req) = c
        .wait_event(|e| matches!(e, Event::ControlRequest(_)))
        .await
    else {
        unreachable!()
    };

    c.call(
        "permission.respond",
        json!({
            "request_id": req.request_id,
            "decision": "deny",
            "message": "  use rg instead of grep  "
        }),
    )
    .await;

    let Event::PermissionResolved {
        allowed,
        reason,
        outcome,
        message,
        ..
    } = c
        .wait_event(|e| matches!(e, Event::PermissionResolved { .. }))
        .await
    else {
        unreachable!()
    };
    assert!(!allowed);
    assert_eq!(outcome, Some(PermissionOutcome::Denied));
    assert_eq!(reason, "use rg instead of grep");
    assert_eq!(message.as_deref(), Some("use rg instead of grep"));

    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
        .await;
    // Kept with the tool call, so it shows after a restart too.
    let p = perm_of(&c.nodes(pid).await);
    assert_eq!(p.message.as_deref(), Some("use rg instead of grep"));

    // Verify the exact control_response written to fake-claude's stdin carried the custom message.
    let log = env.log();
    let deny_resp: Value = log
        .lines()
        .filter_map(|l| l.strip_prefix("stdin "))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["type"] == "control_response")
        .expect("fake-claude must receive a control_response");
    assert_eq!(deny_resp["response"]["response"]["behavior"], "deny");
    assert_eq!(
        deny_resp["response"]["response"]["message"],
        "use rg instead of grep"
    );
}

// ---------- inbox ----------

#[tokio::test]
async fn the_inbox_lists_pending_requests_and_keeps_decisions_across_restarts() {
    let mut env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let t0 = clerse_now();
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "write it"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    let req = c.control_request().await;
    let inbox = c.call("inbox.list", json!({})).await;
    assert_eq!(inbox["pending"][0]["request_id"], req.request_id.as_str());
    assert_eq!(inbox["decided"], json!([]));
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
        .await;
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let inbox = c.call("inbox.list", json!({"since": t0})).await;
    assert_eq!(inbox["pending"], json!([]));
    let d = &inbox["decided"][0];
    assert_eq!(inbox["decided"].as_array().unwrap().len(), 1, "{inbox}");
    assert_eq!(d["request"]["tool_name"], "Write");
    assert_eq!(d["request"]["node_id"], aid);
    assert_eq!(
        (d["outcome"].as_str(), d["reason"].as_str()),
        (Some("denied"), Some("denied"))
    );
    assert!(d["resolved_at"].as_i64().unwrap() >= t0);
    // "Decided today": nothing after a later cutoff.
    let later = c.call("inbox.list", json!({"since": i64::MAX})).await;
    assert_eq!(later["decided"], json!([]));
}

// ---------- permission modes: Auto, Bypass (ADR 0023) ----------

#[tokio::test]
async fn a_message_says_the_mode_its_turn_ran_in() {
    use clerse_protocol::PermissionMode::{Auto, Bypass};
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let (u2, _) = c.turn_with(a1, "two", json!({})).await;
    let nodes = c.nodes(pid).await;
    let mode = |id| {
        let n = nodes.iter().find(|n| n.id == id).unwrap();
        n.content.permission_mode
    };
    assert_eq!((mode(root), mode(u2)), (Some(Auto), Some(Bypass)));
    // A turn takes no mode of its own.
    let sent = json!({"node_id": a1, "prompt": "try", "permission_mode": "bypass"});
    let u3 = c.call("turn.send", sent).await["user_node"].clone();
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert_eq!(u3["content"]["permission_mode"], "bypass", "its chat's");
    c.call("chat.set_mode", json!({"node_id": root, "mode": "auto"}))
        .await;
    let sent = json!({"node_id": a1, "prompt": "try", "permission_mode": "bypass"});
    let u4 = c.call("turn.send", sent).await["user_node"].clone();
    assert_eq!(u4["content"]["permission_mode"], "auto");
}

#[tokio::test]
async fn a_tool_the_cli_ran_without_asking_has_no_permission() {
    // Real recording `plan.ndjson`: the CLI wrote ~/.claude/plans/... with no
    // `can_use_tool`. The daemon must record that as it happened: a Write with no permission,
    // no card, a done turn.
    let env = Env::new("plan").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let aid = c.turn(root, "plan a note").await;
    assert!(
        !c.events
            .iter()
            .any(|e| matches!(e, Event::ControlRequest(_)))
    );
    let nodes = c.nodes(pid).await;
    let n = nodes.iter().find(|n| n.id == aid).unwrap();
    assert_eq!(n.status, NodeStatus::Done);
    assert!(!n.content.text.is_empty());
    let write = n
        .content
        .tools
        .iter()
        .find(|t| t.name == "Write")
        .expect("the plan-file write");
    assert!(
        write.input["file_path"]
            .as_str()
            .unwrap()
            .contains("/.claude/plans/"),
        "{write:?}"
    );
    assert_eq!(write.permission, None, "it never reached the bridge");
}

/// Bypass reaches the CLI only from `chat.set_mode` on that window: a fresh chat is in Auto, and
/// no setting sets a mode. Changing the mode evicts the window's parked live process.
#[tokio::test]
async fn bypass_reaches_the_cli_only_via_chat_set_mode_for_that_window() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": root})).await,
        json!({"node_id": root, "mode": "auto"})
    );

    // Global settings or direct window:* writes via `settings.set` cannot set permission mode.
    for (scope, key) in [
        ("global", "permission_mode"),
        (&format!("window:{root}"), "permission_mode"),
        (&format!("window:{root}"), "other"),
    ] {
        let err = c
            .try_call(
                "settings.set",
                json!({"scope": scope, "key": key, "value": "bypass"}),
            )
            .await
            .unwrap_err();
        assert_eq!(err.0, wire_code(ErrorCode::BadRequest), "{scope}/{key}");
    }
    // Even arbitrary global settings are ignored for permission mode.
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "default_permission_mode", "value": "bypass"}),
    )
    .await;

    // Two turns share one live process in Auto.
    let a1 = c.turn(root, "first").await;
    assert!(
        env.argv(0).contains("--permission-mode auto"),
        "{}",
        env.argv(0)
    );
    let a2 = c.turn(a1, "second").await;
    assert_eq!(spawns(&env), 1, "same mode reuses live process");

    // Switching the window to Bypass spawns `--permission-mode bypassPermissions`.
    let set = c
        .call("chat.set_mode", json!({"node_id": a2, "mode": "bypass"}))
        .await;
    assert_eq!(
        set,
        json!({"node_id": root, "mode": "bypass", "bypass_cli": "claude"})
    );
    c.wait_event(|e| {
        matches!(
            e,
            Event::ChatModeUpdated {
                node_id,
                mode: clerse_protocol::PermissionMode::Bypass, .. } if *node_id == root
        )
    })
    .await;
    let a3 = c.turn(a2, "third").await;
    assert_eq!(spawns(&env), 2, "a mode change must respawn, not reuse");
    assert!(
        env.argv(1).contains("--permission-mode bypassPermissions"),
        "{}",
        env.argv(1)
    );

    // And back.
    c.call("chat.set_mode", json!({"node_id": a3, "mode": "auto"}))
        .await;
    c.turn(a3, "fourth").await;
    assert!(
        env.argv(2).contains("--permission-mode auto"),
        "{}",
        env.argv(2)
    );
    c.call("chat.set_mode", json!({"node_id": a3, "mode": "bypass"}))
        .await;

    // A brand-new chat in the same project still starts in Auto.
    let root2 = c.call("branch.create", json!({"project_id": pid})).await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": root2})).await,
        json!({"node_id": root2, "mode": "auto"})
    );
    c.turn(root2, "fresh chat").await;
    assert!(
        env.argv(3).contains("--permission-mode auto"),
        "{}",
        env.argv(3)
    );
}

/// No client can set the mode of an agent's own chat, nor get round that by a branch made in it.
#[tokio::test]
async fn the_mode_of_an_agents_own_chat_cannot_be_set() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "start an agent").await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    // Nothing writes an agent's own chat yet: this is the one its driver would store.
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db.execute(
        "INSERT INTO agents (project_id, chat_id, parent_node_id, tool_call_id, status, info_json, started_at)
         VALUES (?1, ?2, ?3, 't1', 'done', '{}', 1)",
        [pid, root, reply],
    )
    .unwrap();
    let agent = db.last_insert_rowid();
    let add = |parent: Option<i64>, role: &str| {
        db.execute(
            "INSERT INTO nodes (project_id, parent_id, role, status, content_json, created_at, updated_at, account_id, agent_id)
             SELECT project_id, ?1, ?2, 'done', '{}', 1, 1, account_id, ?3 FROM nodes WHERE id = ?4",
            rusqlite::params![parent, role, agent, root],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let first = add(None, "user");
    let said = add(Some(first), "assistant");
    // A database from before ADR 0031 can hold branches of it; nobody can make one now.
    let branch = add(Some(said), "user");
    let beside = add(None, "user");
    for from in [
        json!({"project_id": pid, "parent_id": said}),
        json!({"project_id": pid, "message_id": first}),
    ] {
        let refused = c.try_call("branch.create", from).await;
        assert_eq!(refused.unwrap_err().0, "bad_request");
    }
    let listed: Vec<_> = c.nodes(pid).await.iter().map(|n| n.id).collect();
    assert_eq!(listed, [root, reply], "no chat of the project");

    let stored = || -> Vec<(String, String)> {
        (db.prepare(
            "SELECT scope, value_json FROM settings WHERE key = 'permission_mode' ORDER BY scope",
        ))
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    let before = stored();
    for (node, mode) in [
        (first, "bypass"),
        (said, "bypass"),
        (branch, "bypass"),
        (beside, "bypass"),
        (first, "auto"),
    ] {
        let err = c
            .try_call("chat.set_mode", json!({"node_id": node, "mode": mode}))
            .await
            .unwrap_err();
        assert_eq!(err.0, wire_code(ErrorCode::BadRequest));
        assert!(err.1.contains("belongs to an agent"), "{}", err.1);
        let read = c.call("chat.get_mode", json!({"node_id": node})).await;
        assert_eq!(read["mode"], "auto");
    }
    assert_eq!(stored(), before);
}

/// The mode the turn of message `id` ran in.
async fn ran_in(c: &mut Client, pid: i64, id: i64) -> clerse_protocol::PermissionMode {
    let nodes = c.nodes(pid).await;
    let n = nodes.iter().find(|n| n.id == id).unwrap();
    n.content.permission_mode.unwrap()
}

/// A new branch keeps the mode of the chat it is made from (ADR 0023, owner), and from then on the
/// two are apart. A retry is no branch: it runs in its window.
#[tokio::test]
async fn branches_forks_and_btw_branches_keep_their_chats_mode() {
    use clerse_protocol::PermissionMode::{Auto, Bypass};
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    // Put the parent chat in Bypass and run two turns: root -> a1 -> u2 -> a2.
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let a1 = c.turn(root, "turn one").await;
    let (u2, a2) = c.turn_with(a1, "turn two", json!({})).await;

    // `branch.create` from the tip, and from an older reply: clients hear of the mode.
    let mut branches = vec![];
    for parent in [a2, a1] {
        let from = json!({"project_id": pid, "parent_id": parent});
        let b = c.call("branch.create", from).await["id"].as_i64().unwrap();
        c.wait_event(
            |e| matches!(e, Event::ChatModeUpdated { node_id, mode: Bypass, .. } if *node_id == b),
        )
        .await;
        assert_eq!(
            c.call("chat.get_mode", json!({"node_id": b})).await,
            json!({"node_id": b, "mode": "bypass", "bypass_cli": "claude"})
        );
        let reply = c.turn(b, "in the branch").await;
        assert_eq!(ran_in(&mut c, pid, b).await, Bypass);
        branches.push((b, reply));
    }

    // A direct fork: `turn.send` on `a1`, which `u2` already continues.
    let (fork, _) = c.turn_with(a1, "direct fork", json!({})).await;
    assert_eq!(ran_in(&mut c, pid, fork).await, Bypass);

    // `aside.branch` of a finished btw.
    let aside = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick q"}))
        .await["id"]
        .clone();
    c.wait_event(|e| {
        matches!(e, Event::AsideUpdated { aside: a } if a.id == aside && a.status == NodeStatus::Done)
    })
    .await;
    let branched = c.call("aside.branch", json!({"aside_id": aside})).await;
    let btw = branched["branch_node_id"].as_i64().unwrap();
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": btw})).await,
        json!({"node_id": btw, "mode": "bypass", "bypass_cli": "claude"})
    );

    // A branch's mode is its own: the chat it left stays in Bypass, a retry there too.
    let (b, b_reply) = branches[0];
    c.call("chat.set_mode", json!({"node_id": b, "mode": "auto"}))
        .await;
    let before = spawns(&env);
    let (in_branch, _) = c.turn_with(b_reply, "again", json!({})).await;
    assert_eq!(ran_in(&mut c, pid, in_branch).await, Auto);
    assert!(
        env.argv(before).contains("--permission-mode auto"),
        "{}",
        env.argv(before)
    );
    for message in [u2, root] {
        let started = c.call("turn.resend", json!({"node_id": message})).await;
        let reply = started["assistant_node"]["id"].as_i64().unwrap();
        c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == reply))
            .await;
        let retry = started["user_node"]["id"].as_i64().unwrap();
        assert_eq!(ran_in(&mut c, pid, retry).await, Bypass);
    }

    // A branch of the branch in Auto is in Auto, and so is one beside a chat's first message.
    c.call("chat.set_mode", json!({"node_id": root, "mode": "auto"}))
        .await;
    for from in [
        json!({"project_id": pid, "parent_id": b_reply}),
        json!({"project_id": pid, "message_id": root}),
    ] {
        let sub = c.call("branch.create", from).await["id"].as_i64().unwrap();
        c.turn(sub, "grandchild branch").await;
        assert_eq!(ran_in(&mut c, pid, sub).await, Auto);
    }
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let from = json!({"project_id": pid, "message_id": root});
    let beside = c.call("branch.create", from).await["id"].as_i64().unwrap();
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": beside})).await["mode"],
        "bypass"
    );
}

/// `aside.branch` of a btw that failed asks it again as a turn: in its chat's mode too.
#[tokio::test]
async fn a_btw_asked_again_as_a_branch_runs_in_its_chats_mode() {
    let env = Env::with_aside("allow", "api_error", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let a1 = c.turn(root, "parent in bypass").await;
    let aside = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "re-ask me"}))
        .await["id"]
        .clone();
    c.wait_event(|e| {
        matches!(e, Event::AsideUpdated { aside: a } if a.id == aside && a.status == NodeStatus::Error)
    })
    .await;
    let branched = c.call("aside.branch", json!({"aside_id": aside})).await;
    let branch = branched["branch_node_id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert_eq!(
        ran_in(&mut c, pid, branch).await,
        clerse_protocol::PermissionMode::Bypass
    );
}

/// A btw asked in a branch that has no reply yet forks a reply of the chat the branch left. Its
/// own branch still runs in the mode of the window it was asked in, not in that chat's. `answer`:
/// what the btw's process says, so that it `ends`.
async fn a_btws_branch_is_in_the_mode_of_where_it_was_asked(answer: &str, ends: NodeStatus) {
    let env = Env::with_aside("allow", answer, "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let reply = c.turn(root, "in bypass").await;
    let from = json!({"project_id": pid, "parent_id": reply});
    let b = c.call("branch.create", from).await["id"].as_i64().unwrap();
    c.call("chat.set_mode", json!({"node_id": b, "mode": "auto"}))
        .await;

    let ask = json!({"node_id": b, "prompt": "quick q"});
    let aside = c.call("aside.ask", ask).await["id"].clone();
    c.wait_event(
        |e| matches!(e, Event::AsideUpdated { aside: a } if a.id == aside && a.status == ends),
    )
    .await;
    let branched = c.call("aside.branch", json!({"aside_id": aside})).await;
    let branch = branched["branch_node_id"].as_i64().unwrap();
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": branch})).await["mode"],
        "auto"
    );
    if ends == NodeStatus::Error {
        c.wait_event(|e| matches!(e, Event::Result { .. })).await; // it is asked again
        assert_eq!(
            ran_in(&mut c, pid, branch).await,
            clerse_protocol::PermissionMode::Auto
        );
    }
}

#[tokio::test]
async fn a_finished_btws_branch_takes_the_mode_of_the_window_it_was_asked_in() {
    a_btws_branch_is_in_the_mode_of_where_it_was_asked("allow", NodeStatus::Done).await;
}

#[tokio::test]
async fn a_failed_btw_is_asked_again_in_the_mode_of_the_window_it_was_asked_in() {
    a_btws_branch_is_in_the_mode_of_where_it_was_asked("api_error", NodeStatus::Error).await;
}

/// In both modes, any `control_request` the CLI sends goes through the permission bridge (never
/// auto-answered) and carries `req.mode` on both `control_request` events and `inbox.list`
/// (pending and decided).
#[tokio::test]
async fn control_requests_bridge_with_their_turns_mode_in_both_modes() {
    let env = Env::synthetic(&[
        init_line(),
        tool_use_line("t1"),
        ask_line("r1"),
        tool_result_line("t1"),
        result_line("done"),
    ])
    .await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let mut tip = root;

    for (wire_mode, expected_mode) in [
        ("auto", clerse_protocol::PermissionMode::Auto),
        ("bypass", clerse_protocol::PermissionMode::Bypass),
    ] {
        c.call("chat.set_mode", json!({"node_id": tip, "mode": wire_mode}))
            .await;
        let started = c
            .call("turn.send", json!({"node_id": tip, "prompt": wire_mode}))
            .await;
        let aid = started["assistant_node"]["id"].as_i64().unwrap();

        let req = c.control_request().await;
        assert_eq!(req.mode, expected_mode, "{wire_mode}");

        let inbox: clerse_protocol::Inbox =
            serde_json::from_value(c.call("inbox.list", json!({})).await).unwrap();
        assert_eq!(inbox.pending.len(), 1);
        assert_eq!(inbox.pending[0].mode, expected_mode, "{wire_mode}");

        c.call(
            "permission.respond",
            json!({"request_id": req.request_id, "decision": "allow"}),
        )
        .await;
        c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
            .await;

        let inbox: clerse_protocol::Inbox =
            serde_json::from_value(c.call("inbox.list", json!({})).await).unwrap();
        assert!(inbox.pending.is_empty());
        assert_eq!(
            inbox.decided[0].request.mode, expected_mode,
            "decided inbox entry keeps turn mode for {wire_mode}"
        );
        tip = aid;
    }
}

/// The reply names the model the CLI actually answered with (`message.model` / `modelUsage`), NOT
/// the requested alias or `system:init`'s model (`dev/fixtures/claude/mode_plan.ndjson` requested
/// `--model haiku` and init echoed `claude-haiku-5-5`, while the CLI answered on
/// `claude-sonnet-5-5`).
#[tokio::test]
async fn a_reply_names_the_model_that_answered_not_the_one_asked_for() {
    let env = Env::new("mode_plan").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let (uid, aid) = c
        .turn_with(root, "plan it", json!({"model": "haiku"}))
        .await;
    assert!(env.argv(0).contains("--model haiku"), "{}", env.argv(0));

    let nodes = c.nodes(pid).await;
    let user = nodes.iter().find(|n| n.id == uid).unwrap();
    let asst = nodes.iter().find(|n| n.id == aid).unwrap();
    assert_eq!(user.content.model.as_deref(), Some("haiku"));
    assert_eq!(
        asst.content.model.as_deref(),
        Some("claude-sonnet-5-5"),
        "assistant node must record the actual reply model, not init's haiku"
    );
    assert_eq!(asst.content.text, "OK");
}

/// Replay `dev/fixtures/claude/mode_auto.ndjson` in a new chat, which is in Auto: the CLI runs tools
/// without prompting, records them on the assistant node, and keeps the actual answering model.
#[tokio::test]
async fn auto_mode_fixture_replays_cleanly_without_prompting() {
    let env = Env::new("mode_auto").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let aid = c.turn(root, "write and check").await;
    assert!(
        env.argv(0).contains("--permission-mode auto"),
        "{}",
        env.argv(0)
    );
    assert!(
        !c.events
            .iter()
            .any(|e| matches!(e, Event::ControlRequest(_))),
        "mode_auto fixture completes with no control_request"
    );
    let nodes = c.nodes(pid).await;
    let asst = nodes.iter().find(|n| n.id == aid).unwrap();
    assert_eq!(asst.status, NodeStatus::Done);
    assert_eq!(asst.content.text, "DONE");
    assert_eq!(asst.content.model.as_deref(), Some("claude-haiku-5-5"));
    let names: Vec<&str> = asst.content.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Write", "Bash"]);
}
