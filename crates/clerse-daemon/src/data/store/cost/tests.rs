use super::*;
use clerse_protocol::{EndReason, ItemState, NodeContent, NodeStatus, Role, TurnUsage};

fn open_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("cost.db")).unwrap();
    (dir, store)
}

struct TurnSpec<'a> {
    parent: Option<i64>,
    prompt: &'a str,
    title: Option<&'a str>,
    cost_usd: Option<f64>,
    session_cost_usd: Option<f64>,
    model: Option<&'a str>,
    usage: Option<TurnUsage>,
    created_at: i64,
}

fn insert_turn(store: &Store, project_id: ProjectId, spec: TurnSpec<'_>) -> i64 {
    let user = store
        .insert_node(
            project_id,
            spec.parent,
            Role::User,
            NodeStatus::Done,
            NodeContent {
                text: spec.prompt.into(),
                title: spec.title.map(str::to_owned),
                ..Default::default()
            },
        )
        .unwrap();
    let asst = store
        .insert_node(
            project_id,
            Some(user.id),
            Role::Assistant,
            NodeStatus::Done,
            NodeContent {
                text: "ok".into(),
                cost_usd: spec.cost_usd,
                session_cost_usd: spec.session_cost_usd,
                model: spec.model.map(str::to_owned),
                usage: spec.usage,
                ..Default::default()
            },
        )
        .unwrap();
    store
        .db()
        .execute(
            "UPDATE nodes SET created_at = ?2, updated_at = ?2 WHERE id IN (?1, ?3)",
            params![user.id, spec.created_at, asst.id],
        )
        .unwrap();
    asst.id
}

#[test]
fn civil_date_handles_epoch_leap_days_and_year_rollover() {
    assert_eq!(format_epoch_day(0), "1970-01-01");
    assert_eq!(format_epoch_day(11_016), "2000-02-29");
    assert_eq!(format_epoch_day(19_782), "2024-02-29");
    assert_eq!(format_epoch_day(19_783), "2024-03-01");
    assert_eq!(format_epoch_day(20_795), "2026-12-08");
}

#[test]
fn empty_store_returns_zeroed_day_buckets_and_no_tokens() {
    let (_dir, store) = open_store();
    // 2026-12-08 15:00:00 UTC = day 20795 * DAY_MS + 15h
    let now = 20_795 * DAY_MS + 15 * 3_600_000;
    let r = store.cost_report(30, 0, now).unwrap();
    assert_eq!(r.total_usd, 0.0);
    assert_eq!(r.days.len(), 30);
    assert_eq!(r.days[0].day, "2026-11-09");
    assert_eq!(r.days[29].day, "2026-12-08");
    assert!(r.days.iter().all(|d| d.usd == 0.0));
    assert!(r.tokens.is_none());
    assert!(r.by_canvas.is_empty());
    assert!(r.by_chat.is_empty());
    assert!(r.by_model.is_empty());
}

#[test]
fn turns_whose_cost_is_unknown_are_counted_and_never_priced() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p/c", "c").unwrap().id;
    let now = 20_795 * DAY_MS;
    for cost_usd in [Some(1.0), Some(0.0), None, None] {
        insert_turn(
            &store,
            p,
            TurnSpec {
                parent: None,
                prompt: "q",
                title: None,
                cost_usd,
                session_cost_usd: None,
                model: None,
                usage: None,
                created_at: now,
            },
        );
    }
    // One that never ran, and one that still does.
    let odd = |status, end| {
        let c = NodeContent {
            end,
            ..Default::default()
        };
        let n = (store.insert_node(p, None, Role::Assistant, status, c)).unwrap();
        store
            .db()
            .execute(
                "UPDATE nodes SET created_at = ?2 WHERE id = ?1",
                params![n.id, now],
            )
            .unwrap();
    };
    odd(NodeStatus::Error, Some(EndReason::SpawnFailed));
    odd(NodeStatus::Streaming, None);
    let r = store.cost_report(1, 0, now).unwrap();
    assert_eq!((r.turns_without_cost, r.total_usd), (2, 1.0));
}

