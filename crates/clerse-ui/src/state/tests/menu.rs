use super::*;
use crate::hub::live::Layer;

fn menu_model() -> Model {
    let mut m = model();
    assert!(press(&mut m, &["tab"]).is_empty());
    assert_eq!(
        m.menu_refresh(),
        vec![
            Call::ProjectList {},
            Call::CollectionList {},
            Call::SettingsGet {
                scope: "global".into(),
                key: "permission_timeout_secs".into()
            },
            Call::InboxList {},
            Call::AllowRuleList {},
            Call::FolderList {},
            Call::ShellRunning {},
            Call::AgentWaiting {},
            Call::SettingsGet {
                scope: "global".into(),
                key: "permission_on_timeout".into()
            },
            Call::SettingsGet {
                scope: "global".into(),
                key: "questions_wait".into()
            },
            Call::UsageLimits {},
            Call::UsageCost {
                days: 30,
                tz: Some("UTC".into()),
                tz_offset_min: 0
            },
        ]
    );
    let calls = m.on_response(
        &Call::ProjectList {},
        Ok(json!([project(1, "a"), project(2, "b")])),
    );
    assert_eq!(calls, vec![Call::NodeList { project_id: 2 }]);
    let mut b = vec![
        node(10, None, Role::User),
        node(11, Some(10), Role::Assistant),
    ];
    for n in &mut b {
        n.project_id = 2;
    }
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(b)));
    m.on_response(
        &Call::SettingsGet {
            scope: "global".into(),
            key: "permission_timeout_secs".into(),
        },
        Ok(json!(90)),
    );
    m
}

#[test]
fn the_menu_sees_every_project_and_the_pending_requests() {
    let mut m = menu_model();
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    let live = m.menu_live(0);
    assert_eq!(live.projects.len(), 2);
    assert_eq!(live.nodes.of(1).unwrap().len(), 4);
    assert_eq!(live.nodes.of(2).unwrap().len(), 2);
    assert_eq!(live.pending.len(), 1);
    assert_eq!(live.timeout_secs, Some(90));
    m.apply(Event::NodeCreated {
        node: node(5, Some(4), Role::Assistant),
    });
    assert_eq!(m.menu_live(0).nodes.of(1).unwrap().len(), 5);
}

#[test]
fn the_hubs_view_copies_nothing_of_the_model() {
    let mut m = menu_model();
    let written = json!({"file_path": "/w/a", "content": "x".repeat(500 * 1024)});
    m.apply(Event::ControlRequest(permission("r1", "Write", written)));
    m.apply(Event::ProjectActivity {
        project_id: 2,
        running_since: Some(1),
    });
    let on_timeout = Call::SettingsGet {
        scope: "global".into(),
        key: "permission_on_timeout".into(),
    };
    let cost = Call::UsageCost {
        days: 30,
        tz: None,
        tz_offset_min: 0,
    };
    let report = clerse_protocol::CostReport {
        days: vec![clerse_protocol::CostDay {
            day: "2026-12-08".into(),
            usd: 42.5,
        }],
        ..Default::default()
    };
    let agent = json!({"id": 5, "project_id": 2, "chat_id": 10, "parent_node_id": 10,
        "tool_call_id": "t5", "description": "d", "status": "running", "asks_folder": true,
        "started_at": 1});
    let shell = json!({"id": 1, "project_id": 1, "chat_id": 1, "parent_node_id": 1,
        "tool_call_id": "t1", "command": "ls", "status": "running", "started_at": 1});
    for (call, answer) in [
        (
            Call::CollectionList {},
            json!([{"id": 1, "name": "Inbox", "position": 0}]),
        ),
        (
            Call::AccountList {},
            json!([crate::fixtures::account(1, "Claude Code")]),
        ),
        (
            Call::AllowRuleList {},
            json!([{"id": 4, "project_id": 1, "tool": "Bash", "created_at": 1}]),
        ),
        (
            Call::FolderList {},
            json!([{"project_id": 1, "answer": "yes"}]),
        ),
        (
            Call::UsageLimits {},
            json!([{"account_id": 1, "windows": [], "received_at": 1}]),
        ),
        (Call::AgentWaiting {}, json!([agent])),
        (Call::ShellRunning {}, json!([shell])),
        (on_timeout, json!("stop")),
        (cost, json!(report)),
    ] {
        m.on_response(&call, Ok(answer));
    }
    m.home = Some("/home/me".into());
    m.daemon_paths = ("/run/clerse.sock".into(), "/data".into());
    m.unreachable = Some(NoDaemon::Down("newer data".into()));
    let (live, copies) = crate::app::allocs::made_here(|| m.menu_live(0));
    let filled = [
        ("projects", live.projects.len()),
        ("collections", live.collections.len()),
        ("pending", live.pending.len()),
        ("folder_waits", live.folder_waits.len()),
        ("activity", live.activity.len()),
        ("allow_rules", live.allow_rules.len()),
        ("folders", live.folders.len()),
        ("accounts", live.accounts.len()),
        ("usage", live.usage.len()),
        ("agents", live.agents.len()),
        ("shells", live.shells.len()),
        ("cost_report", usize::from(live.cost_report.is_some())),
        ("on_timeout", usize::from(live.on_timeout.is_some())),
        ("unreachable", usize::from(live.unreachable.is_some())),
    ];
    for (list, len) in filled {
        assert_ne!(len, 0, "{list} has something that could be copied");
    }
    assert_eq!(
        copies, 0,
        "allocations of the Hub's view: borrow, copy nothing"
    );
    drop(live);
    let ((), copies) = crate::app::allocs::made_here(|| m.with_menu(|_, _| ()));
    assert_eq!(copies, 0, "allocations of every key and click in the Hub");
}

#[test]
fn the_tick_runs_while_a_shown_pill_or_countdown_moves() {
    let mut m = menu_model();
    let t = TICK_AT;
    assert!(!m.ticks(t, t));
    m.menu_nodes.get_mut(&2).unwrap()[1].status = NodeStatus::Streaming;
    assert!(m.ticks(t, t), "b's pill counts up on the Hub");
    press(&mut m, &["tab"]);
    assert_eq!(m.view, View::Canvas);
    assert!(!m.ticks(t, t), "b's pill is not on the canvas");
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert!(m.ticks(t, t), "the request's countdown");
    m.apply(Event::PermissionDeadline {
        request_id: "r1".into(),
        deadline_ms: None,
        counts_from: None,
    });
    assert!(!m.ticks(t, t), "it waits, and nothing counts");
}

const TICK_AT: i64 = 1_764_000_000_000 + 5_000;

#[test]
fn project_activity_drives_the_hubs_pills_until_the_connection_drops() {
    let mut m = menu_model();
    let t = TICK_AT;
    let pill = |m: &Model| {
        let live = m.menu_live(t);
        live.activity.get(&2).copied()
    };
    m.apply(Event::ProjectActivity {
        project_id: 2,
        running_since: Some(t - 65_000),
    });
    assert_eq!(pill(&m), Some(Some(t - 65_000)));
    assert!(m.ticks(t, t), "b's pill counts up");
    m.apply(Event::ProjectActivity {
        project_id: 2,
        running_since: None,
    });
    assert_eq!(pill(&m), Some(None));
    assert!(!m.ticks(t, t));
    m.apply(Event::ProjectActivity {
        project_id: 2,
        running_since: Some(t),
    });
    m.on_disconnected("test");
    assert_eq!(pill(&m), None);
}

#[test]
fn an_idle_hub_redraws_when_the_minute_turns() {
    let mut m = menu_model();
    let drawn = TICK_AT;
    assert!(!m.ticks(drawn + 54_999, drawn), "the same minute");
    assert!(m.ticks(drawn + 55_000, drawn), "the next one");
    press(&mut m, &["tab"]);
    assert!(!m.ticks(drawn + 9_999, drawn), "within 15 s on the canvas");
    assert!(
        m.ticks(drawn + 15_000, drawn),
        "idle chat ages refresh every 15 s on the canvas (M1)"
    );
}

#[test]
fn opening_the_hub_rereads_the_system_zone_in_the_live_app_only() {
    use crate::hub::live::when::Tz;
    let odd = Tz(jiff::tz::TimeZone::fixed(
        jiff::tz::Offset::from_seconds(12_345).unwrap(),
    ));
    let mut m = menu_model();
    m.tz = odd.clone();
    m.menu_refresh();
    assert_eq!(m.tz, odd);
    m.system_tz = true;
    m.menu_refresh();
    assert_eq!(m.tz, Tz::system());
}

