use crate::harness::{
    Client, Env, assistant_text_line, init_line, last_stdin, spawns, two_turns, wire_code,
};
use clerse_protocol::{ErrorCode, Event, Node, Role};
use serde_json::json;

async fn resend_id(c: &mut Client, user: i64) -> i64 {
    let started = c.call("turn.resend", json!({"node_id": user})).await;
    started["assistant_node"]["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_resent_turn_costs_only_its_own_total_and_an_unknown_base_makes_it_unknown() {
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

    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let n = db
        .execute(
            "UPDATE nodes SET content_json = json_remove(content_json, '$.session_cost_usd')
             WHERE id = ?2
                OR claude_session_id = (SELECT claude_session_id FROM nodes WHERE id = ?1)",
            [a1, a3],
        )
        .unwrap();
    assert_eq!(
        n, 3,
        "a1 and the second reply share a session, a3 is a copy"
    );
    let a4 = resend_id(&mut c, u2).await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a4))
        .await;
    assert_eq!(cost(&c.nodes(pid).await, a4), None, "unknown, not free");
}

#[tokio::test]
async fn a_resumed_turn_shows_only_its_own_cost() {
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
        reply.content.cost_usd,
        Some(0.0),
        "the btw's cost is not counted twice"
    );
    let a3 = c.turn(reply.id, "go on").await;
    let n = c.nodes(pid).await.into_iter().find(|n| n.id == a3).unwrap();
    assert_eq!(n.content.cost_usd, Some(0.00637419));
    assert!(
        !last_stdin(&env).contains("side-question mode"),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn a_btw_of_a_live_chat_costs_what_it_spent_and_the_chat_what_it_did() {
    let env = Env::with_aside("tasks_chat", "tasks_btw", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let asked = json!({"node_id": reply, "prompt": "quick one"});
    let id = c.call("aside.ask", asked).await["id"].as_i64().unwrap();
    let aside = c.aside_done(id).await;
    assert!(env.argv(1).contains("--fork-session"), "{}", env.argv(1));
    let (chat, btw) = (0.00691687, 0.00360085);
    let near = |a: Option<f64>, b: f64| (a.expect("a known cost") - b).abs() < 1e-9;
    let nodes = c.nodes(pid).await;
    let spent = nodes
        .iter()
        .find(|n| n.id == reply)
        .unwrap()
        .content
        .cost_usd;
    assert!(near(spent, chat), "{spent:?}");
    assert!(near(aside["content"]["cost_usd"].as_f64(), btw), "{aside}");
    let report = c.call("usage.cost", json!({})).await;
    assert!(near(report["total_usd"].as_f64(), chat + btw), "{report}");
}

#[tokio::test]
async fn rate_limit_event_updates_the_accounts_limits_and_notifies_every_client() {
    let mut env = Env::new("model_fable_turn").await;
    let mut c = env.client().await;
    let mut watcher = env.client().await;
    assert_eq!(c.call("usage.limits", json!({})).await, json!([]));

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
    assert_eq!(usage.account_id, 1);
    let ids: Vec<_> = usage.windows.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(
        ids,
        ["five_hour", "seven_day", "seven_day_overage_included"]
    );
    let five = usage.window("five_hour").unwrap();
    assert_eq!(
        (five.label.as_str(), five.used, five.resets_at),
        ("Current session", 0.5, Some(1_800_000_000_000))
    );
    assert_eq!(
        c.call("usage.limits", json!({})).await,
        json!([usage.clone()])
    );
    drop((c, watcher));

    env.restart().await;
    let mut c = env.client().await;
    assert_eq!(c.call("usage.limits", json!({})).await, json!([usage]));
}

#[tokio::test]
async fn the_cost_days_are_those_of_the_named_zone_and_of_the_offset_for_an_unknown_name() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (west, east) = (("Pacific/Pago_Pago", -660), ("Pacific/Kiritimati", 840));
    let pairs = ["Mars/Olympus", "Etc/Unknown"].map(|unknown| {
        [
            ((west.0, east.1), (unknown, east.1)),
            ((unknown, west.1), (east.0, west.1)),
        ]
    });
    for (earlier, later) in pairs.into_iter().flatten() {
        let mut last_day = async |(tz, tz_offset_min)| {
            let of = json!({"days": 1, "tz": tz, "tz_offset_min": tz_offset_min});
            let report = c.call("usage.cost", of).await;
            report["days"][0]["day"].as_str().unwrap().to_owned()
        };
        let (a, b) = (last_day(earlier).await, last_day(later).await);
        assert!(a < b, "{earlier:?}: {a}, {later:?}: {b}");
    }
}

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
