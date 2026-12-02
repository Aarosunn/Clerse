use super::*;

// ---- home -----------------------------------------------------------------------------------

#[test]
fn no_projects_is_an_empty_home_without_a_cursor() {
    let l = live(vec![]);
    let sc = scene(&l, &MenuState::default());
    assert!(sc.cursors().is_empty());
    let s = sc.screen.unwrap();
    let Main::Home(h) = s.main else { panic!() };
    assert_eq!(h.table.rows().count(), 0);
    assert_eq!(h.table_head.count, Some(0));
    assert!(h.pickups.is_empty());
    assert!(s.side.is_none());
    assert_eq!(s.shell.sidebar.daemon_detail, "0 workspaces, 0 chats");
    assert_eq!(s.shell.top.live, 0);
}

#[test]
fn a_project_with_no_nodes_has_zero_threads_and_its_add_time() {
    let l = live(vec![(project(1, "fresh", NOW - 4 * MIN), vec![])]);
    let h = home_of(&l, &MenuState::default());
    let r = h.table.rows().next().unwrap();
    assert_eq!(
        (r.threads, r.last_active.as_str(), &r.status),
        (0, "4 min ago", &None)
    );
    assert_eq!((r.agent.as_str(), r.collection.as_str()), (AGENT, "—"));
    assert!(r.cursor);
    // Its details card lists no chats.
    let w = card_of(&l, &MenuState::default());
    assert_eq!(
        (w.recent_head.label.as_str(), w.recent_head.count),
        ("Chats", Some(0))
    );
    assert!(w.recent.is_empty());
}

#[test]
fn workspaces_sort_by_last_active_with_status() {
    let mut l = live(vec![
        (project(1, "old", 0), turn(1, None, "a", NOW - 3 * 60 * MIN)),
        (project(2, "new", 0), turn(3, None, "b", NOW - 4 * MIN)),
        (project(3, "mid", 0), turn(5, None, "c", NOW - 20 * MIN)),
    ]);
    l.nodes.get_mut(&3).unwrap()[1].status = NodeStatus::Streaming;
    l.pending
        .push(req("r1", 1, 2, "Bash", json!({"command": "ls"})));
    let h = home_of(&l, &MenuState::default());
    assert_eq!(names(&h), ["new", "mid", "old"]);
    let rows: Vec<_> = h.table.rows().collect();
    assert_eq!(rows[0].last_active, "4 min ago");
    assert_eq!(rows[0].status, None);
    assert_eq!(rows[1].status, Some((Dot::Running, "running".into())));
    assert_eq!(
        rows[2].status,
        Some((Dot::Waiting, "waiting on you".into()))
    );
    assert_eq!(rows[2].last_active, "3 h ago");
}

#[test]
fn thread_counts_are_heads_and_fork_heads_count() {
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
    // Without the fork-head record the draft reads as a continuation.
    assert_eq!(counts(&l), (1, 1));
    l.fork_heads.insert(1, BTreeSet::from([5]));
    assert_eq!(counts(&l), (2, 1));
    // A second child of a reply is its own thread either way.
    let mut side = user(6, Some(2), "side", NOW);
    side.project_id = 1;
    l.nodes.get_mut(&1).unwrap().push(side);
    assert_eq!(counts(&l), (3, 1));
}

/// Suggested lists chats, like the Hub's counts: a newer branch is not a card next to them.
#[test]
fn suggested_cards_are_chats_not_branches() {
    let mut ns = turn(1, None, "chat", NOW - 10 * MIN);
    ns.extend(turn(3, Some(2), "more", NOW - 5 * MIN));
    ns.extend(turn(5, Some(2), "br", NOW - MIN));
    let l = live(vec![(project(1, "p", 0), ns)]);
    assert_eq!(workspaces(&l)[0].threads.len(), 2, "the branch is a thread");
    let h = home_of(&l, &MenuState::default());
    let titles: Vec<_> = h.pickups.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["chat"]);
}