#[test]
fn the_live_app_starts_on_home_with_every_project_loaded_then_opens_one() {
    let mut m = Model::new("/w");
    m.start_in_menu();
    let calls = m.on_connected();
    assert!(calls.contains(&Call::SettingsGet {
        scope: "global".into(),
        key: "permission_timeout_secs".into(),
    }));
    let calls = m.on_response(
        &Call::ProjectList {},
        Ok(json!([project(1, "a"), project(2, "b")])),
    );
    assert!(calls.contains(&Call::EventsSubscribe { project_id: 1 }));
    assert!(calls.contains(&Call::NodeList { project_id: 1 }));
    assert!(calls.contains(&Call::NodeList { project_id: 2 }));
    assert!(!calls.contains(&Call::EventsSubscribe { project_id: 2 }));
    assert_eq!(m.view, View::Menu);
    m.perform(Action::Open {
        project: 2,
        node: None,
    });
    assert_eq!((m.view, m.project), (View::Canvas, Some(2)));
    m.on_disconnected("test");
    m.on_connected();
    let calls = m.on_response(
        &Call::ProjectList {},
        Ok(json!([project(1, "a"), project(2, "b")])),
    );
    assert!(!calls.contains(&Call::NodeList { project_id: 1 }));
}

#[test]
fn with_no_projects_the_live_app_starts_on_the_hub_to_add_one() {
    let mut m = Model::new("/w");
    m.start_in_menu();
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([])));
    assert_eq!(m.view, View::Menu);
    m.menu_refresh();
    m.on_response(&Call::ProjectList {}, Ok(json!([])));
    assert_eq!(m.view, View::Menu);
    let home = crate::hub::live::scene(&m.menu_live(0), &m.menu)
        .screen
        .unwrap();
    assert_eq!(home.shell.sidebar.new_label, "New");
    assert!(
        press(&mut m, &["enter", "j", "k"]).is_empty(),
        "nothing to open"
    );
}

#[test]
fn the_first_workspace_added_elsewhere_opens_with_a_clean_status() {
    let mut m = Model::new("/w");
    m.start_in_menu();
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([])));
    assert!(m.status.starts_with("no projects yet"), "{}", m.status);
    m.apply(Event::ProjectUpdated {
        project: project(3, "elsewhere"),
    });
    assert!(!press(&mut m, &["enter"]).is_empty());
    assert_eq!((m.project, m.status.as_str()), (Some(3), ""));
}

#[test]
fn a_notice_shows_as_the_hub_toast_and_on_the_canvas_status() {
    let mut m = menu_model();
    m.notice("no folder picked".into());
    let scene = |m: &Model| crate::hub::live::scene(&m.menu_live(0), &m.menu);
    let toast = |m: &Model| scene(m).toast.map(|t| t.text);
    assert_eq!(toast(&m).as_deref(), Some("no folder picked"));
    assert_eq!(scene(&m).screen.unwrap().shell.status.extra, "");
    assert!(m.status_is_error());
    m.menu_click(crate::hub::live::Click::Dismiss);
    assert_eq!(toast(&m).as_deref(), Some("no folder picked"));
    m.leave_menu(View::Canvas);
    m.view = View::Menu;
    assert_eq!(toast(&m), None);
}

#[test]
fn the_sidebar_adds_moves_and_deletes_collections_through_the_daemon() {
    use crate::hub::live::Click;
    use clerse_protocol::{Collection, ErrorCode, INBOX, RpcError};
    let mut m = menu_model();
    m.collections = ["Inbox", "Work", "Play"]
        .iter()
        .enumerate()
        .map(|(i, n)| Collection {
            id: INBOX + i as i64,
            name: (*n).into(),
            position: i as u32,
        })
        .collect();
    m.projects[1].collection_id = 2;
    assert!(m.menu_click(Click::AddCollection).is_empty());
    let add = Call::CollectionAdd {
        name: "Reading".into(),
    };
    assert_eq!(
        press(&mut m, &["R", "e", "a", "d", "i", "n", "g", "enter"]),
        std::slice::from_ref(&add)
    );
    for code in [ErrorCode::AlreadyExists, ErrorCode::BadRequest] {
        m.status = "ready".into();
        m.on_response(&add, Err(RpcError::new(code, "no")));
        assert!(m.status_is_error());
        assert_eq!(m.status, "No");
        assert_eq!(press(&mut m, &["enter"]), std::slice::from_ref(&add));
    }
    m.on_response(&add, Err(RpcError::new(ErrorCode::Internal, "disk")));
    assert!(m.status_is_error());
    press(&mut m, &["escape"]);
    assert!(press(&mut m, &["ctrl-h", "k", "k"]).is_empty());
    let delete = Call::CollectionDelete { collection_id: 2 };
    assert_eq!(press(&mut m, &["d", "d"]), std::slice::from_ref(&delete));
    let toast = |m: &Model| m.menu.toast_text().map(str::to_string);
    m.on_response(&delete, Ok(json!([2, 5])));
    assert_eq!(
        toast(&m).as_deref(),
        Some("Deleted Work, 2 canvases moved to Inbox · u undoes")
    );
    assert_eq!(
        press(&mut m, &["u"]),
        [Call::CollectionRestore {
            collection_id: 2,
            project_ids: vec![2, 5],
        }]
    );
    assert_eq!(toast(&m).as_deref(), Some("Undid: delete collection Work"));
    let again = press(&mut m, &["ctrl-r"]);
    assert_eq!(again, std::slice::from_ref(&delete));
    assert_eq!(toast(&m).as_deref(), Some("Redid: delete collection Work"));
    m.on_response(&delete, Ok(json!([2, 5])));
    assert_eq!(press(&mut m, &["u"]).len(), 1);
    assert!(press(&mut m, &["ctrl-h"]).is_empty());
    let mv = |to| Call::CollectionMove {
        collection_id: 3,
        to,
    };
    assert_eq!(press(&mut m, &["<", "<"]), [mv(1)]);
    assert_eq!(press(&mut m, &["u"]), [mv(2)]);
    assert_eq!(toast(&m).as_deref(), Some("Undid: move collection Play"));
    assert_eq!(press(&mut m, &["ctrl-r"]), [mv(1)]);
    assert_eq!(toast(&m).as_deref(), Some("Redid: move collection Play"));
    m.on_response(&mv(1), Ok(json!(null)));
    assert_eq!(press(&mut m, &["u"]), [mv(2)]);
    assert_eq!(press(&mut m, &["<", "<"]), [mv(1)]);
    m.on_response(&mv(1), Err(RpcError::new(ErrorCode::InboxLocked, "no")));
    assert!(press(&mut m, &["u"]).is_empty());
}

#[test]
fn a_refused_collection_change_is_the_hub_toast_and_a_refused_delete_rolls_back() {
    use crate::hub::live::{Click, HomeView, SideFocus};
    use clerse_protocol::{Collection, ErrorCode, INBOX, RpcError};
    let mut m = menu_model();
    m.collections = ["Inbox", "Work"]
        .iter()
        .enumerate()
        .map(|(i, n)| Collection {
            id: INBOX + i as i64,
            name: (*n).into(),
            position: i as u32,
        })
        .collect();
    let toast = |m: &Model| m.menu.toast_text().map(str::to_string);
    m.menu_click(Click::Collection(1));
    assert!(press(&mut m, &["k", "j"]).is_empty());
    let delete = Call::CollectionDelete { collection_id: 2 };
    assert_eq!(press(&mut m, &["d", "d"]), std::slice::from_ref(&delete));
    m.on_response(
        &delete,
        Err(RpcError::new(ErrorCode::NotFound, "no such collection")),
    );
    assert_eq!(toast(&m).as_deref(), Some("No such collection"));
    let work = HomeView::Collection(2);
    assert_eq!(
        (m.menu.side, m.menu.home_view),
        (Some(SideFocus::View(work)), work)
    );
    assert!(press(&mut m, &["u"]).is_empty(), "nothing to undo");
    m.on_response(
        &Call::CollectionMove {
            collection_id: 2,
            to: 0,
        },
        Err(RpcError::new(
            ErrorCode::InboxLocked,
            "the Inbox stays first",
        )),
    );
    assert_eq!(toast(&m).as_deref(), Some("The Inbox stays first"));
    let add = Call::CollectionAdd {
        name: "Reading".into(),
    };
    m.on_response(&add, Err(RpcError::new(ErrorCode::Internal, "disk full")));
    assert_eq!(toast(&m).as_deref(), Some("Disk full"));
    press(&mut m, &["escape"]);
    m.connected = false;
    assert!(press(&mut m, &["d", "d"]).is_empty());
    assert_eq!(m.menu.side, Some(SideFocus::View(work)));
    assert_eq!(toast(&m).as_deref(), Some("not connected"));
}

fn open_from_the_hub(m: &mut Model, project: ProjectId) {
    m.view = View::Menu;
    m.perform(Action::Open {
        project,
        node: None,
    });
}

