//! The permission bridge: ask, allow always, deny, timeouts, inbox, and the permission modes.

use crate::harness::{
    Env, ask_line, clerse_now, delta_line, init_line, perm_of, result_line, spawns,
    text_start_line, tool_result_line, tool_use_line, wire_code,
};
use clerse_protocol::{EndReason, ErrorCode, Event, NodeStatus, PermissionOutcome};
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
    assert!(req.deadline_ms - clerse_now() <= 1100);
    // The request says when it was asked: its whole span is the 1 s timeout (H6's bar).
    assert_eq!(req.requested_at.map(|at| req.deadline_ms - at), Some(1000));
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
    assert_eq!(req.request_id, format!("{}:r1", req.node_id));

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
    // Synthetic order: can_use_tool, (answered), then the tool_use and a denied result. Review-3 #6:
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
    let (_pid, root) = c.setup(&env.proj()).await;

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

    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
        .await;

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
    let t0 = wall_ms();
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

fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

// ---------- permission modes: Plan, Auto, Bypass (ADR 0013) ----------

#[tokio::test]
async fn plan_mode_is_a_per_turn_flag_kept_on_the_user_node() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let (u1, a1) = c
        .turn_with(root, "plan it", json!({"permission_mode": "plan"}))
        .await;
    let (_, a2) = c.turn_with(a1, "now do it", json!({})).await;
    assert!(
        env.argv(0).contains("--permission-mode plan"),
        "{}",
        env.argv(0)
    );
    let second = env.argv(1);
    assert!(
        second.contains("--permission-mode manual"),
        "absent = ask: {second}"
    );
    assert!(!second.contains("plan"));
    let nodes = c.nodes(pid).await;
    let mode = |id| {
        nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .content
            .permission_mode
    };
    assert_eq!(mode(u1), Some(clerse_protocol::PermissionMode::Plan));
    assert_eq!(mode(a2), None);
    // ADR 0013: a retry starts in Ask (never inherits a prior turn's or parent's mode).
    c.call("events.subscribe", json!({"project_id": pid})).await;
    let started = c.call("turn.resend", json!({"node_id": u1})).await;
    assert!(
        started["user_node"]["content"]
            .get("permission_mode")
            .is_none()
    );
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert!(
        env.argv(2).contains("--permission-mode manual"),
        "{}",
        env.argv(2)
    );
}