/// F verify4 w4/w5/x3: Suggested follows the page (its table's workspaces). Home drops a
/// trashed chat; Starred and Trash show nothing while no workspace is starred or trashed.
#[test]
fn suggested_cards_follow_the_page() {
    let mut ns = turn(1, None, "plain", NOW - 10 * MIN);
    ns.extend(turn(3, None, "starred", NOW - 5 * MIN));
    ns.extend(turn(5, None, "binned", NOW - MIN));
    ns[4].content.state = ItemState::Trashed;
    let mut l = live(vec![(project(1, "p", 0), ns)]);
    let titles = |l: &Live, view: HomeView| {
        let st = MenuState {
            home_view: view,
            ..Default::default()
        };
        // An empty page has no cursor, so no `validate` here.
        let Main::Home(h) = scene(l, &st).screen.unwrap().main else {
            panic!()
        };
        h.pickups
            .iter()
            .map(|p| p.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&l, HomeView::All), ["starred", "plain"]);
    assert!(titles(&l, HomeView::Starred).is_empty());
    assert!(titles(&l, HomeView::Trash).is_empty());
    assert!(titles(&l, HomeView::Archive).is_empty());
    l.projects[0].starred = true;
    assert_eq!(titles(&l, HomeView::Starred), ["starred", "plain"]);
}

#[test]
fn pickups_put_waiting_and_running_first_then_recent() {
    let mut ns = turn(1, None, "idle newest", NOW - MIN);
    ns.extend(turn(3, None, "waiting", NOW - 90 * MIN));
    ns.extend(turn(5, None, "running", NOW - 60 * MIN));
    ns.extend(turn(7, None, "idle older", NOW - 10 * MIN));
    ns[5].status = NodeStatus::Streaming;
    let mut l = live(vec![(project(1, "p", 0), ns)]);
    l.pending
        .push(req("r", 1, 4, "Bash", json!({"command": "cargo clippy"})));
    let h = home_of(&l, &MenuState::default());
    let titles: Vec<_> = h.pickups.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["running", "waiting", "idle newest"]);
    // A running chat shows how long its reply has run (ticks with the clock), not "now".
    assert_eq!(h.pickups[0].time, "60m 0s");
    l.now_ms += 5000;
    assert_eq!(home_of(&l, &MenuState::default()).pickups[0].time, "60m 5s");
    let w = &h.pickups[1];
    assert_eq!((w.dot, w.time.as_str()), (Dot::Waiting, "41 s left"));
    assert_eq!(w.body[1], c("cargo clippy"));
    assert_eq!(h.pickups[2].body, vec![t("re: idle newest")]);
}

#[test]
fn suggested_cards_open_their_chat_and_fold_with_p_or_the_label() {
    let mut ns = turn(1, None, "older", NOW - 10 * MIN);
    ns.extend(turn(3, None, "newest", NOW - MIN));
    let l = live(vec![(project(1, "p", 0), ns)]);
    let mut st = MenuState::default();
    assert_eq!(home_of(&l, &st).pickup_label, "Suggested");
    // Card 0 is the newest chat: a click opens it on the canvas, on its leaf.
    let Some(Action::Open {
        project,
        node: Some(node),
        reader: false,
    }) = click(&mut st, &l, Click::Pickup(0))
    else {
        panic!("a card click opens its chat")
    };
    assert_eq!(project, 1);
    assert_eq!(node, 4);
    assert_eq!(click(&mut st, &l, Click::Pickup(9)), None);
    // `p` and the label fold the cards; typing `p` into the filter is text.
    let open = |st: &MenuState| home_of(&l, st).pickups_open;
    assert!(open(&st));
    assert_eq!(key(&mut st, &l, "p"), None);
    assert!(!open(&st));
    assert_eq!(click(&mut st, &l, Click::Suggested), None);
    assert!(open(&st));
    keys(&mut st, &l, &["/", "p"]);
    assert!(open(&st) && st.filter == "p");
}

#[test]
fn unicode_titles_truncate_by_char_and_filter() {
    let long = "Привет, мир 🌍 — это очень длинный заголовок для проверки";
    let l = live(vec![
        (project(1, "Проект", 0), turn(1, None, long, NOW)),
        (project(2, "other", 0), turn(3, None, "x", NOW - MIN)),
    ]);
    let mut st = MenuState::default();
    let title = &card_of(&l, &st).recent[0].name;
    assert!(
        title.ends_with('…') && title.chars().count() <= 40,
        "{title}"
    );
    // Filter the workspaces Home with uppercase Cyrillic.
    st = MenuState::default();
    keys(&mut st, &l, &["/", "П", "Р", "О"]);
    assert_eq!(names(&home_of(&l, &st)), ["Проект"]);
    assert_eq!(screen_of(&l, &st).shell.top.search_placeholder, "/ПРО");
}