fn loads_empty(m: &mut Model, project_id: ProjectId) {
    m.on_response(&Call::NodeList { project_id }, Ok(json!([])));
    let layout = clerse_protocol::CanvasLayout::default();
    m.on_response(&Call::CanvasGet { project_id }, Ok(json!(layout)));
}

#[test]
fn an_empty_canvas_opened_from_the_hub_takes_the_first_letters() {
    for already_loaded in [false, true] {
        let mut m = menu_model();
        m.projects.push(project(7, "empty"));
        if already_loaded {
            m.open_project(7);
            loads_empty(&mut m, 7);
        }
        open_from_the_hub(&mut m, 7);
        if !already_loaded {
            assert_eq!(m.mode, Mode::Normal);
            loads_empty(&mut m, 7);
        }
        assert_eq!((m.view, m.mode), (View::Canvas, Mode::Insert));
    }
}

#[test]
fn keys_pressed_before_an_empty_canvas_has_loaded_stay_in_force() {
    for (keys, mode) in [
        (&["i", "escape"][..], Mode::Normal),
        (&["escape"], Mode::Normal),
        (&["i"], Mode::Insert),
    ] {
        let mut m = menu_model();
        m.projects
            .extend([project(7, "empty"), project(8, "empty too")]);
        open_from_the_hub(&mut m, 7);
        press(&mut m, keys);
        loads_empty(&mut m, 7);
        assert_eq!((m.view, m.mode), (View::Canvas, mode), "{keys:?}");

        press(&mut m, &["escape"]);
        open_from_the_hub(&mut m, 8);
        loads_empty(&mut m, 8);
        assert_eq!(m.mode, Mode::Insert, "the next one, after {keys:?}");
    }
}

#[test]
fn menu_open_on_another_project_switches_and_selects_after_load() {
    let mut m = menu_model();
    let chats_of_b = |m: &Model| {
        let hub = crate::hub::live::scene(&m.menu_live(0), &m.menu);
        let table = hub.screen.unwrap().main.table;
        table.rows().find(|r| r.name == "b").unwrap().threads
    };
    assert_eq!(chats_of_b(&m), 1);
    let calls = m.perform(Action::Open {
        project: 2,
        node: Some(11),
    });
    assert_eq!(calls[0], Call::EventsSubscribe { project_id: 2 });
    assert_eq!(calls[1], Call::CanvasChats { project_id: 2 });
    assert_eq!(calls[2], Call::NodeList { project_id: 2 });
    assert_eq!((m.view, m.project), (View::Canvas, Some(2)));
    assert_eq!(m.menu_nodes[&1].len(), 4);
    assert_eq!(chats_of_b(&m), 0, "the canvas is still loading");
    let mut b = vec![
        node(10, None, Role::User),
        node(11, Some(10), Role::Assistant),
        node(12, Some(11), Role::User),
    ];
    for n in &mut b {
        n.project_id = 2;
    }
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(b)));
    assert_eq!(
        m.selected,
        Some(11),
        "the thread asked for, not the newest node"
    );
}

#[test]
fn menu_open_on_this_project_selects_and_shows_the_canvas() {
    let mut m = menu_model();
    assert!(
        m.perform(Action::Open {
            project: 1,
            node: Some(3),
        })
        .is_empty()
    );
    assert_eq!((m.view, m.selected), (View::Canvas, Some(3)));
}

#[test]
fn menu_sends_only_answers_and_the_two_settings() {
    let mut m = menu_model();
    let set = |key: &str, value: Value| Call::SettingsSet {
        scope: "global".into(),
        key: key.into(),
        value,
    };
    for call in [
        set("permission_timeout_secs", json!(95)),
        set("model", json!("haiku")),
    ] {
        assert_eq!(
            m.perform(Action::Send(Box::new(call.clone()))),
            vec![call.clone()]
        );
        m.on_response(&call, Ok(Value::Null));
    }
    assert_eq!(
        (m.timeout_secs, m.model_name.as_deref()),
        (Some(95), Some("haiku"))
    );
    assert!(
        m.perform(Action::Send(Box::new(set("claude_bin", json!("/x")))))
            .is_empty()
    );
    assert!(
        m.perform(Action::Send(Box::new(Call::SettingsSet {
            scope: "project:1".into(),
            key: "model".into(),
            value: json!("x"),
        })))
        .is_empty()
    );
    assert!(
        m.perform(Action::Send(Box::new(Call::TurnCancel { node_id: None })))
            .is_empty()
    );
    assert_eq!(m.menu.toast_text(), Some("Not sent: turn.cancel"));
}

#[test]
fn the_menu_loads_the_collection_list_and_keeps_it_current() {
    use clerse_protocol::{Collection, INBOX};
    let mut m = Model::new("/");
    assert!(
        !m.on_connected().contains(&Call::CollectionList {}),
        "the canvas does not show collections"
    );
    m.view = View::Menu;
    assert!(m.on_connected().contains(&Call::CollectionList {}));
    assert!(m.menu_refresh().contains(&Call::CollectionList {}));
    let inbox = Collection {
        id: INBOX,
        name: "Inbox".into(),
        position: 0,
    };
    let work = Collection {
        id: 2,
        name: "Work".into(),
        position: 1,
    };
    let calls = m.on_response(&Call::CollectionList {}, Ok(json!([inbox, work])));
    assert!(calls.is_empty());
    assert_eq!(m.collections, [inbox.clone(), work.clone()]);
    assert_eq!(m.menu_live(0).collections, m.collections);
    assert!(m.error_status.is_none());
    m.on_response(&Call::CollectionList {}, Ok(json!({"not": "a list"})));
    assert_eq!(m.collections, [inbox.clone(), work]);
    let unread = "Clerse could not read the daemon's answer";
    assert_eq!(m.error_status.as_deref(), Some(unread));
    assert_eq!(m.project, None);
    m.apply(Event::CollectionsUpdated {
        collections: vec![inbox.clone()],
    });
    assert_eq!(m.collections, [inbox]);
}

#[test]
fn the_hub_loads_the_always_allowed_tools_and_the_timeout_choice() {
    use clerse_protocol::AllowRule;
    let get = Call::SettingsGet {
        scope: "global".into(),
        key: "permission_on_timeout".into(),
    };
    let mut m = Model::new("/");
    assert!(!m.on_connected().contains(&Call::AllowRuleList {}));
    m.view = View::Menu;
    for calls in [m.on_connected(), m.menu_refresh()] {
        assert!(calls.contains(&Call::AllowRuleList {}) && calls.contains(&get));
    }
    let rule = AllowRule {
        driver: clerse_protocol::Driver::Claude,
        id: 4,
        project_id: 1,
        tool: "Bash".into(),
        kind: crate::fixtures::kind_of("Bash"),
        created_at: 1_700,
    };
    m.on_response(&Call::AllowRuleList {}, Ok(json!([rule])));
    m.on_response(&get, Ok(json!("stop")));
    let l = m.menu_live(0);
    assert_eq!(
        (&*l.allow_rules, l.on_timeout.as_deref()),
        (std::slice::from_ref(&rule), Some("stop"))
    );
    m.on_response(&Call::AllowRuleList {}, Ok(json!({"not": "a list"})));
    assert_eq!(m.allow_rules, [rule]);
    let unread = "Clerse could not read the daemon's answer";
    assert_eq!(m.error_status.as_deref(), Some(unread));
    m.apply(Event::AllowRulesUpdated { rules: vec![] });
    assert!(m.allow_rules.is_empty());
    let set = Call::SettingsSet {
        scope: "global".into(),
        key: "permission_on_timeout".into(),
        value: json!("continue"),
    };
    assert_eq!(
        m.perform(Action::Send(Box::new(set.clone()))),
        vec![set.clone()]
    );
    m.on_response(&set, Ok(Value::Null));
    assert_eq!(m.menu_live(0).on_timeout.as_deref(), Some("continue"));
}

#[test]
fn the_hub_loads_whether_questions_wait() {
    let (scope, key) = (String::from("global"), String::from("questions_wait"));
    let get = Call::SettingsGet {
        scope: scope.clone(),
        key: key.clone(),
    };
    let mut m = Model::new("/");
    m.view = View::Menu;
    assert!(m.on_connected().contains(&get) && m.menu_refresh().contains(&get));
    m.on_response(&get, Ok(json!(false)));
    assert_eq!(m.menu_live(0).questions_wait, Some(false));
    let value = json!(true);
    let set = Call::SettingsSet { scope, key, value };
    assert_eq!(
        m.perform(Action::Send(Box::new(set.clone()))),
        vec![set.clone()]
    );
    m.on_response(&set, Ok(Value::Null));
    assert_eq!(m.menu_live(0).questions_wait, Some(true));
}