/// Codex tells tokens and no price: its chats are in the report with them, after what has a price.
#[test]
fn turns_without_a_price_bring_their_tokens() {
    let (_dir, store) = open_store();
    let codex = store.add_project("/p/codex", "codex").unwrap().id;
    let both = store.add_project("/p/both", "both").unwrap().id;
    let now = 20_795 * DAY_MS;
    let turn = |project, prompt, model, cost_usd, input_tokens| {
        let usage = Some(TurnUsage {
            input_tokens,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 30,
            output_tokens: 7,
        });
        let spec = TurnSpec {
            parent: None,
            prompt,
            title: None,
            cost_usd,
            session_cost_usd: None,
            model: Some(model),
            usage,
            created_at: now,
        };
        insert_turn(&store, project, spec);
    };
    turn(codex, "small", "gpt-6.2", None, 100);
    turn(codex, "large", "gpt-6.2", None, 1_000);
    turn(both, "priced", "claude-opus-5-5", Some(0.5), 10);
    let aside = AsideSpec {
        node_id: None,
        cost_usd: None,
        session_cost_usd: None,
        model: Some("gpt-6.2"),
        usage: Some(TurnUsage {
            input_tokens: 1,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
            output_tokens: 0,
        }),
        created_at: now,
    };
    insert_aside_with_cost(&store, both, aside);

    let r = store.cost_report(1, 0, now).unwrap();
    assert_eq!((r.total_usd, r.turns_without_cost), (0.5, 3));
    let t = r.tokens.unwrap();
    assert_eq!(
        (t.input_uncached, t.input_cached, t.output),
        (1_111, 90, 21)
    );
    let chats: Vec<_> = (r.by_chat.iter())
        .map(|c| (&*c.name, c.usd, c.tokens))
        .collect();
    assert_eq!(
        chats,
        [
            ("priced", 0.5, Some(47)),
            ("large", 0., Some(1_037)),
            ("small", 0., Some(137))
        ]
    );
    let canvases: Vec<_> = (r.by_canvas.iter())
        .map(|c| (&*c.name, c.usd, c.tokens))
        .collect();
    assert_eq!(
        canvases,
        [("both", 0.5, Some(48)), ("codex", 0., Some(1_174))]
    );
    let models: Vec<_> = (r.by_model.iter())
        .map(|m| (&*m.model, m.usd, m.tokens))
        .collect();
    assert_eq!(
        models,
        [
            ("claude-opus-5-5", 0.5, Some(47)),
            ("gpt-6.2", 0., Some(1_175))
        ]
    );
}

