use super::*;
use crate::features::session_messages::{
    SessionMessage, SessionMessages, SessionReply, SessionSaid,
};
use clerse_protocol::{
    EndReason, FIRST_ACCOUNT, ItemState, NodeContent, NodeStatus, Role, TurnUsage,
};
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};

const DAY_MS: i64 = 86_400_000;

fn at(ms: i64, zone: TimeZone) -> Zoned {
    Timestamp::from_millisecond(ms).unwrap().to_zoned(zone)
}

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
    let (_dir, store) = open_store();
    for (days, date) in [
        (0, "1970-01-01"),
        (11_016, "2000-02-29"),
        (19_782, "2024-02-29"),
        (19_783, "2024-03-01"),
        (20_795, "2026-12-08"),
    ] {
        let now = at(days * DAY_MS, TimeZone::UTC);
        let report = store.cost_report(1, &now).unwrap();
        assert_eq!(report.days[0].day, date);
    }
}

#[test]
fn empty_store_returns_zeroed_day_buckets_and_no_tokens() {
    let (_dir, store) = open_store();
    let now = 20_795 * DAY_MS + 15 * 3_600_000;
    let r = store.cost_report(30, &at(now, TimeZone::UTC)).unwrap();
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
    let r = store.cost_report(1, &at(now, TimeZone::UTC)).unwrap();
    assert_eq!((r.turns_without_cost, r.total_usd), (2, 1.0));
}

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

    let r = store.cost_report(1, &at(now, TimeZone::UTC)).unwrap();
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