#[test]
fn allow_rule_undo_redo_not_found_is_a_quiet_no_op() {
    use clerse_protocol::{AllowRule, ErrorCode, RpcError};
    let mut m = menu_model();
    m.allow_rules = vec![AllowRule {
        driver: clerse_protocol::Driver::Claude,
        id: 6,
        project_id: 1,
        tool: "Bash".into(),
        kind: crate::fixtures::kind_of("Bash"),
        created_at: 1_700,
    }];
    let del = Call::AllowRuleDelete { rule_id: 6 };
    let restore = Call::AllowRuleRestore { rule_id: 6 };
    let sent = m.perform(Action::Do {
        label: "Bash in a".into(),
        undo: vec![restore.clone()],
        redo: vec![del.clone()],
    });
    assert_eq!(sent, vec![del.clone()]);
    m.on_response(&del, Ok(Value::Null));

    assert_eq!(m.perform(Action::Undo), vec![restore.clone()]);
    m.on_response(&restore, Ok(Value::Null));
    assert_eq!(m.perform(Action::Redo), vec![del.clone()]);
    m.on_response(
        &del,
        Err(RpcError::new(
            ErrorCode::NotFound,
            "no always-allowed tool 6",
        )),
    );
    assert_eq!(m.error_status, None);
    assert_eq!(m.menu.toast_text(), Some("Redid: Bash in a"));
    assert!(m.undo().is_empty(), "stale rule entry is forgotten");

    m.perform(Action::Do {
        label: "Bash in a".into(),
        undo: vec![restore.clone()],
        redo: vec![del.clone()],
    });
    m.on_response(&del, Ok(Value::Null));
    assert_eq!(m.perform(Action::Undo), vec![restore.clone()]);
    m.on_response(
        &restore,
        Err(RpcError::new(
            ErrorCode::NotFound,
            "no always-allowed tool 6",
        )),
    );
    assert_eq!(m.error_status, None);
    assert_eq!(m.menu.toast_text(), Some("Undid: Bash in a"));
    assert!(m.redo().is_empty(), "the gone rule's entry is dropped");

    m.on_response(&del, Err(RpcError::new(ErrorCode::Internal, "db locked")));
    assert_eq!(m.menu.toast_text(), Some("Db locked"));
    assert!(m.error_status.is_some());
}

#[test]
fn the_hub_loads_every_accounts_usage_and_an_update_changes_only_its_own() {
    use clerse_protocol::{AccountUsage, UsageWindow};
    let get = Call::UsageLimits {};
    let mut m = Model::new("/");
    assert!(!m.on_connected().contains(&get));
    m.view = View::Menu;
    for calls in [m.on_connected(), m.menu_refresh()] {
        assert!(calls.contains(&get));
    }
    let report = |account_id, received_at| AccountUsage {
        account_id,
        windows: vec![UsageWindow {
            id: "five_hour".into(),
            label: "Current session".into(),
            group: None,
            used: 0.34,
            resets_at: Some(1_800_000_000_000),
        }],
        received_at,
        refresh_failed: false,
    };
    m.on_response(&get, Ok(json!([report(1, 10)])));
    assert_eq!(*m.menu_live(0).usage, [report(1, 10)]);
    for at in [20, 30] {
        m.apply(Event::UsageUpdated {
            usage: report(2, at),
        });
        assert_eq!(*m.menu_live(0).usage, [report(1, 10), report(2, at)]);
    }
    let again = Call::UsageRefresh { account_id: None };
    m.on_response(&again, Ok(json!([report(1, 40), report(2, 20)])));
    assert_eq!(*m.menu_live(0).usage, [report(1, 40), report(2, 30)]);
    let no = RpcError::new(ErrorCode::Internal, "no");
    m.on_response(&again, Err(no));
    assert_eq!(*m.menu_live(0).usage, [report(1, 40), report(2, 30)]);
    assert!(m.error_status.is_none(), "nothing the user has to know");
    for nothing in [json!([]), Value::Null] {
        m.on_response(&get, Ok(nothing));
        assert!(m.menu_live(0).usage.is_empty());
    }
}

#[test]
fn an_accounts_calls_go_out_and_a_refusal_goes_to_its_form() {
    use crate::hub::live::Click;
    let mut m = Model::new("/");
    m.connected = true;
    m.view = View::Menu;
    m.accounts = vec![crate::fixtures::account(1, "Claude Code")];
    crate::hub::live::open_settings(&mut m.menu, Some(crate::hub::model::Section::Usage));
    m.menu_click(Click::AccountName(1));
    let sent = press(&mut m, &["!", "enter"]);
    assert!(matches!(
        &sent[..],
        [Call::AccountUpdate { account_id: 1, .. }]
    ));

    m.menu_click(Click::AddAccount);
    let sent = press(&mut m, &["B", "enter", "/", "b", "enter"]);
    let [add @ Call::AccountAdd { .. }] = &sent[..] else {
        panic!("{sent:?}");
    };
    let no = || Err(RpcError::new(ErrorCode::AlreadyExists, "taken"));
    m.on_response(add, no());
    assert!(m.menu.sheet.adding.is_some());
    assert_eq!(m.menu.toast_text(), None);
    assert_eq!(press(&mut m, &["enter"]), sent);
    m.on_send_failed(add);
    assert_eq!(press(&mut m, &["enter"]), sent);
    m.on_response(add, Ok(Value::Null));
    assert!(m.menu.sheet.adding.is_none());
    assert_eq!(m.accounts.len(), 1);
    m.on_response(add, no());
    assert_eq!(m.menu.toast_text(), Some("Taken"));
}

#[test]
fn a_refused_name_of_an_account_stays_in_its_field() {
    use crate::hub::live::{Click, Editing};
    let mut m = Model::new("/");
    m.connected = true;
    m.view = View::Menu;
    m.accounts = vec![crate::fixtures::account(1, "Claude Code")];
    crate::hub::live::open_settings(&mut m.menu, Some(crate::hub::model::Section::Usage));
    m.menu_click(Click::AccountName(1));
    let sent = press(&mut m, &["!", "enter"]);
    let no = || Err(RpcError::new(ErrorCode::BadRequest, "too long"));
    m.on_response(&sent[0], no());
    assert_eq!(m.menu.toast_text(), Some("Too long"));
    assert_eq!(m.menu.editing, Editing::Account(1));
    assert_eq!(m.menu.text, "Claude Code!");
    assert_eq!(press(&mut m, &["enter"]), sent);
    m.on_send_failed(&sent[0]);
    assert_eq!(m.menu.text, "Claude Code!");

    press(&mut m, &["escape"]);
    m.menu_click(Click::AddAccount);
    m.on_response(&sent[0], no());
    assert!(matches!(m.menu.editing, Editing::NewAccount(_)));
}

#[test]
fn the_hub_loads_cost_report_with_local_tz_offset() {
    use clerse_protocol::{CostDay, CostReport};
    let mut m = Model::new("/");
    m.view = View::Menu;
    let zone = jiff::tz::TimeZone::get("Asia/Tokyo").unwrap();
    m.tz = crate::hub::live::when::Tz(zone);
    let calls = m.on_connected();
    let of = (calls.iter().map(|c| serde_json::to_value(c).unwrap()))
        .find(|c| c["method"] == "usage.cost");
    let asked = json!({"days": 30, "tz": "Asia/Tokyo", "tz_offset_min": 540});
    assert_eq!(of.unwrap()["params"], asked);

    let mut m = Model::new("/");
    m.tz = crate::hub::live::when::Tz(jiff::tz::TimeZone::fixed(jiff::tz::Offset::constant(-5)));
    let call = Call::UsageCost {
        days: 30,
        tz: None,
        tz_offset_min: -300,
    };
    assert!(!m.on_connected().contains(&call));
    m.view = View::Menu;
    for calls in [m.on_connected(), m.menu_refresh()] {
        assert!(calls.contains(&call));
    }
    let report = CostReport {
        turns_without_cost: 0,
        total_usd: 42.5,
        days: vec![CostDay {
            day: "2026-12-08".into(),
            usd: 42.5,
        }],
        ..Default::default()
    };
    m.on_response(&call, Ok(json!(report)));
    assert_eq!(m.menu_live(0).cost_report.as_deref(), Some(&report));
}

