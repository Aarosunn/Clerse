use super::*;

// ---- home -----------------------------------------------------------------------------------

#[test]
fn no_projects_is_an_empty_home_without_a_cursor() {
    let l = live(vec![]);
    let sc = scene(&l, &MenuState::default());
    assert!(sc.cursors().is_empty());
    let s = sc.screen.unwrap();
    let h = s.main;
    assert_eq!(h.table.rows().count(), 0);
    assert_eq!(h.table_head.count, Some(0));
    // H2b: the daemon card counts canvases (menu.js `counts`).
    assert_eq!(s.shell.sidebar.daemon_detail, "0 canvases, 0 chats");
    assert_eq!(s.shell.top.live, 0);
}

/// Rewritten (H1 review): also pins that a live workspace's collection reaches the Collection
/// column (the test that did, `m_types_a_collection_and_the_table_shows_it`, went with `m`).
/// H2a: the column shows the name of the collection the workspace's `collection_id` names.
#[test]
fn a_project_with_no_nodes_has_zero_threads_its_add_time_and_its_collection() {
    let mut l = live(vec![(project(1, "fresh", NOW - 4 * MIN), vec![])]);
    let h = home_of(&l, &MenuState::default());
    let r = h.table.rows().next().unwrap();
    assert_eq!(
        (r.threads, r.last_active.as_str(), &r.status),
        (0, "4 min ago", &None)
    );
    // In the Inbox, by name.
    assert_eq!(r.collection, "Inbox");
    assert!(r.cursor);
    l.collections.push(Collection {
        id: 7,
        name: "Work".into(),
        position: 1,
    });
    l.projects[0].collection_id = 7;
    let h = home_of(&l, &MenuState::default());
    assert_eq!(h.table.rows().next().unwrap().collection, "Work");
    // Before the list has come (or for an id it does not have), the name is not known yet.
    l.collections.clear();
    let h = home_of(&l, &MenuState::default());
    assert_eq!(h.table.rows().next().unwrap().collection, "—");
}

/// Rewritten (H3): the status is the preview's pill, `running m:ss` counting up from the
/// streaming turn's start (the oldest, when several chats stream) and `waiting N s` counting down to the nearest request deadline,
/// both moving with the clock the view's 1 s tick passes (`now_ms`). A canvas that runs and
/// waits shows waiting (the brief's call).
#[test]
fn rows_go_newest_first_with_a_pill_that_counts_up_or_down() {
    let mut l = live(vec![
        (project(1, "old", 0), turn(1, None, "a", NOW - 3 * 60 * MIN)),
        (project(2, "new", 0), turn(3, None, "b", NOW - 4 * MIN)),
        (project(3, "mid", 0), turn(5, None, "c", NOW - 20 * MIN)),
        (project(4, "both", 0), turn(7, None, "d", NOW - 30 * MIN)),
    ]);
    // mid's reply streams since it was made, 20 min ago, and so does another chat's, begun
    // 30 min ago: the pill counts from the older start.
    let mid = l.nodes.get_mut(&3).unwrap();
    mid[1].status = NodeStatus::Streaming;
    let mut other = mid[1].clone();
    (other.id, other.parent_id, other.created_at) = (100, None, NOW - 30 * MIN);
    mid.push(other);
    // old waits on two requests: the nearer deadline (41 s) counts.
    let mut later = req("r2", 1, 2, "Bash", json!({"command": "pwd"}));
    later.deadline_ms = Some(NOW + 90_000);
    l.pending.push(later);
    l.pending
        .push(req("r1", 1, 2, "Bash", json!({"command": "ls"})));
    // both runs and waits.
    l.nodes.get_mut(&4).unwrap()[1].status = NodeStatus::Streaming;
    let mut soon = req("r3", 4, 8, "Bash", json!({"command": "make"}));
    soon.deadline_ms = Some(NOW + 5_500);
    l.pending.push(soon);
    let pills = |l: &Live| -> Vec<(String, Option<(Dot, String)>)> {
        home_of(l, &MenuState::default())
            .table
            .rows()
            .map(|r| (r.name.clone(), r.status.clone()))
            .collect()
    };
    let p = |name: &str, pill: Option<(Dot, &str)>| {
        (name.to_string(), pill.map(|(d, t)| (d, t.to_string())))
    };
    assert_eq!(
        pills(&l),
        [
            p("new", None),
            p("mid", Some((Dot::Running, "running 30:00"))),
            p("both", Some((Dot::Waiting, "waiting 6 s"))),
            p("old", Some((Dot::Waiting, "waiting 41 s"))),
        ]
    );
    // One tick later: up a second, down a second.
    l.now_ms += 1000;
    assert_eq!(
        pills(&l)[1..],
        [
            p("mid", Some((Dot::Running, "running 30:01"))),
            p("both", Some((Dot::Waiting, "waiting 5 s"))),
            p("old", Some((Dot::Waiting, "waiting 40 s"))),
        ]
    );
    // A question without a deadline alone: it waits, and nothing counts.
    let mut waits = l.clone();
    waits.pending.retain(|r| r.request_id == "r3");
    waits.pending[0].deadline_ms = None;
    assert_eq!(pills(&waits)[2], p("both", Some((Dot::Waiting, "waiting"))));
    // Past its deadline a pill stays at 0 until the request goes.
    l.now_ms = NOW + 10_000;
    assert_eq!(pills(&l)[2], p("both", Some((Dot::Waiting, "waiting 0 s"))));
}