#[test]
fn cost_report_aggregates_per_turn_cost_tz_buckets_archived_canvases_and_tokens() {
    let (_dir, store) = open_store();
    let active = store.add_project("/p/clerse", "clerse").unwrap();
    let archived = store.add_project("/p/old", "old-lab").unwrap();
    store
        .update_project(archived.id, None, Some(ItemState::Archived), None, None)
        .unwrap()
        .unwrap();

    let dec5_utc0 = 20_792 * DAY_MS;
    let dec7_utc0 = 20_794 * DAY_MS;
    let dec8_utc0 = 20_795 * DAY_MS;
    let now = dec8_utc0 + 2 * 3_600_000;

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

    let r = store
        .cost_report(3, &at(now, TimeZone::fixed(Offset::constant(-5))))
        .unwrap();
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

    assert_eq!(r.by_chat.len(), 2);
    assert_eq!(r.by_chat[0].name, "Permission bridge");
    assert_eq!(r.by_chat[0].branches, 1);
    assert_eq!(r.by_chat[0].tokens, Some(10_500));
    assert_eq!(r.by_chat[1].name, "archived experiment prompt");
    assert_eq!(r.by_chat[1].project_name, "old-lab");
    assert_eq!(r.by_chat[1].tokens, None);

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
    let r = store.cost_report(7, &at(now, TimeZone::UTC)).unwrap();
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
fn a_day_of_the_cost_report_is_as_long_as_its_clock_makes_it() {
    let changes = [
        (
            "2025-03-10T12:00[America/New_York]",
            [
                ("2025-03-08", "2025-03-08T23:59:59-05:00"),
                ("2025-03-09", "2025-03-09T00:00:00-05:00"),
                ("2025-03-10", "2025-03-10T00:00:00-04:00"),
            ],
        ),
        (
            "2025-11-03T12:00[America/New_York]",
            [
                ("2025-11-01", "2025-11-01T00:00:00-04:00"),
                ("2025-11-02", "2025-11-02T00:00:00-04:00"),
                ("2025-11-03", "2025-11-03T00:00:00-05:00"),
            ],
        ),
        (
            "2025-09-08T12:00[America/Santiago]",
            [
                ("2025-09-06", "2025-09-06T23:59:59-04:00"),
                ("2025-09-07", "2025-09-07T01:00:00-03:00"),
                ("2025-09-08", "2025-09-08T00:00:00-03:00"),
            ],
        ),
    ];
    for (now, turns) in changes {
        let (_dir, store) = open_store();
        let project_id = store.add_project("/p", "p").unwrap().id;
        for (usd, (_, sent)) in [1.0, 2.0, 4.0].into_iter().zip(turns) {
            let turn = TurnSpec {
                parent: None,
                prompt: "hi",
                title: None,
                cost_usd: Some(usd),
                session_cost_usd: None,
                model: None,
                usage: None,
                created_at: sent.parse::<Timestamp>().unwrap().as_millisecond(),
            };
            insert_turn(&store, project_id, turn);
        }
        let report = store.cost_report(3, &now.parse().unwrap()).unwrap();
        let days: Vec<_> = (report.days.iter())
            .map(|d| (d.day.as_str(), d.usd))
            .collect();
        let [a, b, c] = turns.map(|(day, _)| day);
        assert_eq!(days, [(a, 1.0), (b, 2.0), (c, 4.0)], "{now}");
    }
}

#[test]
fn cost_report_includes_btw_asides_in_every_total() {
    let (_dir, store) = open_store();
    let p1 = store.add_project("/p/clerse", "clerse").unwrap();
    let p2 = store.add_project("/p/notes", "notes").unwrap();

    let day0 = 20_794 * DAY_MS;
    let day1 = 20_795 * DAY_MS;
    let now = day1 + 12 * 3_600_000;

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
            session_cost_usd: Some(99.0),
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

    let r = store.cost_report(2, &at(now, TimeZone::UTC)).unwrap();
    assert!((r.total_usd - 2.5).abs() < 1e-9, "total: {}", r.total_usd);
    assert!((r.days[0].usd - 1.0).abs() < 1e-9);
    assert!((r.days[1].usd - 1.5).abs() < 1e-9);

    let toks = r.tokens.expect("tokens recorded");
    assert_eq!(toks.input_uncached, 100 + 200 + 300 + 50);
    assert_eq!(toks.input_cached, 4_000);
    assert_eq!(toks.output, 50 + 100 + 50);
    assert!(toks.cache_saved_usd.unwrap() > 0.0);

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

    assert_eq!(r.by_chat.len(), 2);
    assert_eq!(r.by_chat[0].name, "Feature chat");
    assert!((r.by_chat[0].usd - 1.5).abs() < 1e-9);
    assert_eq!(r.by_chat[0].tokens, Some(4_750));
    assert_eq!(r.by_chat[1].name, "Old chat");
    assert!((r.by_chat[1].usd - 0.75).abs() < 1e-9);
    assert_eq!(r.by_chat[1].tokens, None);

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

    let r = store.cost_report(7, &at(now, TimeZone::UTC)).unwrap();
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

    assert!(store.list_asides(p.id).unwrap().is_empty());
    assert!(store.get_aside(internal_id).unwrap().is_none());
    assert!(!store.soft_delete_aside(internal_id).unwrap());

    let r = store.cost_report(7, &Zoned::now()).unwrap();
    assert!((r.total_usd - 0.65).abs() < 1e-9, "{r:?}");
    assert_eq!(r.by_chat.len(), 1);
    assert_eq!(r.by_chat[0].root_node, u.id);
    assert!((r.by_chat[0].usd - 0.65).abs() < 1e-9);
    assert_eq!(r.by_chat[0].tokens, Some(685));
    assert_eq!(r.by_canvas.len(), 1);
    assert!((r.by_canvas[0].usd - 0.65).abs() < 1e-9);
}

#[test]
fn the_read_of_a_cost_report_holds_up_no_save() {
    let (_dir, store) = open_store();
    let read = store.snapshot().unwrap();
    std::thread::scope(|s| {
        let (done, saved) = std::sync::mpsc::channel();
        let store = &store;
        s.spawn(move || {
            done.send(store.add_project("/p", "p").map(|p| p.id))
                .unwrap();
        });
        let saved = saved.recv_timeout(std::time::Duration::from_secs(5));
        let id = saved.expect("a save while the report reads").unwrap();
        let seen: i64 = (read.db)
            .query_row("SELECT COUNT(*) FROM projects WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            seen, 0,
            "the report reads the store as it was when it began"
        );
    });
}

#[test]
fn a_branch_at_the_first_message_counts_to_its_chat_until_a_clear_cuts_it_loose() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let turn = |text: &str, cost_usd, of: NodeContent| {
        let asked = NodeContent {
            text: text.into(),
            ..of
        };
        let head = store
            .insert_node(p, None, Role::User, NodeStatus::Done, asked)
            .unwrap()
            .id;
        let answer = NodeContent {
            cost_usd: Some(cost_usd),
            ..Default::default()
        };
        store
            .insert_node(p, Some(head), Role::Assistant, NodeStatus::Done, answer)
            .unwrap();
        head
    };
    let beside = |message| NodeContent {
        branch_head: true,
        branch_of: Some(message),
        ..Default::default()
    };
    let chat = turn("chat", 1.0, NodeContent::default());
    let branch = turn("branch", 2.0, beside(chat));
    let again = NodeContent {
        resend_of: Some(branch),
        ..beside(chat)
    };
    turn("branch again", 4.0, again);
    turn("branch of the branch", 8.0, beside(branch));

    let report = || {
        let r = store.cost_report(1, &Zoned::now()).unwrap();
        let chats: Vec<_> = (r.by_chat.into_iter())
            .map(|c| (c.root_node, c.name, c.branches, c.usd))
            .collect();
        let canvas = &r.by_canvas[0];
        (chats, canvas.chats, canvas.branches, canvas.usd)
    };
    assert_eq!(report(), (vec![(chat, "chat".into(), 2, 15.0)], 1, 2, 15.0));
    store.clear_window(chat, 1, &[], &[branch], 0).unwrap();
    let chats = vec![
        (branch, "branch".into(), 1, 14.0),
        (chat, "chat".into(), 0, 1.0),
    ];
    assert_eq!(report(), (chats, 2, 1, 15.0));
}