#[test]
fn the_menu_sends_project_and_owner_chat_updates_and_keeps_archived_ones() {
    use clerse_protocol::{Author, ItemState};
    let mut m = menu_model();
    let up = Call::ProjectUpdate {
        project_id: 1,
        collection_id: Some(2),
        state: None,
        rules_go: None,
    };
    assert_eq!(m.perform(Action::Send(Box::new(up.clone()))), vec![up]);
    let chat = |by| Call::ChatUpdate {
        node_id: 1,
        title: None,
        tab_named: None,
        description: None,
        by,
        collection: Some("Work".into()),
        state: None,
    };
    assert_eq!(
        m.perform(Action::Send(Box::new(chat(Author::Owner)))),
        vec![chat(Author::Owner)]
    );
    assert!(
        m.perform(Action::Send(Box::new(chat(Author::Agent))))
            .is_empty()
    );
    let n = m.projects.len();
    let mut p = m.projects[0].clone();
    let id = p.id;
    p.state = ItemState::Archived;
    m.apply(Event::ProjectUpdated { project: p.clone() });
    assert_eq!(m.projects.len(), n);
    let state = |m: &Model| m.projects.iter().find(|x| x.id == id).unwrap().state;
    assert_eq!(state(&m), ItemState::Archived);
    assert_eq!(m.menu_live(0).projects.len(), n);
    p.state = ItemState::Active;
    m.apply(Event::ProjectUpdated { project: p });
    assert_eq!(state(&m), ItemState::Active);
    let mut gone = m.projects[0].clone();
    gone.state = ItemState::Archived;
    m.on_response(&Call::ProjectList {}, Ok(json!([gone])));
    assert_eq!(m.projects.len(), 1);
    assert_eq!(m.projects[0].state, ItemState::Archived);
}

#[test]
fn a_waiting_allow_click_sends_what_y_sends_after_the_same_hold() {
    let run = |by_click: bool| {
        let mut m = menu_model();
        m.apply(Event::ControlRequest(permission(
            "r1",
            "Bash",
            json!({"command": "ls"}),
        )));
        m.menu.layer = Layer::Waiting;
        m.menu.request = Some("r1".into());
        let now = if by_click {
            m.menu_click(crate::hub::live::Click::Key(
                crate::hub::live::KeyBtn::Allow,
            ))
        } else {
            press(&mut m, &["y"])
        };
        assert!(now.is_empty(), "held, not sent at once");
        let held = m.menu.held.clone();
        let sent: Vec<Vec<Call>> = (0..crate::hub::live::HOLD_TICKS)
            .map(|_| crate::hub::live::due(&mut m.menu, &m.permissions, 0))
            .collect();
        (held, sent)
    };
    let (click, key) = (run(true), run(false));
    assert_eq!(click.0.len(), 1);
    assert_eq!(click, key);
    assert_eq!(
        click.1.concat(),
        vec![Call::PermissionRespond {
            request_id: "r1".into(),
            decision: Decision::Allow,
            updated_input: None,
            message: None,
        }]
    );
}

#[test]
fn waiting_c_leaves_text_for_the_clipboard_and_a_timeout_is_said() {
    let mut m = menu_model();
    m.apply(Event::ControlRequest(permission(
        "r1",
        "Bash",
        json!({"command": "cargo test"}),
    )));
    assert_eq!(m.clipboard, None);
    m.menu.layer = Layer::Waiting;
    assert!(press(&mut m, &["c"]).is_empty());
    assert_eq!(m.clipboard.as_deref(), Some("cargo test"));
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        node_id: None,
        agent_id: None,
        allowed: false,
        reason: "timed out".into(),
        outcome: Some(clerse_protocol::PermissionOutcome::TimedOut),
        resolved_at: None,
        message: None,
        tool_use_id: None,
    });
    assert_eq!(
        m.menu.toast_text(),
        Some("Timed out, denied: Bash cargo test")
    );
}

#[test]
fn waiting_y_in_the_menu_answers_and_tab_goes_back() {
    let mut m = menu_model();
    m.apply(Event::ControlRequest(permission(
        "r1",
        "Bash",
        json!({"command": "ls"}),
    )));
    assert!(press(&mut m, &["y"]).is_empty());
    m.menu.layer = Layer::Waiting;
    m.menu.request = Some("r1".into());
    assert!(press(&mut m, &["y"]).is_empty());
    let sent: Vec<Call> = (0..crate::hub::live::HOLD_TICKS)
        .flat_map(|_| crate::hub::live::due(&mut m.menu, &m.permissions, 0))
        .collect();
    assert_eq!(
        sent,
        vec![Call::PermissionRespond {
            request_id: "r1".into(),
            decision: Decision::Allow,
            updated_input: None,
            message: None,
        }]
    );
    assert_eq!(m.view, View::Menu);
    m.apply(Event::ControlRequest(permission("r2", "Bash", json!({}))));
    m.menu.request = Some("r2".into());
    press(&mut m, &["N", "c", "r"]);
    assert_eq!((m.view, m.menu.text.as_str()), (View::Menu, "cr"));
    press(&mut m, &["escape", "tab"]);
    assert_eq!(m.view, View::Canvas);
    m.menu.editing = Editing::Filter;
    press(&mut m, &["tab"]);
    assert_eq!((m.view, m.menu.editing), (View::Menu, Editing::None));
}

#[test]
fn a_reconnect_while_the_menu_is_open_subscribes_again() {
    let mut m = menu_model();
    m.menu_refresh();
    m.on_disconnected("gone");
    let mut calls = m.on_connected();
    calls.extend(m.on_response(
        &Call::ProjectList {},
        Ok(json!([project(1, "a"), project(2, "b")])),
    ));
    assert!(
        calls.contains(&Call::EventsSubscribe { project_id: 1 }),
        "{calls:?}"
    );
    assert_eq!(m.view, View::Menu);
}

#[test]
fn a_menu_open_brings_the_new_projects_card_on_screen() {
    let mut m = menu_model();
    let mut req = permission("r2", "Bash", json!({}));
    req.project_id = 2;
    req.node_id = 11;
    m.apply(Event::ControlRequest(req));
    m.perform(Action::Open {
        project: 2,
        node: Some(10),
    });
    assert_ne!(m.mode, Mode::Modal);
    let mut b = vec![
        node(10, None, Role::User),
        node(11, Some(10), Role::Assistant),
    ];
    for n in &mut b {
        n.project_id = 2;
    }
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(b)));
    assert_eq!(m.mode, Mode::Modal);
    assert_eq!(
        m.selected,
        Some(11),
        "the card's node, so y answers what is shown"
    );
}

#[test]
fn sends_carry_the_composers_choices_and_forks_inherit_the_nearest() {
    use clerse_protocol::TurnOptions;
    let mut m = model();
    m.upsert(node(5, Some(3), Role::Assistant));
    m.select(Some(2));
    m.turn_options = TurnOptions {
        account_id: None,
        model: Some("opus".into()),
        effort: Some("high".into()),
    };
    let want = m.turn_options.clone();
    match m.submit("hi").as_slice() {
        [Call::TurnSend { options, .. }] => assert_eq!(options, &want),
        other => panic!("{other:?}"),
    }
    match m.submit_to(2, "held").as_slice() {
        [Call::TurnSend { options, .. }] => assert_eq!(options, &want),
        other => panic!("{other:?}"),
    }
    let mut m = model();
    for n in &mut m.nodes {
        if n.id == 1 {
            n.content.model = Some("opus".into());
            n.content.effort = Some("high".into());
        }
        if n.id == 4 {
            n.content.model = Some("haiku".into());
        }
    }
    let haiku = TurnOptions {
        model: Some("haiku".into()),
        ..TurnOptions::default()
    };
    assert_eq!(m.inherited_options(4), haiku, "it was sent without a level");
    let mut draft = node(5, Some(4), Role::User);
    draft.status = NodeStatus::Draft;
    m.upsert(draft);
    assert_eq!(m.inherited_options(5), haiku);
    assert_eq!(m.inherited_options(3).model.as_deref(), Some("opus"));
    assert_eq!(m.inherited_options(999), TurnOptions::default());
}

#[test]
fn a_branch_keeps_its_chats_account_and_takes_no_model_of_another() {
    let mut m = model();
    assert_eq!(
        m.inherited_options(4),
        TurnOptions::default(),
        "a chat nobody chose for names nothing"
    );
    for n in &mut m.nodes {
        if n.id == 1 {
            n.content.model = Some("opus".into());
        }
        if n.id == 4 {
            n.account_id = 2;
            n.content.effort = Some("low".into());
        }
    }
    let want = TurnOptions {
        account_id: Some(2),
        model: None,
        effort: Some("low".into()),
    };
    assert_eq!(m.inherited_options(4), want);
    assert_eq!(m.inherited_options(3).model.as_deref(), Some("opus"));
}