/// A canvas runs as its last `project_activity` says, whatever its node snapshot (loaded when
/// the Hub opened) still shows; a canvas with none since connecting reads the snapshot.
#[test]
fn a_canvas_runs_as_its_last_activity_says_else_as_its_snapshot() {
    let mut l = live(vec![
        (project(1, "ended", 0), turn(1, None, "a", NOW - 4 * MIN)),
        (project(2, "started", 0), turn(3, None, "b", NOW - 5 * MIN)),
        (project(3, "snap", 0), turn(5, None, "c", NOW - 20 * MIN)),
    ]);
    l.nodes.get_mut(&1).unwrap()[1].status = NodeStatus::Streaming;
    l.nodes.get_mut(&3).unwrap()[1].status = NodeStatus::Streaming;
    l.activity.insert(1, None);
    l.activity.insert(2, Some(NOW - 65_000));
    let pills: Vec<Option<String>> = home_of(&l, &MenuState::default())
        .table
        .rows()
        .map(|r| r.status.clone().map(|(_, t)| t))
        .collect();
    let running = |t: &str| Some(format!("running {t}"));
    assert_eq!(pills, [None, running("1:05"), running("20:00")]);
}

/// Recent groups its rows Today / This week / Earlier (which day is which:
/// `when::group`'s tests), each header counting its rows. Headers are not rows. A collection,
/// Archive and an open filter, even an empty one, list without them.
#[test]
fn recent_groups_rows_by_day_and_other_lists_do_not() {
    const DAY: i64 = 24 * 60 * MIN;
    let at = |id: ProjectId, name: &str, t: i64| (project(id, name, 0), turn(id * 2, None, "x", t));
    let mut l = live(vec![
        at(1, "today", NOW - 4 * MIN),
        at(2, "this-week", NOW - 2 * DAY),
        at(3, "earlier", NOW - 10 * DAY),
    ]);
    type Groups = Vec<(Option<(String, u32)>, Vec<String>)>;
    let groups = |l: &Live, st: &MenuState| -> Groups {
        home_of(l, st)
            .table
            .groups
            .iter()
            .map(|g| {
                let rows = g.rows.iter().map(|r| r.name.clone()).collect();
                (g.header.clone(), rows)
            })
            .collect()
    };
    let g = |h: Option<(&str, u32)>, rows: &[&str]| {
        (
            h.map(|(l, n)| (l.to_string(), n)),
            rows.iter().map(|r| r.to_string()).collect::<Vec<_>>(),
        )
    };
    let mut st = MenuState::default();
    let recent = [
        g(Some(("Today", 1)), &["today"]),
        g(Some(("This week", 1)), &["this-week"]),
        g(Some(("Earlier", 1)), &["earlier"]),
    ];
    assert_eq!(groups(&l, &st), recent);
    // An open filter, even with nothing typed yet, lists without groups.
    keys(&mut st, &l, &["/"]);
    assert_eq!(
        groups(&l, &st),
        [g(None, &["today", "this-week", "earlier"])]
    );
    keys(&mut st, &l, &["escape"]);
    assert_eq!(groups(&l, &st), recent);
    // Inside a collection, and in Archive: one list.
    l.collections.push(Collection {
        id: 7,
        name: "Work".into(),
        position: 1,
    });
    l.projects[0].collection_id = 7;
    l.projects[2].collection_id = 7;
    st.home_view = HomeView::Collection(7);
    assert_eq!(groups(&l, &st), [g(None, &["today", "earlier"])]);
    l.projects[1].state = ItemState::Archived;
    st.home_view = HomeView::Archive;
    assert_eq!(groups(&l, &st), [g(None, &["this-week"])]);
}