#[test]
fn a_branch_whose_message_was_purged_keeps_its_cost() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let node = |parent, role, content| {
        (store.insert_node(p, parent, role, NodeStatus::Done, content))
            .unwrap()
            .id
    };
    let chat = node(None, Role::User, NodeContent::default());
    let made = NodeContent {
        branch_head: true,
        branch_of: Some(chat),
        ..Default::default()
    };
    let branch = node(None, Role::User, made);
    let answer = NodeContent {
        cost_usd: Some(2.0),
        ..Default::default()
    };
    node(Some(branch), Role::Assistant, answer);
    assert!(store.soft_delete_node(chat).unwrap());
    store.purge_deleted(i64::MAX).unwrap();

    let r = store.cost_report(1, &Zoned::now()).unwrap();
    assert_eq!((r.by_chat.len(), r.by_chat[0].root_node), (1, branch));
    assert_eq!((r.by_chat[0].usd, r.by_canvas[0].usd), (2.0, 2.0));
}

#[test]
fn the_cost_report_and_a_node_go_the_same_way_toward_the_chat() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let node = |parent, content| {
        store
            .insert_node(p, parent, Role::User, NodeStatus::Done, content)
            .unwrap()
    };
    let plain = NodeContent::default;
    let retry = |of| NodeContent {
        resend_of: Some(of),
        ..plain()
    };
    let branch = |of| NodeContent {
        branch_head: true,
        branch_of: Some(of),
        ..plain()
    };
    let chat = node(None, plain()).id;
    let reply = node(Some(chat), plain()).id;
    let beside = node(None, branch(chat)).id;
    let detached = NodeContent {
        detached_from: Some(chat),
        ..branch(chat)
    };
    let no_head = NodeContent {
        branch_head: false,
        ..branch(chat)
    };
    let again = NodeContent {
        resend_of: Some(beside),
        ..branch(chat)
    };
    let sql = format!("SELECT {TOWARD_CHAT} FROM nodes n WHERE id = ?1");
    for (what, n, up) in [
        ("message", node(None, plain()), None),
        ("reply", node(Some(chat), plain()), Some(chat)),
        ("retry", node(None, retry(chat)), Some(chat)),
        ("retry below", node(Some(chat), retry(reply)), Some(chat)),
        ("branch", node(None, branch(chat)), Some(chat)),
        ("branch below", node(Some(reply), branch(chat)), Some(reply)),
        ("retry of a branch", node(None, again), Some(beside)),
        ("detached branch", node(None, detached), None),
        ("no branch head", node(None, no_head), None),
    ] {
        let in_sql: Option<i64> = (store.db()).query_row(&sql, [n.id], |r| r.get(0)).unwrap();
        assert_eq!((in_sql, n.toward_chat()), (up, up), "{what}");
    }
}