#[test]
fn a_refused_edit_stays_an_edit() {
    let mut m = model();
    armed_edit(&mut m, 1, "edited");
    let calls = m.submit("edited");
    let [call @ Call::TurnResend { .. }] = calls.as_slice() else {
        panic!("{calls:?}")
    };
    m.on_response(
        call,
        Err(RpcError::new(ErrorCode::Busy, "a turn is already running")),
    );
    assert_eq!(m.prompt.text, "edited", "the text is back");
    assert_eq!(
        (m.resend, m.mode),
        (Some(1), Mode::Insert),
        "and so is the edit"
    );
    assert_eq!(
        m.submit("edited"),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: Some("edited".into()),
            options: Default::default(),
        }]
    );
}

#[test]
fn an_armed_edit_does_not_follow_a_click_to_another_thread() {
    let mut m = model();
    armed_edit(&mut m, 3, "edited");
    m.select(Some(2));
    assert_eq!(m.resend, Some(3));
    m.select(Some(4));
    assert_eq!(m.resend, None);
    assert_eq!(m.mode, Mode::Insert);
}

#[test]
fn ctrl_n_in_the_hub_leaves_for_the_add_by_path_field() {
    let mut m = menu_model();
    assert!(press(&mut m, &["ctrl-n"]).is_empty());
    assert_eq!(m.view, View::Canvas);
    assert_eq!(m.mode, Mode::AddProject);
    assert_eq!(m.path_input.text, "/home/me");
}

#[test]
fn the_menu_carries_the_daemon_paths_resolved_at_start() {
    let mut m = Model::new("/w");
    m.daemon_paths = (
        "/run/user/1/clerse.sock".into(),
        "~/.local/share/clerse".into(),
    );
    let l = m.menu_live(0);
    assert_eq!(
        (&*l.socket, &*l.data_dir),
        ("/run/user/1/clerse.sock", "~/.local/share/clerse")
    );
}

fn filed_model() -> Model {
    let mut m = menu_model();
    m.collections = ["Inbox", "Work", "Other"]
        .iter()
        .enumerate()
        .map(|(i, n)| clerse_protocol::Collection {
            id: i as i64 + 1,
            name: (*n).into(),
            position: i as u32,
        })
        .collect();
    m
}

#[test]
fn a_refused_move_is_the_error_toast_and_gives_the_cut_and_marks_back() {
    use crate::hub::live::Click;
    use clerse_protocol::{ErrorCode, RpcError};
    let mut m = filed_model();
    press(&mut m, &["space", "x", "space"]);
    let (cut, marked) = (m.menu.cut.clone(), m.menu.marked.clone());
    assert_eq!((cut.len(), marked.len()), (1, 1));
    m.menu_click(Click::Collection(1));
    m.menu_click(Click::List);
    let sent = press(&mut m, &["p"]);
    let [call @ Call::ProjectUpdateMany { .. }] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(m.menu.toast_text(), Some("Moved 1 canvas to Work"));
    assert!(m.menu.cut.is_empty());
    m.on_response(call, Err(RpcError::new(ErrorCode::Internal, "disk full")));
    assert_eq!(m.menu.toast_text(), Some("Disk full"));
    assert_eq!((&m.menu.cut, &m.menu.marked), (&cut, &marked));
    assert!(press(&mut m, &["u"]).is_empty(), "nothing to undo");

    press(&mut m, &["p"]);
    m.on_response(call, Ok(json!([])));
    m.on_response(call, Err(RpcError::new(ErrorCode::Internal, "late")));
    assert!(m.menu.cut.is_empty());
}

#[test]
fn undoing_a_move_sends_canvases_whose_old_collection_is_gone_to_the_inbox() {
    use crate::hub::live::Click;
    use clerse_protocol::{INBOX, ProjectPatch};
    let mut m = filed_model();
    m.projects[0].collection_id = 3;
    press(&mut m, &["space", "space", "x"]);
    m.menu_click(Click::Collection(1));
    m.menu_click(Click::List);
    let sent = press(&mut m, &["p"]);
    assert_eq!(sent.len(), 1, "{sent:?}");
    m.collections.retain(|c| c.id != 3);
    let undo = press(&mut m, &["u"]);
    let patch = |project_id, collection_id| ProjectPatch {
        project_id,
        collection_id: Some(collection_id),
        state: None,
    };
    assert_eq!(
        undo,
        [Call::ProjectUpdateMany {
            updates: vec![patch(1, INBOX), patch(2, INBOX)]
        }]
    );
}

#[test]
fn the_hubs_new_adds_in_the_viewed_collection_and_opens_an_existing_canvas_later() {
    use crate::hub::live::{Click, HomeView};
    use clerse_protocol::{ErrorCode, ItemState, RpcError};
    let mut m = filed_model();
    m.menu_click(Click::Collection(1));
    let sent = m.add_folder("/home/me/new".into());
    let add = Call::ProjectAdd {
        path: "/home/me/new".into(),
        collection_id: Some(2),
    };
    assert_eq!(sent, std::slice::from_ref(&add));
    let mut fresh = project(5, "new");
    fresh.collection_id = 2;
    assert!(m.on_response(&add, Ok(json!(fresh))).is_empty());
    assert_eq!((m.view, m.menu.ws), (View::Menu, Some(5)));
    assert!(m.projects.iter().any(|p| p.id == 5));

    let mut b = project(2, "b");
    b.state = ItemState::Archived;
    m.apply(Event::ProjectUpdated { project: b.clone() });
    let add = m.add_folder("/home/me/b".into()).remove(0);
    b.state = ItemState::Active;
    m.apply(Event::ProjectUpdated { project: b.clone() });
    m.on_response(&add, Ok(json!(b)));
    assert_eq!(m.menu.home_view, HomeView::Recent);
    assert_eq!(
        m.menu.toast_text(),
        Some("Already a canvas in Inbox, restored from Archive, opening it")
    );
    let serial = crate::hub::live::open_timer(&mut m.menu).unwrap();
    m.menu_open_due(serial);
    assert_eq!((m.view, m.project), (View::Canvas, Some(2)));

    press(&mut m, &["tab"]);
    let add = m.add_folder("/home/me/a".into()).remove(0);
    m.on_response(&add, Ok(json!(project(1, "a"))));
    let serial = crate::hub::live::open_timer(&mut m.menu).unwrap();
    press(&mut m, &["tab"]);
    let at = (m.view, m.project);
    assert!(m.menu_open_due(serial).is_empty());
    assert_eq!((m.view, m.project), at);

    press(&mut m, &["tab"]);
    let add = m.add_folder("/gone".into()).remove(0);
    m.on_response(
        &add,
        Err(RpcError::new(ErrorCode::BadRequest, "no such dir")),
    );
    assert_eq!(m.menu.toast_text(), Some("No such dir"));
    assert_eq!((m.view, m.mode), (View::Menu, Mode::Normal));

    press(&mut m, &["tab"]);
    let add = m.add_folder("/home/me/c".into()).remove(0);
    assert_eq!(
        add,
        Call::ProjectAdd {
            path: "/home/me/c".into(),
            collection_id: None
        }
    );
    m.on_response(&add, Ok(json!(project(6, "c"))));
    assert_eq!((m.view, m.project), (View::Canvas, Some(6)));
}

#[test]
fn each_hub_add_in_flight_is_answered_on_the_hub() {
    use clerse_protocol::{ErrorCode, RpcError};
    let mut m = filed_model();
    let first = m.add_folder("/home/me/x".into()).remove(0);
    let second = m.add_folder("/home/me/y".into()).remove(0);
    assert_eq!(m.menu.adding.len(), 2);
    m.on_response(&first, Ok(json!(project(7, "x"))));
    m.on_response(
        &second,
        Err(RpcError::new(ErrorCode::BadRequest, "no such dir")),
    );
    assert_eq!(
        (m.view, m.mode, m.menu.ws),
        (View::Menu, Mode::Normal, Some(7))
    );
    assert!(m.menu.adding.is_empty());

    let lost = m.add_folder("/home/me/z".into()).remove(0);
    m.on_send_failed(&lost);
    assert!(m.menu.adding.is_empty());
    m.add_folder("/home/me/z".into());
    m.on_disconnected("gone");
    assert!(m.menu.adding.is_empty());
}

#[test]
fn leaving_the_hub_drops_an_open_dropdown() {
    let mut m = filed_model();
    m.menu.layer = Layer::Settings;
    m.menu.sheet.when = Some(0);
    m.leave_menu(View::Canvas);
    assert_eq!(m.menu.sheet.when, None);
}