/// Aggregates per-turn `cost_usd` (never `session_cost_usd`), respects local-day timezone
/// boundaries, includes archived canvases, counts branches, and mixes turns with/without usage.
#[test]
fn cost_report_aggregates_per_turn_cost_tz_buckets_archived_canvases_and_tokens() {
    let (_dir, store) = open_store();
    let active = store.add_project("/p/clerse", "clerse").unwrap();
    let archived = store.add_project("/p/old", "old-lab").unwrap();
    store
        .update_project(archived.id, None, Some(ItemState::Archived))
        .unwrap()
        .unwrap();

    // Now = 2026-12-08 02:00 UTC. At UTC-5 (-300 min), local time is 2026-12-07 21:00!
    // Window of 3 days: 2026-12-05, 2026-12-06, 2026-12-07.
    // Local midnight of 2026-12-05 = 2026-12-05 05:00 UTC.
    let dec5_utc0 = 20_792 * DAY_MS;
    let dec7_utc0 = 20_794 * DAY_MS;
    let dec8_utc0 = 20_795 * DAY_MS;
    let now = dec8_utc0 + 2 * 3_600_000; // 2026-12-08 02:00 UTC -> local 2026-12-07 21:00

    // Turn 0: 2026-12-05 04:59 UTC (= local 2026-12-04 23:59) -> OUTSIDE 3-day window!
    insert_turn(
        &store,
        active.id,
        TurnSpec {
            parent: None,
            prompt: "too old",
            title: None,
            cost_usd: Some(99.0),
            session_cost_usd: Some(99.0),
            model: Some("claude-opus-5-5"),
            usage: None,
            created_at: dec5_utc0 + 4 * 3_600_000 + 59 * 60_000,
        },
    );

    // Turn 1: 2026-12-07 04:30 UTC (= local 2026-12-06 23:30) -> bucket 2026-12-06!
    // Has usage; session_cost_usd is huge (50.0) and MUST be ignored in favor of cost_usd (2.5).
    let a1 = insert_turn(
        &store,
        active.id,
        TurnSpec {
            parent: None,
            prompt: "fix bridge",
            title: Some("Permission bridge"),
            cost_usd: Some(2.5),
            session_cost_usd: Some(50.0),
            model: Some("claude-opus-5-5"),
            usage: Some(TurnUsage {
                input_tokens: 100,
                cache_creation_input_tokens: 900,
                cache_read_input_tokens: 9_000,
                output_tokens: 500,
            }),
            created_at: dec7_utc0 + 4 * 3_600_000 + 30 * 60_000,
        },
    );

    // Turn 2: continuation + a branch off a1 on 2026-12-07 05:30 UTC (= local 2026-12-07 00:30).
    // Has NO usage (old row) -> contributes $1.50, not tokens.
    insert_turn(
        &store,
        active.id,
        TurnSpec {
            parent: Some(a1),
            prompt: "follow up",
            title: None,
            cost_usd: Some(1.0),
            session_cost_usd: Some(51.0),
            model: Some("claude-opus-5-5"),
            usage: None,
            created_at: dec7_utc0 + 5 * 3_600_000 + 30 * 60_000,
        },
    );
    insert_turn(
        &store,
        active.id,
        TurnSpec {
            parent: Some(a1),
            prompt: "fork idea",
            title: None,
            cost_usd: Some(0.5),
            session_cost_usd: Some(51.5),
            model: Some("claude-haiku-5-5"),
            usage: None,
            created_at: dec7_utc0 + 6 * 3_600_000,
        },
    );

    // Turn 3: archived canvas on 2026-12-05 05:00 UTC (= local 2026-12-05 00:00, exact start).
    // No usage -> row tokens = None.
    insert_turn(
        &store,
        archived.id,
        TurnSpec {
            parent: None,
            prompt: "archived experiment prompt",
            title: None,
            cost_usd: Some(3.0),
            session_cost_usd: Some(3.0),
            model: Some("claude-sonnet-5-5"),
            usage: None,
            created_at: dec5_utc0 + 5 * 3_600_000,
        },
    );

    let r = store.cost_report(3, -300, now).unwrap();
    assert!((r.total_usd - 7.0).abs() < 1e-9, "total: {}", r.total_usd);
    assert_eq!(r.days.len(), 3);
    assert_eq!(r.days[0].day, "2026-12-05");
    assert!((r.days[0].usd - 3.0).abs() < 1e-9);
    assert_eq!(r.days[1].day, "2026-12-06");
    assert!((r.days[1].usd - 2.5).abs() < 1e-9);
    assert_eq!(r.days[2].day, "2026-12-07");
    assert!((r.days[2].usd - 1.5).abs() < 1e-9);

    let toks = r.tokens.expect("one turn had usage");
    assert_eq!(toks.input_uncached, 1_000);
    assert_eq!(toks.input_cached, 9_000);
    assert_eq!(toks.output, 500);
    assert!(toks.cache_saved_usd.unwrap() > 0.0);

    // Canvases sorted by usd desc: clerse ($4.00, 1 chat, 1 branch, 10500 tok), old-lab ($3.00, 1 chat, 0 branches, None).
    assert_eq!(r.by_canvas.len(), 2);
    assert_eq!(r.by_canvas[0].name, "clerse");
    assert!((r.by_canvas[0].usd - 4.0).abs() < 1e-9);
    assert_eq!(r.by_canvas[0].chats, 1);
    assert_eq!(r.by_canvas[0].branches, 1);
    assert_eq!(r.by_canvas[0].tokens, Some(10_500));
    assert_eq!(r.by_canvas[1].name, "old-lab");
    assert!((r.by_canvas[1].usd - 3.0).abs() < 1e-9);
    assert_eq!(r.by_canvas[1].chats, 1);
    assert_eq!(r.by_canvas[1].branches, 0);
    assert_eq!(r.by_canvas[1].tokens, None);

    // Chats sorted by usd desc.
    assert_eq!(r.by_chat.len(), 2);
    assert_eq!(r.by_chat[0].name, "Permission bridge");
    assert_eq!(r.by_chat[0].branches, 1);
    assert_eq!(r.by_chat[0].tokens, Some(10_500));
    assert_eq!(r.by_chat[1].name, "archived experiment prompt");
    assert_eq!(r.by_chat[1].project_name, "old-lab");
    assert_eq!(r.by_chat[1].tokens, None);

    // Models sorted by usd desc: opus ($3.50, Some(10500)), sonnet ($3.00, None), haiku ($0.50, None).
    assert_eq!(r.by_model.len(), 3);
    assert_eq!(r.by_model[0].model, "claude-opus-5-5");
    assert!((r.by_model[0].usd - 3.5).abs() < 1e-9);
    assert_eq!(r.by_model[0].tokens, Some(10_500));
    assert_eq!(r.by_model[1].model, "claude-sonnet-5-5");
    assert_eq!(r.by_model[1].tokens, None);
    assert_eq!(r.by_model[2].model, "claude-haiku-5-5");
    assert_eq!(r.by_model[2].tokens, None);
}