/// The list's head names what it lists and counts the rows shown (menu.js `homeScreen`); a
/// collection's title leads with its folder and its list drops the Collection column.
#[test]
fn each_location_heads_its_list_and_a_collection_drops_its_column() {
    let mut l = three();
    l.collections.push(Collection {
        id: 7,
        name: "Work".into(),
        position: 1,
    });
    l.projects[0].collection_id = 7;
    l.projects[1].state = ItemState::Archived;
    let mut st = MenuState::default();
    for (view, title, head, n, folder, column) in [
        (HomeView::Recent, "Recent", "All canvases", 2, false, true),
        (
            HomeView::Archive,
            "Archive",
            "Archive canvases",
            1,
            false,
            true,
        ),
        (HomeView::Collection(7), "Work", "Canvases", 1, true, false),
    ] {
        st.home_view = view;
        let h = home_of(&l, &st);
        assert_eq!(
            (
                h.title.as_str(),
                h.table_head.label.as_str(),
                h.table_head.count,
                h.folder,
                h.table.collection
            ),
            (title, head, Some(n), folder, column),
            "{view:?}"
        );
    }
}

/// Without a daemon an empty list says so, wherever the Hub is: "No canvases yet" would read as
/// lost data.
#[test]
fn an_empty_list_without_a_daemon_gives_the_reason() {
    let mut l = live(vec![]);
    l.unreachable = Some(NoDaemon::Down("newer data".into()));
    for home_view in HomeView::NAV {
        let st = MenuState {
            home_view,
            ..MenuState::default()
        };
        let e = home_of(&l, &st).empty.unwrap();
        assert_eq!(e.message, "Your canvases can't be opened");
        assert_eq!(e.sub.as_deref(), Some("newer data"));
        assert_eq!(
            (e.new_canvas, e.restart.as_deref()),
            (None, Some("Try again"))
        );
    }
    // An old daemon that still works can be ended.
    l.unreachable = Some(NoDaemon::Old {
        work: clerse_protocol::Work {
            turns: 2,
            ..Default::default()
        },
        restarting: false,
    });
    let e = home_of(&l, &MenuState::default()).empty.unwrap();
    assert_eq!(e.restart.as_deref(), Some("Restart now"));
    assert_eq!(
        click(&mut MenuState::default(), &l, Click::RestartDaemon),
        Some(Action::RestartDaemon)
    );
}

/// The rows stay, and why nothing in them works stands above them.
#[test]
fn a_list_with_rows_gives_the_reason_above_them() {
    let mut l = live(vec![(project(1, "a", NOW), vec![])]);
    assert_eq!(home_of(&l, &MenuState::default()).notice, None);
    l.unreachable = Some(NoDaemon::Newer { replaced: true });
    let h = home_of(&l, &MenuState::default());
    assert_eq!((h.empty, h.table.rows().count()), (None, 1));
    let notice = h.notice.unwrap();
    assert_eq!(notice.restart, None);
    let why = NoDaemon::Newer { replaced: true }.why();
    assert_eq!(notice.sub, Some(why));
}