#[test]
fn many_threads_and_their_side_card() {
    let ns: Vec<Node> = (0..40)
        .flat_map(|i| turn(i * 2 + 1, None, &format!("thread {i}"), NOW - i * MIN))
        .collect();
    let l = live(vec![(project(1, "big", 0), ns)]);
    let sc = screen_of(&l, &MenuState::default());
    let Some(Side::Workspace(w)) = sc.side else {
        panic!()
    };
    // Every chat is listed (V010-SPEC 9: the chat list moved here from the Columns view).
    assert_eq!(w.recent_head.count, Some(40));
    assert_eq!(w.recent.len(), 40);
    assert_eq!(w.recent[0].name, "thread 0");
    assert_eq!(w.recent[1].right, "1 min");
}

// ---- details chat list (was the Columns view) -------------------------------------------------

#[test]
fn the_chat_list_shows_chats_not_branches_and_names_this_canvas() {
    // main: u1 → a2 → u3 → a4; a branch u5 → a6 off a2; a second chat u7.
    let mut ns = turn(1, None, "main", NOW - 9 * MIN);
    ns.extend(turn(3, Some(2), "more", NOW - 8 * MIN));
    ns.extend(turn(5, Some(2), "branch", NOW - 4 * MIN));
    ns.extend(turn(7, None, "second", NOW - 2 * MIN));
    ns[6].content.off_canvas = true;
    let mut l = live(vec![(project(1, "p", 0), ns)]);
    let w = card_of(&l, &MenuState::default());
    let rows: Vec<_> = w
        .recent
        .iter()
        .map(|r| (r.name.as_str(), r.note.as_deref()))
        .collect();
    assert_eq!(rows, [("second", Some("closed")), ("main", None)]);
    assert_eq!(w.recent_head.label, "Chats");
    l.current = Some(1);
    let w = card_of(&l, &MenuState::default());
    assert_eq!(w.recent_head.label, "Chats on this canvas");
    assert!(
        w.details
            .iter()
            .any(|k| k.key == "Chats" && k.value == "2, 1 closed")
    );
    // Every other Chats number agrees: the table, the sidebar row, the daemon footer.
    let sc = screen_of(&l, &MenuState::default());
    let Main::Home(h) = &sc.main else { panic!() };
    assert_eq!(h.table.groups[0].rows[0].threads, 2);
    assert_eq!(sc.shell.sidebar.collections[0].count, Some(2));
    assert_eq!(sc.shell.sidebar.daemon_detail, "1 workspace, 2 chats");
}

/// F verify4 x4: a cancelled turn (trashing the chat while it ran) reads "stopped", as its
/// window does; a real error still reads "failed".
#[test]
fn a_cancelled_chat_reads_stopped_not_failed() {
    let mut ns = turn(1, None, "cut", NOW - MIN);
    ns.extend(turn(3, None, "broke", NOW - 2 * MIN));
    for i in [1, 3] {
        ns[i].status = NodeStatus::Error;
    }
    ns[1].content.end = Some(clerse_protocol::EndReason::Cancelled);
    let l = live(vec![(project(1, "p", 0), ns)]);
    let w = card_of(&l, &MenuState::default());
    let rows: Vec<_> = (w.recent.iter())
        .map(|r| (r.name.as_str(), r.right.as_str()))
        .collect();
    assert_eq!(rows, [("cut", "stopped"), ("broke", "failed")]);
}

#[test]
fn a_waiting_chat_reads_waiting_in_the_chat_list() {
    let l = Live {
        pending: vec![req("r", 1, 2, "Bash", json!({"command": "rm -rf target"}))],
        ..live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))])
    };
    let w = card_of(&l, &MenuState::default());
    assert_eq!(
        (w.recent[0].dot, w.recent[0].right.as_str()),
        (Dot::Waiting, "waiting")
    );
}