#[test]
fn turns_without_any_usage_return_none_tokens_everywhere() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p/a", "a").unwrap();
    let now = 20_795 * DAY_MS + 3_600_000;
    insert_turn(
        &store,
        p.id,
        TurnSpec {
            parent: None,
            prompt: "legacy turn",
            title: None,
            cost_usd: Some(4.25),
            session_cost_usd: None,
            model: Some("claude-sonnet-5-5"),
            usage: None,
            created_at: now - 1_000,
        },
    );
    let r = store.cost_report(7, 0, now).unwrap();
    assert!((r.total_usd - 4.25).abs() < 1e-9);
    assert!(r.tokens.is_none());
    assert_eq!(r.by_canvas[0].tokens, None);
    assert_eq!(r.by_chat[0].tokens, None);
    assert_eq!(r.by_model[0].tokens, None);
}

struct AsideSpec<'a> {
    node_id: Option<i64>,
    cost_usd: Option<f64>,
    session_cost_usd: Option<f64>,
    model: Option<&'a str>,
    usage: Option<TurnUsage>,
    created_at: i64,
}

fn insert_aside_with_cost(store: &Store, project_id: ProjectId, spec: AsideSpec<'_>) -> i64 {
    let mut a = store
        .insert_aside(project_id, spec.node_id, spec.node_id, "quick btw")
        .unwrap();
    a.status = NodeStatus::Done;
    a.content = clerse_protocol::NodeContent {
        text: "answer".into(),
        cost_usd: spec.cost_usd,
        session_cost_usd: spec.session_cost_usd,
        model: spec.model.map(str::to_owned),
        usage: spec.usage,
        ..Default::default()
    };
    store.save_aside(&a).unwrap();
    store
        .db()
        .execute(
            "UPDATE asides SET created_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![a.id, spec.created_at],
        )
        .unwrap();
    a.id
}