#[tokio::test]
async fn allow_always_is_never_remembered_for_plan_approval() {
    // Synthetic guard (the recorded CLI never sends this, see plan.ndjson): an `ExitPlanMode` request
    // carrying the plan text.
    let ask = json!({"type":"control_request","request_id":"r1","request":{
        "subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"1. do x"}}})
    .to_string();
    let env = Env::synthetic(&[init_line(), ask, result_line("planned")]).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let mut parent = root;
    for _ in 0..2 {
        c.call(
            "turn.send",
            json!({"node_id": parent, "prompt": "plan", "permission_mode": "plan"}),
        )
        .await;
        // Both turns must ask: the first answer said allow_always, which must not stick.
        let req = c.control_request().await;
        assert_eq!(req.tool_name, "ExitPlanMode");
        c.call(
            "permission.respond",
            json!({"request_id": req.request_id, "decision": "allow_always"}),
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

#[tokio::test]
async fn recorded_plan_mode_writes_its_own_plan_file_without_asking_and_returns_text() {
    // Real recording `plan.ndjson` (review-4 #1): the CLI wrote ~/.claude/plans/... with no
    // `can_use_tool`, then looked for ExitPlanMode and found none. The daemon must record that
    // as it happened: a Write with no permission, no card, a done turn with the plan as text.
    let env = Env::new("plan").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let (_, aid) = c
        .turn_with(root, "plan a note", json!({"permission_mode": "plan"}))
        .await;
    assert!(
        env.argv(0).contains("--permission-mode plan"),
        "{}",
        env.argv(0)
    );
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

#[tokio::test]
async fn a_remembered_allow_always_is_not_applied_in_a_plan_turn() {
    // "allow always" on a Bash card in an ask turn must not answer the same tool
    // unseen in a plan turn (the mode the UI calls read-only).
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
    // Ask turn: approve with allow_always.
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "run it"}))
        .await;
    let a1 = started["assistant_node"]["id"].as_i64().unwrap();
    let req = c.control_request().await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "allow_always"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a1))
        .await;
    // Same tool again in an ask turn: remembered, no card (the existing behaviour).
    let started = c
        .call("turn.send", json!({"node_id": a1, "prompt": "again"}))
        .await;
    let a2 = started["assistant_node"]["id"].as_i64().unwrap();
    let first = c
        .wait_event(|e| {
            matches!(e, Event::ControlRequest(_))
                || matches!(e, Event::Result { node_id, .. } if *node_id == a2)
        })
        .await;
    assert!(matches!(first, Event::Result { .. }), "no card: {first:?}");
    // In a plan turn it asks again.
    c.call(
        "turn.send",
        json!({"node_id": a2, "prompt": "plan it", "permission_mode": "plan"}),
    )
    .await;
    let again = c.control_request().await;
    assert_eq!(again.tool_name, "Bash");
}

/// C23d Invariant 3: Bypass and Auto reach the CLI ONLY from `chat.set_mode` on that window.
/// Fresh chats default to `manual`; global/window `settings.set` and per-turn `TurnOptions`
/// cannot produce Auto or Bypass; changing mode evicts the window's parked live process.
#[tokio::test]
async fn bypass_and_auto_reach_cli_only_via_chat_set_mode_for_that_window() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    // Fresh chat defaults to Ask -> `--permission-mode manual`.
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": root})).await,
        json!({"node_id": root, "mode": "ask"})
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

    // Legacy TurnOptions.permission_mode cannot reach Auto or Bypass.
    for forbidden in ["auto", "bypass"] {
        let err = c
            .try_call(
                "turn.send",
                json!({"node_id": root, "prompt": "try", "permission_mode": forbidden}),
            )
            .await
            .unwrap_err();
        assert_eq!(err.0, wire_code(ErrorCode::BadRequest), "{forbidden}");
    }

    // First turn on fresh chat runs `manual` and parks a live process.
    let a1 = c.turn(root, "first").await;
    assert!(
        env.argv(0).contains("--permission-mode manual"),
        "{}",
        env.argv(0)
    );
    assert_eq!(spawns(&env), 1);

    // Switching the window to Auto emits `chat_mode_updated`, evicts the parked Ask process,
    // and spawns with `--permission-mode auto` on the next turn.
    let set = c
        .call("chat.set_mode", json!({"node_id": a1, "mode": "auto"}))
        .await;
    assert_eq!(set, json!({"node_id": root, "mode": "auto"}));
    c.wait_event(|e| {
        matches!(
            e,
            Event::ChatModeUpdated {
                node_id,
                mode: clerse_protocol::PermissionMode::Auto
            } if *node_id == root
        )
    })
    .await;

    let a2 = c.turn(a1, "second").await;
    assert_eq!(spawns(&env), 2, "mode change must respawn, not reuse");
    assert!(
        env.argv(1).contains("--permission-mode auto"),
        "{}",
        env.argv(1)
    );
    // Continuing in the same window stays in Auto and reuses the live Auto process.
    let a3 = c.turn(a2, "third").await;
    assert_eq!(spawns(&env), 2, "same mode reuses live process");

    // Switching the window to Bypass spawns `--permission-mode bypassPermissions`.
    let set = c
        .call("chat.set_mode", json!({"node_id": a3, "mode": "bypass"}))
        .await;
    assert_eq!(set, json!({"node_id": root, "mode": "bypass"}));
    c.wait_event(|e| {
        matches!(
            e,
            Event::ChatModeUpdated {
                node_id,
                mode: clerse_protocol::PermissionMode::Bypass
            } if *node_id == root
        )
    })
    .await;
    let _a4 = c.turn(a3, "fourth").await;
    assert_eq!(spawns(&env), 3);
    assert!(
        env.argv(2).contains("--permission-mode bypassPermissions"),
        "{}",
        env.argv(2)
    );

    // A brand-new chat in the same project still starts in Ask (`manual`).
    let root2 = c.call("branch.create", json!({"project_id": pid})).await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": root2})).await,
        json!({"node_id": root2, "mode": "ask"})
    );
    c.turn(root2, "fresh chat").await;
    assert!(
        env.argv(3).contains("--permission-mode manual"),
        "{}",
        env.argv(3)
    );
}