#[test]
fn a_wiped_chat_is_named_so_in_the_costs() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let now = Zoned::now();
    let turn = |parent, prompt, title, cost_usd| {
        let spec = TurnSpec {
            parent,
            prompt,
            title,
            cost_usd: Some(cost_usd),
            session_cost_usd: None,
            model: None,
            usage: None,
            created_at: now.timestamp().as_millisecond(),
        };
        let reply = insert_turn(&store, p, spec);
        let chat = store.window_head(reply).unwrap().unwrap();
        (chat, reply)
    };
    let (chat, reply) = turn(None, "asks", Some("the old title"), 4.0);
    turn(None, "another chat", None, 1.0);
    turn(Some(reply), "goes on", None, 8.0);
    let (branch, _) = turn(Some(reply), "tries", Some("a branch"), 2.0);
    assert_ne!(branch, chat);

    let assert_named = |name: &str, what: &str| {
        let r = store.cost_report(1, &now).unwrap();
        let chats: Vec<_> = r.by_chat.iter().map(|c| (&*c.name, c.usd)).collect();
        assert_eq!(chats, [(name, 14.0), ("another chat", 1.0)], "{what}");
        assert_eq!((r.total_usd, r.by_canvas[0].usd), (15.0, 15.0), "{what}");
    };
    assert_named("the old title", "before");
    store.wipe(branch, 1).unwrap().unwrap();
    assert_named("the old title", "its branch is wiped");
    let wipe = store.wipe(chat, 1).unwrap().unwrap().wipe;
    assert_named("Wiped chat", "it waits");
    assert!(store.unwipe(wipe.id).unwrap().unwrap().is_ok());
    assert_named("the old title", "after Undo");
    store.wipe(chat, 1).unwrap().unwrap();
    assert!(store.erase_chat(chat).unwrap().is_some());
    assert_named("Wiped chat", "erased");
}

fn typed(at: i64, text: &str) -> SessionMessage {
    SessionMessage {
        uuid: Some(format!("{text}-{at}")),
        at: Some(at),
        entrypoint: Some("cli".into()),
        said: SessionSaid::Person {
            text: text.into(),
            attachments: vec![],
        },
    }
}

fn answered(at: i64) -> SessionMessage {
    let content = NodeContent {
        text: "ok".into(),
        model: Some("terminal".into()),
        usage: Some(tokens(1_000, 500)),
        ..Default::default()
    };
    SessionMessage {
        said: SessionSaid::Reply(Box::new(SessionReply {
            content,
            ..Default::default()
        })),
        ..typed(at, "answer")
    }
}

fn tokens(input_tokens: u64, output_tokens: u64) -> TurnUsage {
    TurnUsage {
        input_tokens,
        output_tokens,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: 0,
    }
}