#[test]
fn cost_report_includes_btw_asides_in_every_total() {
    let (_dir, store) = open_store();
    let p1 = store.add_project("/p/clerse", "clerse").unwrap();
    let p2 = store.add_project("/p/notes", "notes").unwrap();

    let day0 = 20_794 * DAY_MS; // 2026-12-07 UTC
    let day1 = 20_795 * DAY_MS; // 2026-12-08 UTC
    let now = day1 + 12 * 3_600_000;

    // Chat 1: assistant turn on day 0 ($1.00, opus) + btw aside on day 1 ($0.50, haiku).
    let a1 = insert_turn(
        &store,
        p1.id,
        TurnSpec {
            parent: None,
            prompt: "build feature",
            title: Some("Feature chat"),
            cost_usd: Some(1.0),
            session_cost_usd: Some(1.0),
            model: Some("claude-opus-5-5"),
            usage: Some(TurnUsage {
                input_tokens: 100,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 0,
                output_tokens: 50,
            }),
            created_at: day0 + 3_600_000,
        },
    );
    insert_aside_with_cost(
        &store,
        p1.id,
        AsideSpec {
            node_id: Some(a1),
            cost_usd: Some(0.5),
            session_cost_usd: Some(99.0), // session_cost_usd must be ignored
            model: Some("claude-haiku-5-5"),
            usage: Some(TurnUsage {
                input_tokens: 200,
                cache_creation_input_tokens: 300,
                cache_read_input_tokens: 4_000,
                output_tokens: 100,
            }),
            created_at: day1 + 3_600_000,
        },
    );

    // Chat 2: assistant turn BEFORE window, but an in-window btw aside anchored on it ($0.75).
    let old_a = insert_turn(
        &store,
        p1.id,
        TurnSpec {
            parent: None,
            prompt: "old chat prompt",
            title: Some("Old chat"),
            cost_usd: Some(5.0),
            session_cost_usd: Some(5.0),
            model: Some("claude-opus-5-5"),
            usage: None,
            created_at: day0 - 5 * DAY_MS,
        },
    );
    insert_aside_with_cost(
        &store,
        p1.id,
        AsideSpec {
            node_id: Some(old_a),
            cost_usd: Some(0.75),
            session_cost_usd: Some(5.75),
            model: Some("claude-opus-5-5"),
            usage: None,
            created_at: day1 + 2 * 3_600_000,
        },
    );

    // Out-of-window aside must be excluded.
    insert_aside_with_cost(
        &store,
        p1.id,
        AsideSpec {
            node_id: Some(a1),
            cost_usd: Some(42.0),
            session_cost_usd: Some(42.0),
            model: Some("claude-opus-5-5"),
            usage: None,
            created_at: day0 - 2 * DAY_MS,
        },
    );

    // Unanchored aside in p2 (node_id = None): still counts in total, days, tokens, model, canvas.
    insert_aside_with_cost(
        &store,
        p2.id,
        AsideSpec {
            node_id: None,
            cost_usd: Some(0.25),
            session_cost_usd: Some(0.25),
            model: Some("claude-sonnet-5-5"),
            usage: Some(TurnUsage {
                input_tokens: 50,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 0,
                output_tokens: 50,
            }),
            created_at: day1 + 4 * 3_600_000,
        },
    );

    let r = store.cost_report(2, 0, now).unwrap();
    assert!((r.total_usd - 2.5).abs() < 1e-9, "total: {}", r.total_usd);
    assert!((r.days[0].usd - 1.0).abs() < 1e-9);
    assert!((r.days[1].usd - 1.5).abs() < 1e-9);

    let toks = r.tokens.expect("tokens recorded");
    assert_eq!(toks.input_uncached, 100 + 200 + 300 + 50);
    assert_eq!(toks.input_cached, 4_000);
    assert_eq!(toks.output, 50 + 100 + 50);
    assert!(toks.cache_saved_usd.unwrap() > 0.0);

    // by_model: opus $1.75 (150 tok from a1), haiku $0.50 (4600 tok), sonnet $0.25 (100 tok).
    assert_eq!(r.by_model.len(), 3);
    assert_eq!(r.by_model[0].model, "claude-opus-5-5");
    assert!((r.by_model[0].usd - 1.75).abs() < 1e-9);
    assert_eq!(r.by_model[0].tokens, Some(150));
    assert_eq!(r.by_model[1].model, "claude-haiku-5-5");
    assert!((r.by_model[1].usd - 0.5).abs() < 1e-9);
    assert_eq!(r.by_model[1].tokens, Some(4_600));
    assert_eq!(r.by_model[2].model, "claude-sonnet-5-5");
    assert!((r.by_model[2].usd - 0.25).abs() < 1e-9);
    assert_eq!(r.by_model[2].tokens, Some(100));

    // by_chat: Feature chat ($1.50, 4750 tok) and Old chat ($0.75, None tok).
    assert_eq!(r.by_chat.len(), 2);
    assert_eq!(r.by_chat[0].name, "Feature chat");
    assert!((r.by_chat[0].usd - 1.5).abs() < 1e-9);
    assert_eq!(r.by_chat[0].tokens, Some(4_750));
    assert_eq!(r.by_chat[1].name, "Old chat");
    assert!((r.by_chat[1].usd - 0.75).abs() < 1e-9);
    assert_eq!(r.by_chat[1].tokens, None);

    // by_canvas: clerse ($2.25, 2 chats, 4750 tok), notes ($0.25, 0 chats, 100 tok).
    assert_eq!(r.by_canvas.len(), 2);
    assert_eq!(r.by_canvas[0].name, "clerse");
    assert!((r.by_canvas[0].usd - 2.25).abs() < 1e-9);
    assert_eq!(r.by_canvas[0].chats, 2);
    assert_eq!(r.by_canvas[0].tokens, Some(4_750));
    assert_eq!(r.by_canvas[1].name, "notes");
    assert!((r.by_canvas[1].usd - 0.25).abs() < 1e-9);
    assert_eq!(r.by_canvas[1].chats, 0);
    assert_eq!(r.by_canvas[1].tokens, Some(100));
}