/// R-C6: a branch made before window marks existed (listed only in the UI's `ui.fork_heads`, or
/// still an unsent draft) is its parent reply's only child. After the upgrade its turns run in
/// Ask while the parent chat runs in Bypass.
#[tokio::test]
async fn branches_made_before_window_marks_run_in_ask_under_a_bypass_parent() {
    let env = Env::with_db("allow", |dir| {
        let conn = rusqlite::Connection::open(dir.join("data/clerse.db")).unwrap();
        // The schema before migration 0023, from the migration files themselves.
        let mut files: Vec<_> =
            std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations"))
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
        files.sort();
        for f in &files[..22] {
            conn.execute_batch(&std::fs::read_to_string(f).unwrap())
                .unwrap();
        }
        conn.pragma_update(None, "user_version", 22).unwrap();
        conn.execute(
            "INSERT INTO projects (id, path, name, created_at) VALUES (1, ?1, 'demo', 0)",
            [dir.join("proj").to_str().unwrap()],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO nodes (id, project_id, parent_id, role, status, content_json,
                                claude_session_id, created_at, updated_at) VALUES
                 (1, 1, NULL, 'user', 'done', '{\"text\":\"a\"}', NULL, 1, 1),
                 (2, 1, 1, 'assistant', 'done', '{}', 'sa', 2, 2),
                 (3, 1, 2, 'user', 'done', '{\"text\":\"old branch\"}', NULL, 3, 3),
                 (4, 1, 3, 'assistant', 'done', '{}', 'sb', 4, 4),
                 (5, 1, NULL, 'user', 'done', '{\"text\":\"b\"}', NULL, 5, 5),
                 (6, 1, 5, 'assistant', 'done', '{}', 'sc', 6, 6),
                 (7, 1, 6, 'user', 'draft', '{}', NULL, 7, 7);
             INSERT INTO settings (scope, key, value_json) VALUES
                 ('project:1', 'ui.fork_heads', '[3]'),
                 ('window:1', 'permission_mode', '\"bypass\"'),
                 ('window:5', 'permission_mode', '\"bypass\"');",
        )
        .unwrap();
    })
    .await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": 1})).await;

    // The old sent branch is its own window, in Ask.
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": 4})).await,
        json!({"node_id": 3, "mode": "ask"})
    );
    c.turn(4, "old branch, next message").await;
    assert!(
        env.argv(0).contains("--permission-mode manual"),
        "{}",
        env.argv(0)
    );
    // The old unsent draft's first turn runs in Ask too.
    let started = c
        .call("turn.send", json!({"node_id": 7, "prompt": "old draft"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
        .await;
    assert!(
        env.argv(1).contains("--permission-mode manual"),
        "{}",
        env.argv(1)
    );
    // The parent chat itself stays in Bypass.
    c.turn(2, "parent chat").await;
    assert!(
        env.argv(2).contains("--permission-mode bypassPermissions"),
        "{}",
        env.argv(2)
    );
}

/// C23d Invariant 4: every branch, fork, retry/edit resend, and btw-branch starts in Ask
/// whatever its parent window's mode — a Bypass parent never leaks into any child window.
#[tokio::test]
async fn branches_forks_resends_and_btw_branches_start_in_ask_from_bypass_parent() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    // Put the parent chat in Bypass and run two turns: root -> a1 -> u2 -> a2.
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let a1 = c.turn(root, "turn one").await;
    let (u2, a2) = c.turn_with(a1, "turn two", json!({})).await;
    assert!(
        env.argv(0).contains("--permission-mode bypassPermissions"),
        "{}",
        env.argv(0)
    );

    // 1. `branch.create` from TIP `a2` (no other child on `a2` yet): must start in Ask.
    let b_tip = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a2}))
        .await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": b_tip})).await,
        json!({"node_id": b_tip, "mode": "ask"})
    );
    let before = spawns(&env);
    let b_tip_a1 = c.turn(b_tip, "tip branch msg 1").await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "branch from tip must run manual: {}",
        env.argv(before)
    );
    // Follow-up in that branch stays in Ask (and never walks up into Bypass parent).
    let b_tip_a2 = c.turn(b_tip_a1, "tip branch msg 2").await;
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": b_tip_a2})).await,
        json!({"node_id": b_tip, "mode": "ask"})
    );
    // Continuing the main chat from `a2` still runs Bypass (reusing its parked Bypass process!).
    let before_main = spawns(&env);
    let _a3 = c.turn(a2, "continue main").await;
    assert_eq!(
        spawns(&env),
        before_main,
        "main chat must stay in Bypass and reuse its live Bypass process"
    );

    // 2. `branch.create` from OLDER node `a1`: starts in Ask.
    let b_old = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let before = spawns(&env);
    let _ = c.turn(b_old, "older branch").await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "branch from older node must run manual: {}",
        env.argv(before)
    );

    // 3. Direct fork via `turn.send` on `a1` (which already has continuation `u2`): starts in Ask.
    let before = spawns(&env);
    let (fork_u, fork_a) = c.turn_with(a1, "direct fork", json!({})).await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "direct fork must run manual: {}",
        env.argv(before)
    );
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": fork_a})).await,
        json!({"node_id": fork_u, "mode": "ask"})
    );

    // 4a. `turn.resend` retry of Bypass root: starts in Ask.
    let before = spawns(&env);
    let started = c.call("turn.resend", json!({"node_id": root})).await;
    let retry_root_u = started["user_node"]["id"].as_i64().unwrap();
    let retry_root_a = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == retry_root_a))
        .await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "root retry must run manual: {}",
        env.argv(before)
    );
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": retry_root_a}))
            .await,
        json!({"node_id": retry_root_u, "mode": "ask"})
    );

    // 4b. `turn.resend` edit-and-resend of Bypass non-root `u2`: starts in Ask.
    let before = spawns(&env);
    let started = c
        .call(
            "turn.resend",
            json!({"node_id": u2, "prompt": "edited turn two"}),
        )
        .await;
    let edit_u = started["user_node"]["id"].as_i64().unwrap();
    let edit_a = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == edit_a))
        .await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "edit resend must run manual: {}",
        env.argv(before)
    );
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": edit_a})).await,
        json!({"node_id": edit_u, "mode": "ask"})
    );

    // 5a. `aside.branch` (fast path with finished btw session): starts in Ask.
    let aside = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick q"}))
        .await;
    let aside_id = aside["id"].as_i64().unwrap();
    c.wait_event(|e| {
        matches!(e, Event::AsideUpdated { aside } if aside.id == aside_id && aside.status == NodeStatus::Done)
    })
    .await;
    let branched = c.call("aside.branch", json!({"aside_id": aside_id})).await;
    let btw_branch_u = branched["branch_node_id"].as_i64().unwrap();
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": btw_branch_u}))
            .await,
        json!({"node_id": btw_branch_u, "mode": "ask"})
    );
    let nodes = c.nodes(pid).await;
    let btw_branch_a = nodes
        .iter()
        .find(|n| n.parent_id == Some(btw_branch_u))
        .unwrap()
        .id;
    let before = spawns(&env);
    let _ = c.turn(btw_branch_a, "follow up btw branch").await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "btw branch follow-up must run manual: {}",
        env.argv(before)
    );

    // 6. Sub-branch of a Bypass branch also starts in Ask.
    c.call("chat.set_mode", json!({"node_id": b_tip, "mode": "bypass"}))
        .await;
    let sub_branch = c
        .call(
            "branch.create",
            json!({"project_id": pid, "parent_id": b_tip_a2}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    let before = spawns(&env);
    let _ = c.turn(sub_branch, "grandchild branch").await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "sub-branch of Bypass branch must run manual: {}",
        env.argv(before)
    );
}

