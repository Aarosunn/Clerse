//! Usage: what a turn costs, and the rate limits.

use crate::harness::{
    Client, Env, assistant_text_line, init_line, last_stdin, spawns, two_turns, wire_code,
};
use clerse_protocol::{ErrorCode, Event, Node, Role};
use serde_json::{Value, json};

async fn resend_id(c: &mut Client, user: i64) -> i64 {
    let started = c.call("turn.resend", json!({"node_id": user})).await;
    started["assistant_node"]["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_resent_turn_costs_only_its_own_total_even_for_pre_fix_parent_rows() {
    // Every spawn reports total 0.01; each resend resumes a1, whose total is 0.01: cost 0.
    let r = json!({"type":"result","is_error":false,"result":"ok","session_id":"s",
        "total_cost_usd":0.01})
    .to_string();
    let env = Env::synthetic(&[init_line(), r]).await;
    let mut c = env.client().await;
    let (pid, a1, u2) = two_turns(&env, &mut c).await;
    let a3 = resend_id(&mut c, u2).await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a3))
        .await;
    let cost = |nodes: &[Node], id| nodes.iter().find(|n| n.id == id).unwrap().content.cost_usd;
    assert_eq!(
        cost(&c.nodes(pid).await, a3),
        Some(0.0),
        "base = a1's session total"
    );

    // A parent row from before the per-turn fix: only `cost_usd` (the cumulative total) is set.
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let n = db
        .execute(
            "UPDATE nodes SET content_json = json_remove(content_json, '$.session_cost_usd') WHERE id = ?1",
            [a1],
        )
        .unwrap();
    assert_eq!(n, 1);
    let a4 = resend_id(&mut c, u2).await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a4))
        .await;
    assert_eq!(
        cost(&c.nodes(pid).await, a4),
        Some(0.0),
        "old row: falls back to its cost_usd"
    );
}

#[tokio::test]
async fn a_resumed_turn_shows_only_its_own_cost() {
    // The fake replays the same result (total 0.01) for every spawn, as a resumed session that
    // inherits its source's total would report it: the second turn cost nothing new.
    let r = json!({"type":"result","is_error":false,"result":"ok","session_id":"s",
        "total_cost_usd":0.01})
    .to_string();
    let env = Env::synthetic(&[init_line(), r]).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let a2 = c.turn(a1, "two").await;
    let nodes = c.nodes(pid).await;
    let cost = |id| {
        let n = nodes.iter().find(|n| n.id == id).unwrap();
        (n.content.cost_usd, n.content.session_cost_usd)
    };
    assert_eq!(cost(a1), (Some(0.01), Some(0.01)), "fresh session: base 0");
    assert_eq!(
        cost(a2),
        (Some(0.0), Some(0.01)),
        "resume: minus the source total"
    );
    // A turn that cannot resume (parent errored, history replayed) starts a fresh session: base 0.
    let bogus = env.dir.path().join("no-such-claude");
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": bogus}),
    )
    .await;
    let started = c
        .call("turn.send", json!({"node_id": a2, "prompt": "three"}))
        .await;
    let bad = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Error { node_id: Some(n), .. } if *n == bad))
        .await;
    c.call(
        "settings.set",
        json!({"scope": "global", "key": "claude_bin", "value": ""}),
    )
    .await;
    let a4 = c.turn(bad, "four").await;
    let nodes = c.nodes(pid).await;
    let n = nodes.iter().find(|n| n.id == a4).unwrap();
    assert_eq!(n.content.cost_usd, Some(0.01));
}

#[tokio::test]
async fn a_continued_turn_costs_only_its_own_total() {
    // The fake replays the same cumulative total every turn: the second turn adds nothing.
    let env = Env::synthetic(&[
        init_line(),
        assistant_text_line("ok"),
        json!({"type":"result","is_error":false,"result":"ok","session_id":"s",
               "total_cost_usd": 0.5})
        .to_string(),
    ])
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    let a2 = c.turn(a1, "two").await;
    assert_eq!(spawns(&env), 1);
    let nodes = c.nodes(pid).await;
    let cost = |id| {
        nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .content
            .cost_usd
            .unwrap()
    };
    assert_eq!(cost(a1), 0.5);
    assert_eq!(cost(a2), 0.0);
}

#[tokio::test]
async fn the_first_turn_on_a_btw_branch_costs_its_own_total() {
    // P2 real smoke: the btw's process is killed right after its result, so a resume of its
    // transcript does not inherit the btw's total; the copied reply must not be a cost base.
    // `allow` reports 0.00637419, the btw (`aside_A`) 0.0031064.
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick one"}))
        .await;
    let id = a["id"].as_i64().unwrap();
    c.aside_done(id).await;
    let user = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    let nodes = c.nodes(pid).await;
    let reply = nodes.iter().find(|n| n.parent_id == Some(user)).unwrap();
    assert_eq!(
        reply.content.cost_usd, None,
        "the btw's cost is not counted twice"
    );
    let a3 = c.turn(reply.id, "go on").await;
    let n = c.nodes(pid).await.into_iter().find(|n| n.id == a3).unwrap();
    assert_eq!(n.content.cost_usd, Some(0.00637419));
    // No denials in this btw: its branch's first turn carries no denial note.
    assert!(
        !last_stdin(&env).contains("side-question mode"),
        "{}",
        last_stdin(&env)
    );
}