#[test]
fn ctrl_o_waits_for_the_hubs_sheet_and_fields_to_close() {
    use crate::hub::live::{Editing, Layer};
    let mut m = filed_model();
    assert!(m.can_pick_folder());
    m.menu.layer = Layer::Settings;
    assert!(!m.can_pick_folder());
    m.menu.layer = Layer::None;
    m.menu.editing = Editing::Why;
    assert!(!m.can_pick_folder());
    m.menu.editing = Editing::None;
    press(&mut m, &["?"]);
    assert!(m.menu.keys);
    assert!(!m.can_pick_folder());
    press(&mut m, &["?"]);
    assert!(m.can_pick_folder());
    press(&mut m, &["tab"]);
    assert_eq!(m.view, View::Canvas);
    m.menu.editing = Editing::Why;
    assert!(
        m.can_pick_folder(),
        "the canvas: the Hub's state does not count"
    );
}

#[test]
fn the_hubs_undo_and_redo_toast_verbatim_and_a_refused_step_leaves_the_stack() {
    use crate::hub::live::Click;
    use clerse_protocol::{ErrorCode, RpcError};
    let mut m = filed_model();
    let toast = |m: &Model| m.menu.toast_text().map(str::to_string);
    assert!(press(&mut m, &["u"]).is_empty());
    assert_eq!(toast(&m).as_deref(), Some("Nothing to undo"));
    assert!(press(&mut m, &["ctrl-r"]).is_empty());
    assert_eq!(toast(&m).as_deref(), Some("Nothing to redo"));

    press(&mut m, &["space", "x"]);
    m.menu_click(Click::Collection(1));
    m.menu_click(Click::List);
    let moved = press(&mut m, &["p"]);
    m.on_response(&moved[0], Ok(json!([])));
    let back = press(&mut m, &["u"]);
    assert_eq!(toast(&m).as_deref(), Some("Undid: move 1 canvas to Work"));
    assert!(matches!(&back[..], [Call::ProjectUpdateMany { .. }]) && back != moved);
    m.on_response(&back[0], Ok(json!([])));
    assert_eq!(press(&mut m, &["ctrl-r"]), moved);
    assert_eq!(toast(&m).as_deref(), Some("Redid: move 1 canvas to Work"));
    m.on_response(&moved[0], Ok(json!([])));

    m.menu_click(Click::Nav(0));
    m.menu_click(Click::List);
    let archived = press(&mut m, &["d", "d"]);
    let [Call::ProjectUpdateMany { .. }] = &archived[..] else {
        panic!("{archived:?}");
    };
    m.on_response(&archived[0], Ok(json!([])));
    let back = press(&mut m, &["u"]);
    assert_eq!(toast(&m).as_deref(), Some("Undid: archive 1 canvas"));
    m.on_response(&back[0], Ok(json!([])));
    assert_eq!(press(&mut m, &["ctrl-r"]), archived);
    assert_eq!(toast(&m).as_deref(), Some("Redid: archive 1 canvas"));
    m.on_response(&archived[0], Ok(json!([])));
    let back = press(&mut m, &["u"]);
    assert_eq!(toast(&m).as_deref(), Some("Undid: archive 1 canvas"));
    m.on_response(
        &back[0],
        Err(RpcError::new(ErrorCode::Internal, "disk full")),
    );
    assert_eq!(toast(&m).as_deref(), Some("Disk full"));
    assert!(
        press(&mut m, &["ctrl-r"]).is_empty(),
        "the refused step is dropped"
    );
    assert_eq!(press(&mut m, &["u"]).len(), 1);
    assert_eq!(toast(&m).as_deref(), Some("Undid: move 1 canvas to Work"));

    let again = press(&mut m, &["ctrl-r"]);
    let said = m.error_status.clone();
    m.on_response(
        &again[0],
        Err(RpcError::new(ErrorCode::NotFound, "no canvas 1")),
    );
    assert_eq!(
        (toast(&m).as_deref(), m.error_status.as_deref()),
        (Some("Redid: move 1 canvas to Work"), said.as_deref())
    );
    assert!(press(&mut m, &["u"]).is_empty());
    assert_eq!(toast(&m).as_deref(), Some("Nothing to undo"));
}

#[test]
fn a_step_that_gets_no_answer_leaves_the_stack_and_matches_no_later_answer() {
    use clerse_protocol::{ErrorCode, RpcError};
    let mut m = filed_model();
    let toast = |m: &Model| m.menu.toast_text().map(str::to_string);
    let move_up = |m: &mut Model| {
        let to = |to| Call::CollectionMove {
            collection_id: 3,
            to,
        };
        let moved = m.perform(Action::Do {
            label: "move collection Other".into(),
            undo: vec![to(2)],
            redo: vec![to(1)],
        });
        m.on_response(&moved[0], Ok(json!(null)));
    };
    move_up(&mut m);
    let back = press(&mut m, &["u"]);
    assert_eq!(back.len(), 1);
    let t = m.batch_tokens(&back);
    m.on_unwritten(&back[0], t[0]);
    assert!(
        press(&mut m, &["ctrl-r"]).is_empty(),
        "the lost step is dropped"
    );
    assert_eq!(toast(&m).as_deref(), Some("Nothing to redo"));
    m.on_response(
        &back[0],
        Err(RpcError::new(ErrorCode::NotFound, "no canvas 1")),
    );
    assert_eq!(toast(&m).as_deref(), Some("No canvas 1"));

    move_up(&mut m);
    let back = press(&mut m, &["u"]);
    m.on_disconnected("gone");
    m.on_connected();
    assert!(
        press(&mut m, &["ctrl-r"]).is_empty(),
        "the lost step is dropped"
    );
    m.on_response(
        &back[0],
        Err(RpcError::new(ErrorCode::NotFound, "no canvas 1")),
    );
    assert_eq!(toast(&m).as_deref(), Some("No canvas 1"));
}

#[test]
fn what_the_hub_does_not_undo_leaves_its_stack_alone() {
    use crate::hub::live::Click;
    use crate::undo::Surface;
    use clerse_protocol::ItemState;
    let mut m = filed_model();
    m.menu_click(Click::AddCollection);
    let add = press(&mut m, &["R", "enter"]);
    assert!(matches!(&add[..], [Call::CollectionAdd { .. }]));
    m.on_response(&add[0], Ok(json!({"id": 4, "name": "R", "position": 3})));
    m.menu_click(Click::List);
    press(&mut m, &["space", "v", "j", "v", "x", "/", "a", "escape"]);
    let mut b = project(2, "b");
    b.state = ItemState::Archived;
    m.apply(Event::ProjectUpdated { project: b.clone() });
    let new = m.add_folder("/home/me/new".into());
    assert_eq!(new.len(), 1);
    let fresh = project(9, "new");
    m.on_response(&new[0], Ok(serde_json::to_value(&fresh).unwrap()));
    let again = m.add_folder("/home/me/b".into());
    assert_eq!(again.len(), 1);
    b.state = ItemState::Active;
    m.on_response(&again[0], Ok(serde_json::to_value(&b).unwrap()));
    assert!(!m.undo.can_undo(Surface::Hub) && !m.undo.can_redo(Surface::Hub));
}

#[test]
fn a_project_added_elsewhere_appears_in_the_open_hub() {
    let mut m = menu_model();
    let listed = |m: &Model| {
        let home = crate::hub::live::scene(&m.menu_live(0), &m.menu);
        format!("{:?}", home.screen.unwrap()).contains("elsewhere")
    };
    assert!(!listed(&m));
    m.apply(Event::ProjectUpdated {
        project: project(3, "elsewhere"),
    });
    assert!(listed(&m));
}

#[test]
fn the_hub_reads_each_workspaces_agents_from_its_replies() {
    let mut m = menu_model();
    let agents = |m: &Model, p: ProjectId| m.menu_live(0).agents.get(&p).cloned();
    assert_eq!(agents(&m, 2), Some(vec![]));
    let mut other = crate::fixtures::account(2, "Another CLI");
    other.driver = Driver::Unknown;
    let accounts = vec![crate::fixtures::account(1, "Claude Code"), other];
    m.on_response(&Call::AccountList {}, Ok(json!(accounts)));
    assert_eq!(agents(&m, 1), Some(vec![Driver::Claude]));
    assert_eq!(agents(&m, 2), Some(vec![Driver::Claude]));
    let by_other = |id, project_id| Node {
        project_id,
        account_id: 2,
        created_at: 10,
        ..node(id, None, Role::Assistant)
    };
    m.on_response(
        &Call::NodeList { project_id: 2 },
        Ok(json!([by_other(12, 2)])),
    );
    assert_eq!(agents(&m, 2), Some(vec![Driver::Unknown]));
    m.apply(Event::NodeCreated {
        node: by_other(20, 1),
    });
    m.menu_refresh();
    assert_eq!(agents(&m, 1), Some(vec![Driver::Unknown, Driver::Claude]));
}