/// C23d Invariant 4 (aside.branch fallback path): a failed/cancelled btw with no session falls
/// back to re-asking as a turn — that turn MUST run in Ask even when the parent chat is Bypass.
#[tokio::test]
async fn aside_branch_fallback_from_bypass_parent_starts_in_ask() {
    let env = Env::with_aside("allow", "api_error", "").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let a1 = c.turn(root, "parent in bypass").await;
    assert!(env.argv(0).contains("--permission-mode bypassPermissions"));

    let aside = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "re-ask me"}))
        .await;
    let aside_id = aside["id"].as_i64().unwrap();
    c.wait_event(|e| {
        matches!(e, Event::AsideUpdated { aside } if aside.id == aside_id && aside.status == NodeStatus::Error)
    })
    .await;

    let before = spawns(&env);
    let branched = c.call("aside.branch", json!({"aside_id": aside_id})).await;
    let branch_u = branched["branch_node_id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert!(
        env.argv(before).contains("--permission-mode manual"),
        "aside.branch fallback turn must run manual: {}",
        env.argv(before)
    );
    assert_eq!(
        c.call("chat.get_mode", json!({"node_id": branch_u})).await,
        json!({"node_id": branch_u, "mode": "ask"})
    );
}

/// C23d Invariant 6 + Plan-turn flag: under Auto, Bypass, and Plan, any `control_request` the CLI
/// still sends goes through the permission bridge (never auto-answered) and carries `req.mode`
/// on both `control_request` events and `inbox.list` (pending and decided).
#[tokio::test]
async fn auto_bypass_and_plan_control_requests_bridge_with_turn_mode() {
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
        ("plan", clerse_protocol::PermissionMode::Plan),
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

/// C23d Invariant 5: Plan mode records the model the CLI actually answered with (`message.model`
/// / `modelUsage`), NOT the requested alias or `system:init`'s model (`dev/fixtures/claude/mode_plan.ndjson`
/// requested `--model haiku` and init echoed `claude-haiku-5-5`, while the CLI answered on
/// `claude-sonnet-5-5`).
#[tokio::test]
async fn plan_mode_records_actual_reply_model_from_fixture() {
    let env = Env::new("mode_plan").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "plan"}))
        .await;
    let (uid, aid) = c
        .turn_with(root, "plan it", json!({"model": "haiku"}))
        .await;
    assert!(
        env.argv(0).contains("--permission-mode plan"),
        "{}",
        env.argv(0)
    );
    assert!(env.argv(0).contains("--model haiku"), "{}", env.argv(0));

    let nodes = c.nodes(pid).await;
    let user = nodes.iter().find(|n| n.id == uid).unwrap();
    let asst = nodes.iter().find(|n| n.id == aid).unwrap();
    assert_eq!(user.content.model.as_deref(), Some("haiku"));
    assert_eq!(
        user.content.permission_mode,
        Some(clerse_protocol::PermissionMode::Plan)
    );
    assert_eq!(
        asst.content.model.as_deref(),
        Some("claude-sonnet-5-5"),
        "assistant node must record the actual reply model, not init's haiku"
    );
    assert_eq!(asst.content.text, "OK");
}

/// Replay `dev/fixtures/claude/mode_auto.ndjson` through `chat.set_mode("auto")`: CLI runs tools
/// without prompting, records them on the assistant node, and keeps the actual answering model.
#[tokio::test]
async fn auto_mode_fixture_replays_cleanly_without_prompting() {
    let env = Env::new("mode_auto").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "auto"}))
        .await;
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