/// An empty list (menu.js `homeScreen`) says why, the first that applies: a
/// collection with no canvas; no canvas at all (with the button that starts one); a filter
/// that matches none; an empty Archive or Recent.
#[test]
fn an_empty_list_says_why() {
    let empty_of = |l: &Live, st: &MenuState| {
        home_of(l, st)
            .empty
            .map(|e| (e.message, e.sub, e.new_canvas))
    };
    let says = |m: &str, sub: Option<&str>, new: Option<&str>| {
        Some((
            m.to_string(),
            sub.map(str::to_string),
            new.map(str::to_string),
        ))
    };
    assert_eq!(
        empty_of(&live(vec![]), &MenuState::default()),
        says(
            "No canvases yet",
            Some("Open a folder to start your first chat."),
            Some("New canvas")
        )
    );
    let mut l = live(vec![(project(1, "alpha", 0), vec![])]);
    let mut st = MenuState {
        home_view: HomeView::Archive,
        ..MenuState::default()
    };
    assert_eq!(empty_of(&l, &st), says("Nothing archived", None, None));
    l.projects[0].state = ItemState::Archived;
    assert_eq!(
        empty_of(&l, &MenuState::default()),
        says("No recent canvases", None, None)
    );
    // A collection whose only canvas is archived has none.
    l.collections.push(Collection {
        id: 7,
        name: "Work".into(),
        position: 1,
    });
    l.projects[0].collection_id = 7;
    st.home_view = HomeView::Collection(7);
    assert_eq!(
        empty_of(&l, &st),
        says(
            "No canvases in Work",
            Some("Select canvases in Recent with space and move them here."),
            None
        )
    );
    l.projects[0].state = ItemState::Active;
    keys(&mut st, &l, &["/", "z"]);
    assert_eq!(empty_of(&l, &st), says("No canvases match", None, None));
    keys(&mut st, &l, &["escape"]);
    assert_eq!(empty_of(&l, &st), None);
}

#[test]
fn a_branch_is_a_thread_but_no_chat() {
    // u1 → a2 → u3 → a4, and a draft u5 forked from the leaf a4 with `f`.
    let mut ns = turn(1, None, "root", NOW);
    ns.extend(turn(3, Some(2), "next", NOW));
    let mut draft = user(5, Some(4), "", NOW);
    draft.status = NodeStatus::Draft;
    ns.push(draft);
    let mut l = live(vec![(project(1, "p", 0), ns)]);
    // Rewritten: the table's Chats column used to count every thread; a branch is not a chat,
    // so the column stays 1 while the threads (branches included) are counted here directly.
    let counts = |l: &Live| {
        let row = home_of(l, &MenuState::default()).table.groups[0].rows[0].threads;
        (workspaces(l)[0].threads.len(), row)
    };
    // A draft that heads no branch reads as a continuation.
    assert_eq!(counts(&l), (1, 1));
    let draft = l.nodes.get_mut(&1).unwrap().last_mut().unwrap();
    draft.content.branch_head = true;
    assert_eq!(counts(&l), (2, 1));
    // A second child of a reply is its own thread either way.
    let mut side = user(6, Some(2), "side", NOW);
    side.project_id = 1;
    l.nodes.get_mut(&1).unwrap().push(side);
    assert_eq!(counts(&l), (3, 1));
    // So is a branch at the chat's first message, which has no parent.
    let mut beside = user(7, None, "beside", NOW);
    beside.project_id = 1;
    beside.content.branch_head = true;
    beside.content.branch_of = Some(1);
    l.nodes.get_mut(&1).unwrap().push(beside);
    assert_eq!(counts(&l), (4, 1));
}

/// A long Unicode chat title is cut by char where the Hub shows it (Waiting's place line), and
/// `/` filters the workspaces case-insensitively in Cyrillic.
#[test]
fn unicode_titles_truncate_by_char_and_filter() {
    let long = "Привет, мир 🌍 — это очень длинный заголовок для проверки";
    let l = live(vec![
        (project(1, "Проект", 0), turn(1, None, long, NOW)),
        (project(2, "other", 0), turn(3, None, "x", NOW - MIN)),
    ]);
    // The chat's title, where the Hub shows it (Waiting's place line), is cut by char.
    let mut l = l;
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "ls"}))];
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Waiting);
    let w = waiting_of(&l, &st);
    let sub = &w.rows[0].place;
    let title = sub
        .strip_prefix("Проект / ")
        .unwrap_or_else(|| panic!("{sub}"));
    assert!(
        title.ends_with('…') && title.chars().count() <= 40,
        "{title}"
    );
    // Filter the workspaces Home with uppercase Cyrillic.
    st = MenuState::default();
    keys(&mut st, &l, &["/", "П", "Р", "О"]);
    assert_eq!(names(&home_of(&l, &st)), ["Проект"]);
    assert_eq!(
        screen_of(&l, &st).shell.top.filter.map(|f| f.text),
        Some("ПРО".into())
    );
}