#[test]
fn ctrl_n_in_the_hub_opens_the_path_field_over_a_card() {
    let mut m = menu_model();
    m.push_permission(permission("r1", "Bash", json!({"command": "ls"})));
    assert_eq!(m.mode, Mode::Modal);
    press(&mut m, &["ctrl-n"]);
    assert_eq!((m.view, m.mode), (View::Canvas, Mode::AddProject));
    assert_eq!(m.path_input.text, "/home/me");
    press(&mut m, &["escape"]);
    assert_eq!(m.mode, Mode::Modal, "the card has the keys");
}

#[test]
fn an_answer_held_when_the_daemon_goes_away_is_said() {
    use crate::hub::live::Click;
    let mut m = menu_model();
    m.push_permission(permission("r1", "Bash", json!({"command": "ls"})));
    m.menu_click(Click::Waiting);
    assert_eq!(press(&mut m, &["y"]), []);
    assert_eq!(m.menu.held.len(), 1);
    m.on_disconnected("gone");
    assert!(m.menu.held.is_empty());
    let said = "connection lost \u{2014} not sent: your answer to Bash ls";
    assert_eq!(m.menu.toast_text(), Some(said));
}

#[test]
fn a_rule_that_arrives_does_not_move_the_cursor() {
    use crate::hub::{live::Click, model::Section};
    let rule = |id| json!({"id": id, "project_id": 1, "tool": "Bash", "kind": "command", "created_at": id});
    let mut m = menu_model();
    m.on_response(&Call::AllowRuleList {}, Ok(json!([rule(2), rule(1)])));
    m.menu_click(Click::Settings);
    m.menu_click(Click::Section(Section::Permissions));
    press(&mut m, &["l", "j", "j", "j", "d"]);
    let rules = serde_json::from_value(json!([rule(3), rule(2), rule(1)])).unwrap();
    m.apply(Event::AllowRulesUpdated { rules });
    let removed = press(&mut m, &["d", "d"]);
    assert_eq!(removed, [Call::AllowRuleDelete { rule_id: 1 }]);
}

fn blank(id: i64, name: &str, collection_id: i64) -> Project {
    let mut p = project(id, name);
    p.path = format!("/home/me/.clerse/{name}");
    p.home = Some(p.path.clone());
    p.collection_id = collection_id;
    p
}

fn create(name: Option<&str>, collection_id: Option<i64>) -> Call {
    Call::ProjectCreate {
        name: name.map(str::to_string),
        collection_id,
    }
}

fn type_new(m: &mut Model, name: &[&str]) -> Vec<Call> {
    assert!(m.menu_click(crate::hub::live::Click::New).is_empty());
    press(m, name);
    press(m, &["enter"])
}

#[test]
fn a_new_project_without_a_name_leaves_it_to_the_daemon() {
    for typed in [&[][..], &[" ", "space"], &["x", "backspace"]] {
        let mut m = filed_model();
        assert_eq!(type_new(&mut m, typed), [create(None, None)], "{typed:?}");
        let made = blank(5, "Project 1", 1);
        m.on_response(&create(None, None), Ok(json!(made)));
        assert_eq!((m.view, m.project), (View::Canvas, Some(5)));
    }
}

#[test]
fn a_new_project_with_a_taken_name_is_a_second_one_without_a_path() {
    let mut m = filed_model();
    let taken = m.projects[0].name.clone();
    let letters: Vec<String> = taken.chars().map(String::from).collect();
    let letters: Vec<&str> = letters.iter().map(String::as_str).collect();
    let sent = type_new(&mut m, &letters);
    assert_eq!(sent, [create(Some(&taken), None)]);
    m.on_response(&sent[0], Ok(json!(blank(5, &taken, 1))));
    assert_eq!((m.view, m.project), (View::Canvas, Some(5)));
    press(&mut m, &["tab"]);
    let home = crate::hub::live::scene(&m.menu_live(0), &m.menu);
    let screen = home.screen.unwrap();
    let rows = screen.main.table.rows();
    let same: Vec<i64> = rows.filter(|r| r.name == taken).map(|r| r.id).collect();
    assert_eq!(same.len(), 2, "{same:?}");
    assert!(same.contains(&1) && same.contains(&5), "{same:?}");
    assert!(!format!("{screen:?}").contains(".clerse"), "{screen:?}");
}

#[test]
fn a_new_project_lands_in_the_viewed_collection() {
    use crate::hub::live::{Click, HomeView};
    for (view, want) in [
        (Click::Nav(0), None),
        (Click::Nav(1), None),
        (Click::Collection(1), Some(2)),
    ] {
        let mut m = filed_model();
        m.menu_click(view);
        assert_eq!(type_new(&mut m, &["n"]), [create(Some("n"), want)]);
    }
    let mut m = filed_model();
    m.menu_click(Click::Collection(1));
    let sent = type_new(&mut m, &["n"]);
    m.on_response(&sent[0], Ok(json!(blank(5, "n", 2))));
    assert_eq!((m.view, m.project), (View::Canvas, Some(5)));
    press(&mut m, &["tab"]);
    let home = crate::hub::live::scene(&m.menu_live(0), &m.menu);
    let main = home.screen.unwrap().main;
    let names: Vec<String> = main.table.rows().map(|r| r.name.clone()).collect();
    assert_eq!(m.menu.home_view, HomeView::Collection(2));
    assert_eq!(names, ["n"]);
}

#[test]
fn a_new_project_does_not_open_over_what_the_user_does_meanwhile() {
    use crate::hub::live::Click;
    let meanwhile: [fn(&mut Model); 4] = [
        |m| {
            m.menu_click(Click::Settings);
        },
        |m| {
            m.menu_click(Click::Search);
        },
        |m| {
            m.menu_click(Click::New);
        },
        |m| {
            press(m, &["tab"]);
        },
    ];
    for (i, go) in meanwhile.into_iter().enumerate() {
        let mut m = filed_model();
        let sent = type_new(&mut m, &["n"]);
        assert_eq!(sent, [create(Some("n"), None)]);
        go(&mut m);
        let at = (m.view, m.project, m.menu.layer, m.menu.editing);
        assert!(
            m.on_response(&sent[0], Ok(json!(blank(5, "n", 1))))
                .is_empty()
        );
        let now = (m.view, m.project, m.menu.layer, m.menu.editing);
        assert_eq!(now, at, "case {i}");
        assert!(m.projects.iter().any(|p| p.id == 5), "case {i}: listed");
    }
}

#[test]
fn a_new_project_opens_instead_of_the_known_folder_that_waited() {
    let mut m = filed_model();
    let add = m.add_folder("/home/me/b".into()).remove(0);
    m.on_response(&add, Ok(json!(project(2, "b"))));
    let serial = crate::hub::live::open_timer(&mut m.menu).unwrap();
    let sent = type_new(&mut m, &["n"]);
    assert_eq!(sent, [create(Some("n"), None)]);
    assert!(m.menu_open_due(serial).is_empty());
    assert_eq!(m.view, View::Menu);
    m.on_response(&sent[0], Ok(json!(blank(5, "n", 1))));
    assert_eq!((m.view, m.project), (View::Canvas, Some(5)));
}

#[test]
fn a_refused_new_project_has_its_name_in_the_field_of_new_again() {
    use crate::hub::live::{Click, Editing};
    use clerse_protocol::{ErrorCode, RpcError};
    let mut m = filed_model();
    let full = || RpcError::new(ErrorCode::Internal, "disk full");
    let sent = type_new(&mut m, &["n", "e", "w"]);
    m.on_response(&sent[0], Err(full()));
    assert_eq!(m.menu.toast_text(), Some("Disk full"));
    assert_eq!(m.menu.text, "new");
    assert_eq!(press(&mut m, &["enter"]), sent);

    press(&mut m, &["/"]);
    m.on_response(&sent[0], Err(full()));
    assert_eq!(
        (m.menu.editing, m.menu.text.as_str()),
        (Editing::Filter, "")
    );
    press(&mut m, &["escape"]);
    m.menu_click(Click::AddCollection);
    assert_eq!(m.menu.text, "", "the name was typed for a project");
    m.menu_click(Click::FieldAway);
    m.menu_click(Click::New);
    assert_eq!(m.menu.text, "new");
}

#[test]
fn a_click_away_or_esc_closes_the_field_of_new() {
    use crate::hub::live::{Click, Editing};
    for away in [true, false] {
        let mut m = filed_model();
        m.menu_click(Click::New);
        press(&mut m, &["d", "u"]);
        assert_eq!(m.menu.text, "du");
        let sent = match away {
            true => m.menu_click(Click::FieldAway),
            false => press(&mut m, &["escape"]),
        };
        assert_eq!(sent, []);
        assert_eq!((m.menu.editing, m.menu.text.as_str()), (Editing::None, ""));
    }
}
