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
    assert!(s.side.is_none());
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
    assert_eq!((r.agent.as_str(), r.collection.as_str()), (AGENT, "Inbox"));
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

/// A long Unicode chat title is cut by char where the Hub shows it (the inbox row's sub-line), and
/// `/` filters the workspaces case-insensitively in Cyrillic.
#[test]
fn unicode_titles_truncate_by_char_and_filter() {
    let long = "Привет, мир 🌍 — это очень длинный заголовок для проверки";
    let l = live(vec![
        (project(1, "Проект", 0), turn(1, None, long, NOW)),
        (project(2, "other", 0), turn(3, None, "x", NOW - MIN)),
    ]);
    // The chat's title, where the Hub shows it (the inbox row's sub-line), is cut by char.
    let mut l = l;
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "ls"}))];
    let mut st = MenuState::new(MenuScreen::Inbox);
    let Main::Inbox(i) = screen_of(&l, &st).main else {
        panic!()
    };
    let sub = &i.pending[0].sub;
    let title = sub
        .strip_prefix("Проект / ")
        .and_then(|t| t.strip_suffix(&format!(", {AGENT}")))
        .unwrap_or_else(|| panic!("{sub}"));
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
fn many_threads_count_in_the_chats_column() {
    let ns: Vec<Node> = (0..40)
        .flat_map(|i| turn(i * 2 + 1, None, &format!("thread {i}"), NOW - i * MIN))
        .collect();
    let l = live(vec![(project(1, "big", 0), ns)]);
    let h = home_of(&l, &MenuState::default());
    let r = h.table.rows().next().unwrap();
    assert_eq!((r.threads, r.last_active.as_str()), (40, "just now"));
}