#[test]
fn only_what_clerse_ran_itself_counts_in_a_chat_opened_from_a_session_file() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let now = 20_795 * DAY_MS + DAY_MS / 2;
    let turn = |parent, prompt, cost_usd, usage| {
        let spec = TurnSpec {
            parent,
            prompt,
            title: None,
            cost_usd,
            session_cost_usd: None,
            model: Some("ours"),
            usage,
            created_at: now,
        };
        insert_turn(&store, p, spec)
    };
    turn(None, "before", Some(4.0), Some(tokens(10, 20)));
    let reports = || [1, 30].map(|days| store.cost_report(days, &at(now, TimeZone::UTC)).unwrap());
    let before = reports();

    let file = |new| SessionMessages {
        name: None,
        grown: vec![],
        new,
        left: vec![],
        something_missing: false,
        read_up_to: None,
    };
    let old = [90, 3].map(|days| now - days * DAY_MS);
    let read = old
        .into_iter()
        .flat_map(|at| [typed(at, "one"), answered(at)]);
    let read = file(read.chain([typed(now, "two")]).collect());
    (store.open_session(p, FIRST_ACCOUNT, "session", None, read)).unwrap();
    assert_eq!(reports(), before, "opened");

    let nodes = store.list_visible_nodes(p).unwrap();
    let tip = nodes.iter().map(|n| n.id).max().unwrap();
    let head = store.window_head(tip).unwrap().unwrap();
    let end = store.session_end(tip).unwrap().unwrap();
    let read = file(vec![
        answered(now + 1),
        typed(now + 2, "three"),
        answered(now + 3),
    ]);
    store.add_to_session(&end, read).unwrap();
    let tip = store.line_tip(head).unwrap().unwrap();
    assert_eq!(store.window_line_ids(head).unwrap().len(), 8);
    assert_eq!(reports(), before, "read before a send");

    let known = turn(Some(tip), "four", Some(2.0), Some(tokens(1, 2)));
    turn(Some(known), "five", None, None);
    let mut expected = before;
    for report in &mut expected {
        report.total_usd += 2.0;
        report.turns_without_cost += 1;
        report.days.last_mut().unwrap().usd += 2.0;
        let sum = report.tokens.as_mut().unwrap();
        (sum.input_uncached, sum.output) = (11, 22);
        let model = &mut report.by_model[0];
        (model.usd, model.tokens) = (6.0, Some(33));
        let canvas = &mut report.by_canvas[0];
        (canvas.chats, canvas.usd, canvas.tokens) = (2, 6.0, Some(33));
        report.by_chat.push(CostChat {
            root_node: head,
            name: "one".into(),
            usd: 2.0,
            tokens: Some(3),
            ..report.by_chat[0].clone()
        });
    }
    assert_eq!(reports(), expected, "two replies of our own");

    store.wipe(head, 1).unwrap().unwrap();
    assert!(store.erase_chat(head).unwrap().is_some());
    for report in &mut expected {
        report.by_chat[1].name = "Wiped chat".into();
    }
    assert_eq!(reports(), expected, "erased");
}

#[test]
fn the_cost_report_reads_no_message_of_a_chat_from_before_its_period() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let now = 20_795 * DAY_MS;
    let turn = |prompt, created_at| {
        let spec = TurnSpec {
            parent: None,
            prompt,
            title: None,
            cost_usd: Some(1.0),
            session_cost_usd: None,
            model: None,
            usage: None,
            created_at,
        };
        store
            .window_head(insert_turn(&store, p, spec))
            .unwrap()
            .unwrap()
    };
    let old = turn("old", now - 40 * DAY_MS);
    let new = turn("new", now);
    let broken = "UPDATE nodes SET content_json = '{' WHERE id = ?1 OR parent_id = ?1";
    assert_eq!(store.db().execute(broken, [old]).unwrap(), 2);

    let report = store.cost_report(30, &at(now, TimeZone::UTC)).unwrap();
    let chats: Vec<_> = (report.by_chat.iter())
        .map(|c| (c.root_node, &*c.name, c.usd))
        .collect();
    assert_eq!(chats, [(new, "new", 1.0)]);
}

#[test]
fn the_cost_report_goes_through_all_messages_once() {
    let (_dir, store) = open_store();
    let db = store.db();
    let heads = heads_sql();
    let mut scans = vec![];
    for sql in [SPENT, PARENT, BRANCHES_BELOW, NAME, PROJECT_NAMES, &heads] {
        let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let args = vec![1; plan.parameter_count()];
        let steps = plan
            .query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(3))
            .unwrap();
        scans.extend(steps.map(Result::unwrap).filter(|s| s.starts_with("SCAN")));
    }
    scans.retain(|s| !["SCAN CONSTANT ROW", "SCAN below"].contains(&s.as_str()));
    assert_eq!(scans, ["SCAN nodes", "SCAN asides", "SCAN projects"]);
}