#[test]
fn cost_report_merges_resent_root_chain_into_one_section() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p/clerse", "clerse").unwrap();
    let now = 20_795 * DAY_MS + 12 * 3_600_000;

    let insert_root_attempt = |prompt: &str,
                               title: Option<&str>,
                               resend_of: Option<i64>,
                               cost_usd: f64,
                               in_tok: u64|
     -> (i64, i64) {
        let u = store
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent {
                    text: prompt.into(),
                    title: title.map(str::to_owned),
                    resend_of,
                    ..Default::default()
                },
            )
            .unwrap();
        let a = store
            .insert_node(
                p.id,
                Some(u.id),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent {
                    text: "ok".into(),
                    cost_usd: Some(cost_usd),
                    model: Some("claude-opus-5-5".into()),
                    usage: Some(TurnUsage {
                        input_tokens: in_tok,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .db()
            .execute(
                "UPDATE nodes SET created_at = ?2, updated_at = ?2 WHERE id IN (?1, ?3)",
                params![u.id, now - 1_000, a.id],
            )
            .unwrap();
        (u.id, a.id)
    };

    let (u1, _a1) = insert_root_attempt("first try", Some("One section"), None, 1.0, 1_000);
    let (u2, a2) = insert_root_attempt("second try", None, Some(u1), 2.0, 2_000);
    let (_u3, _a3) = insert_root_attempt("third try", None, Some(u2), 0.5, 500);
    // An aside anchored on a re-asked attempt rolls into the same canonical root.
    insert_aside_with_cost(
        &store,
        p.id,
        AsideSpec {
            node_id: Some(a2),
            cost_usd: Some(0.25),
            session_cost_usd: None,
            model: Some("claude-opus-5-5"),
            usage: Some(TurnUsage {
                input_tokens: 250,
                ..Default::default()
            }),
            created_at: now - 500,
        },
    );

    let r = store.cost_report(7, 0, now).unwrap();
    assert!((r.total_usd - 3.75).abs() < 1e-9);
    assert_eq!(
        r.by_chat.len(),
        1,
        "re-asked roots stay one section: {:?}",
        r.by_chat
    );
    assert_eq!(r.by_chat[0].root_node, u1);
    assert_eq!(r.by_chat[0].name, "One section");
    assert!((r.by_chat[0].usd - 3.75).abs() < 1e-9);
    assert_eq!(r.by_chat[0].tokens, Some(3_750));
    assert_eq!(r.by_canvas.len(), 1);
    assert_eq!(r.by_canvas[0].chats, 1);
    assert!((r.by_canvas[0].usd - 3.75).abs() < 1e-9);
}

#[test]
fn internal_aside_cost_is_counted_and_hidden_from_aside_history() {
    let (_dir, store) = open_store();
    let p = store.add_project("/tmp/desc-cost", "desc-cost").unwrap();
    let u = store
        .insert_node(
            p.id,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent {
                text: "hello".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let a = store
        .insert_node(
            p.id,
            Some(u.id),
            Role::Assistant,
            NodeStatus::Done,
            NodeContent {
                text: "world".into(),
                cost_usd: Some(0.50),
                model: Some("claude-haiku-5-5".into()),
                usage: Some(TurnUsage {
                    input_tokens: 100,
                    output_tokens: 50,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let describe_content = NodeContent {
        cost_usd: Some(0.15),
        model: Some("claude-haiku-5-5".into()),
        usage: Some(TurnUsage {
            input_tokens: 20,
            cache_read_input_tokens: 500,
            output_tokens: 15,
            ..Default::default()
        }),
        ..Default::default()
    };
    let internal_id = store
        .record_internal_aside_cost(p.id, u.id, 1, Some(a.id), &describe_content)
        .unwrap();

    // Hidden from btw history and direct aside lookups.
    assert!(store.list_asides(p.id).unwrap().is_empty());
    assert!(store.get_aside(internal_id).unwrap().is_none());
    assert!(!store.soft_delete_aside(internal_id).unwrap());

    // Included in every cost breakdown for the chat and canvas.
    let r = store.cost_report(7, 0, super::super::now_ms()).unwrap();
    assert!((r.total_usd - 0.65).abs() < 1e-9, "{r:?}");
    assert_eq!(r.by_chat.len(), 1);
    assert_eq!(r.by_chat[0].root_node, u.id);
    assert!((r.by_chat[0].usd - 0.65).abs() < 1e-9);
    assert_eq!(r.by_chat[0].tokens, Some(685));
    assert_eq!(r.by_canvas.len(), 1);
    assert!((r.by_canvas[0].usd - 0.65).abs() < 1e-9);
}