/// H7c: replaying a recorded fixture with `rate_limit_event` merges every `unifiedWindows` entry,
/// stamps `received_at`, broadcasts `usage_updated` to every connection (subscribed or not), and
/// keeps the report under `settings.get global/usage.claude` across a daemon restart.
#[tokio::test]
async fn rate_limit_event_updates_stored_usage_and_notifies_every_client() {
    let mut env = Env::new("model_fable_turn").await;
    let mut c = env.client().await;
    let mut watcher = env.client().await;
    let get = json!({"scope": "global", "key": clerse_protocol::USAGE_CLAUDE_KEY});
    assert_eq!(c.call("settings.get", get.clone()).await, Value::Null);

    let (_, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "hi"}))
        .await;
    let Event::UsageUpdated { usage } = watcher
        .wait_event(|e| matches!(e, Event::UsageUpdated { .. }))
        .await
    else {
        unreachable!()
    };
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert!(usage.received_at > 0);
    assert_eq!(
        usage.windows["five_hour"],
        clerse_protocol::UsageWindow {
            utilization: 0.5,
            resets_at: 1_800_000_000_000,
            status: "allowed".into(),
        }
    );
    assert_eq!(
        usage.windows["seven_day"],
        clerse_protocol::UsageWindow {
            utilization: 0.5,
            resets_at: 1_800_604_800_000,
            status: "allowed".into(),
        }
    );
    assert!(usage.windows.contains_key("seven_day_overage_included"));
    let stored: clerse_protocol::ClaudeUsage =
        serde_json::from_value(c.call("settings.get", get.clone()).await).unwrap();
    assert_eq!(stored, usage);
    drop((c, watcher));

    env.restart().await;
    let mut c = env.client().await;
    let after: clerse_protocol::ClaudeUsage =
        serde_json::from_value(c.call("settings.get", get).await).unwrap();
    assert_eq!(after, usage);
}

/// H7d: replaying a real fixture persists per-turn `content.usage` on the assistant node, and
/// `usage.cost` returns the aggregated per-turn spend, tokens, and canvas/chat/model breakdowns
/// over the socket while refusing out-of-range parameters.
#[tokio::test]
async fn usage_cost_reports_persisted_turn_cost_and_tokens() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;

    let bad_days = c.try_call("usage.cost", json!({"days": 0})).await;
    assert_eq!(bad_days.unwrap_err().0, wire_code(ErrorCode::BadRequest));
    let bad_tz = c
        .try_call("usage.cost", json!({"tz_offset_min": 900}))
        .await;
    assert_eq!(bad_tz.unwrap_err().0, wire_code(ErrorCode::BadRequest));

    let empty: clerse_protocol::CostReport =
        serde_json::from_value(c.call("usage.cost", json!({})).await).unwrap();
    assert_eq!(empty.total_usd, 0.0);
    assert_eq!(empty.days.len(), 30);
    assert!(empty.tokens.is_none());

    let (pid, root) = c.setup(&env.proj()).await;
    c.call(
        "turn.send",
        json!({"node_id": root, "prompt": "check cost"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;

    // `allow.ndjson`: cost 0.00637419, in=4, cache_create=28759, cache_read=52299, out=198.
    let nodes = c.nodes(pid).await;
    let asst = nodes.iter().find(|n| n.role == Role::Assistant).unwrap();
    let u = asst
        .content
        .usage
        .expect("usage persisted on assistant node");
    assert_eq!(u.input_tokens, 4);
    assert_eq!(u.cache_creation_input_tokens, 28_759);
    assert_eq!(u.cache_read_input_tokens, 52_299);
    assert_eq!(u.output_tokens, 198);

    let report: clerse_protocol::CostReport = serde_json::from_value(
        c.call("usage.cost", json!({"days": 30, "tz_offset_min": 0}))
            .await,
    )
    .unwrap();
    assert!((report.total_usd - 0.00637419).abs() < 1e-9);
    assert_eq!(report.days.len(), 30);
    assert!((report.days[29].usd - 0.00637419).abs() < 1e-9);
    let toks = report.tokens.expect("tokens aggregated");
    assert_eq!(toks.input_uncached, 4 + 28_759);
    assert_eq!(toks.input_cached, 52_299);
    assert_eq!(toks.output, 198);
    assert!(toks.cache_saved_usd.unwrap() > 0.0);
    assert_eq!(report.by_canvas.len(), 1);
    assert_eq!(report.by_canvas[0].project_id, pid);
    assert_eq!(report.by_canvas[0].tokens, Some(u.total()));
    assert_eq!(report.by_chat.len(), 1);
    assert_eq!(report.by_chat[0].root_node, root);
    assert_eq!(report.by_chat[0].project_id, pid);
    assert!(!report.by_chat[0].name.is_empty());
    assert_eq!(report.by_model.len(), 1);
    assert_eq!(report.by_model[0].model, "claude-haiku-5-5");
}