#[test]
fn many_threads_count_in_the_chats_column() {
    let ns: Vec<Node> = (0..40)
        .flat_map(|i| turn(i * 2 + 1, None, &format!("thread {i}"), NOW - i * MIN))
        .collect();
    let l = live(vec![(project(1, "big", 0), ns)]);
    let h = home_of(&l, &MenuState::default());
    let r = h.table.rows().next().unwrap();
    assert_eq!((r.threads, r.last_active.as_str()), (40, "just now"));
}

/// C28 (ADR 0024): a chat whose first message was edited keeps its stored title in the Hub. The
/// title is on the window's first attempt (its head), not on the newest attempt's root.
#[test]
fn a_chat_whose_first_message_was_retried_keeps_its_title() {
    let mut first = user(1, None, "first words", NOW - 5 * MIN);
    first.content.title = Some("Named".into());
    let mut again = user(3, None, "other words", NOW - MIN);
    again.content.resend_of = Some(1);
    let nodes = vec![
        first,
        reply(2, 1, "a", NOW - 4 * MIN),
        again,
        reply(4, 3, "b", NOW - MIN),
    ];
    let l = live(vec![(project(1, "w", NOW - 9 * MIN), nodes)]);
    let ws = super::super::ctx::ws_of(&l, &l.projects[0]);
    let titles: Vec<&str> = ws.threads.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Named"]);
    assert_eq!(ws.chat_count(), 1);
}

/// P10: a row's mark is the agent of the workspace's newest reply; the others follow, newest
/// first and each once, two accounts of one agent being one. Questions do not count, nor does a
/// reply of an account that is not in the list.
#[test]
fn a_rows_main_agent_is_its_newest_replys_and_the_others_follow_once() {
    let mut accounts = vec![
        crate::fixtures::account(1, "Claude Code"),
        crate::fixtures::account(2, "Work"),
        crate::fixtures::account(3, "Another CLI"),
    ];
    accounts[2].driver = Driver::Unknown;
    // One reply per account, oldest first, and a newer question on account 1.
    let nodes = |by: &[AccountId]| -> Vec<Node> {
        let mut ns: Vec<Node> = (by.iter().enumerate())
            .map(|(i, &account_id)| Node {
                account_id,
                ..reply(i as i64 + 2, 1, "r", NOW + i as i64)
            })
            .collect();
        ns.push(user(100, None, "q", NOW + 1000));
        ns
    };
    let cases: [(&[AccountId], &[Driver]); 5] = [
        (&[], &[]),
        (&[1, 2], &[Driver::Claude]),
        (&[1, 3], &[Driver::Unknown, Driver::Claude]),
        (&[3, 1, 3, 2], &[Driver::Claude, Driver::Unknown]),
        (&[1, 9], &[Driver::Claude]),
    ];
    for (by, want) in cases {
        assert_eq!(agents_of(&nodes(by), &accounts), want, "{by:?}");
    }

    let mut l = three();
    l.accounts = accounts;
    l.agents = [
        (1, vec![Driver::Unknown, Driver::Claude]),
        (2, vec![Driver::Claude]),
    ]
    .into();
    let marks = |l: &Live| -> Vec<(String, Driver, Vec<Driver>)> {
        home_of(l, &MenuState::default())
            .table
            .rows()
            .map(|r| (r.name.clone(), r.agent, r.others.clone()))
            .collect()
    };
    assert_eq!(
        marks(&l),
        [
            ("gamma".into(), Driver::Claude, vec![]),
            ("beta".into(), Driver::Claude, vec![]),
            ("alpha".into(), Driver::Unknown, vec![Driver::Claude]),
        ]
    );
    // No reply yet: the first account's agent.
    l.accounts[0].driver = Driver::Unknown;
    assert_eq!(marks(&l)[0].1, Driver::Unknown);
}