#[test]
fn equal_costs_have_the_same_sum_in_any_order() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let now = 20_795 * DAY_MS;
    let turn = |parent, prompt, cost_usd| {
        let spec = TurnSpec {
            parent,
            prompt,
            title: None,
            cost_usd: Some(cost_usd),
            session_cost_usd: None,
            model: Some(prompt),
            usage: None,
            created_at: now,
        };
        insert_turn(&store, p, spec)
    };
    for (chat, costs) in [("a", [0.3, 0.2, 0.1]), ("b", [0.1, 0.2, 0.3])] {
        costs
            .into_iter()
            .fold(None, |above, usd| Some(turn(above, chat, usd)));
    }
    let report = store.cost_report(1, &at(now, TimeZone::UTC)).unwrap();
    let chats: Vec<_> = report.by_chat.iter().map(|c| (&*c.name, c.usd)).collect();
    assert_eq!(chats, [("a", 0.6), ("b", 0.6)]);
    let models: Vec<_> = (report.by_model.iter())
        .map(|m| (&*m.model, m.usd))
        .collect();
    assert_eq!(models, [("a", 0.6), ("b", 0.6)]);
}

#[test]
fn branches_are_counted_in_the_whole_chat_but_not_below_a_deleted_message() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let now = 20_795 * DAY_MS;
    let turn = |parent, prompt, days_ago| {
        let spec = TurnSpec {
            parent,
            prompt,
            title: None,
            cost_usd: Some(1.0),
            session_cost_usd: None,
            model: None,
            usage: None,
            created_at: now - days_ago * DAY_MS,
        };
        insert_turn(&store, p, spec)
    };
    let first = turn(None, "chat", 90);
    let goes_on = turn(Some(first), "goes on", 80);
    turn(Some(first), "old branch", 80);
    let deleted = turn(Some(first), "deleted branch", 70);
    turn(Some(deleted), "below", 60);
    turn(Some(deleted), "branch below", 60);
    let asked = store.get_node(deleted).unwrap().unwrap().parent_id.unwrap();
    assert!(store.soft_delete_node(asked).unwrap());
    turn(Some(goes_on), "new", 0);

    let report = store.cost_report(1, &at(now, TimeZone::UTC)).unwrap();
    let chats: Vec<_> = (report.by_chat.iter())
        .map(|c| (&*c.name, c.branches, c.usd))
        .collect();
    assert_eq!(chats, [("chat", 1, 1.0)]);
}

#[test]
fn of_equal_costs_the_one_with_more_tokens_comes_first_however_it_was_split() {
    let (_dir, store) = open_store();
    let p = store.add_project("/p", "p").unwrap().id;
    let now = 20_795 * DAY_MS;
    let turn = |parent, prompt, cost_usd, input_tokens| {
        let spec = TurnSpec {
            parent,
            prompt,
            title: None,
            cost_usd: Some(cost_usd),
            session_cost_usd: None,
            model: Some(prompt),
            usage: Some(tokens(input_tokens, 0)),
            created_at: now,
        };
        insert_turn(&store, p, spec)
    };
    turn(None, "whole", 0.0004, 10);
    let first = turn(None, "split", 0.0002, 10);
    turn(Some(first), "split", 0.0002, 10);
    let report = store.cost_report(1, &at(now, TimeZone::UTC)).unwrap();
    let chats: Vec<_> = report.by_chat.iter().map(|c| (&*c.name, c.usd)).collect();
    assert_eq!(chats, [("split", 0.0004), ("whole", 0.0004)]);
    let models: Vec<_> = (report.by_model.iter())
        .map(|m| (&*m.model, m.usd))
        .collect();
    assert_eq!(models, [("split", 0.0004), ("whole", 0.0004)]);
}
