use super::*;
use crate::menu_fixtures;
use clerse_protocol::NodeContent;

const NOW: i64 = 1_764_000_000_000;
const MIN: i64 = 60_000;

fn project(id: ProjectId, name: &str, created_at: i64) -> Project {
    Project {
        id,
        path: format!("/home/me/code/{name}"),
        name: name.into(),
        created_at,
        ..Default::default()
    }
}

fn node(id: NodeId, parent: Option<NodeId>, role: Role, text: &str, at: i64) -> Node {
    Node {
        id,
        project_id: 0,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: at,
    }
}

fn user(id: NodeId, parent: Option<NodeId>, text: &str, at: i64) -> Node {
    node(id, parent, Role::User, text, at)
}

fn reply(id: NodeId, parent: NodeId, text: &str, at: i64) -> Node {
    node(id, Some(parent), Role::Assistant, text, at)
}

fn tool(name: &str, input: Value, result: Option<&str>) -> ToolCall {
    ToolCall {
        id: format!("t-{name}"),
        name: name.into(),
        input,
        result: result.map(str::to_string),
        is_error: false,
        ..Default::default()
    }
}

fn req(id: &str, project: ProjectId, node: NodeId, tool: &str, input: Value) -> PermissionRequest {
    PermissionRequest {
        request_id: id.into(),
        project_id: project,
        node_id: node,
        tool_name: tool.into(),
        input,
        description: None,
        decision_reason: None,
        deadline_ms: NOW + 41_000,
        tool_use_id: None,
    }
}

/// Projects with their nodes (project ids filled in).
fn live(ps: Vec<(Project, Vec<Node>)>) -> Live {
    let mut l = Live {
        connected: true,
        now_ms: NOW,
        ..Live::default()
    };
    for (p, mut ns) in ps {
        for n in &mut ns {
            n.project_id = p.id;
        }
        l.nodes.insert(p.id, ns);
        l.projects.push(p);
    }
    l
}

/// One turn: user `id`, reply `id + 1`.
fn turn(id: NodeId, parent: Option<NodeId>, prompt: &str, at: i64) -> Vec<Node> {
    vec![
        user(id, parent, prompt, at),
        reply(id + 1, id, &format!("re: {prompt}"), at),
    ]
}

fn screen_of(l: &Live, st: &MenuState) -> Screen {
    let sc = scene(l, st);
    assert_eq!(sc.validate(), Ok(()));
    sc.screen.unwrap()
}

fn home_of(l: &Live, st: &MenuState) -> Home {
    match screen_of(l, st).main {
        Main::Home(h) => h,
        m => panic!("{m:?}"),
    }
}

/// The details card of the cursor workspace (Home).
fn card_of(l: &Live, st: &MenuState) -> WorkspaceCard {
    match screen_of(l, st).side {
        Some(Side::Workspace(w)) => w,
        s => panic!("{s:?}"),
    }
}

fn names(h: &Home) -> Vec<String> {
    h.table.rows().map(|r| r.name.clone()).collect()
}

fn keys(st: &mut MenuState, l: &Live, ks: &[&str]) -> Vec<Action> {
    ks.iter().filter_map(|k| key(st, l, k)).collect()
}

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

// ---- inbox ----------------------------------------------------------------------------------

#[test]
fn inbox_lists_requests_across_projects_by_time_left() {
    let mut l = live(vec![
        (project(1, "here", 0), turn(1, None, "mine", NOW)),
        (
            project(2, "there", 0),
            turn(3, None, "theirs", NOW - 60 * MIN),
        ),
        (
            project(3, "quiet", 0),
            turn(7, None, "calm", NOW - 90 * MIN),
        ),
    ]);
    let mut a = req("a", 2, 4, "Edit", json!({"file_path": "/x/y.rs"}));
    a.deadline_ms = NOW + 10_000;
    let b = req("b", 1, 2, "Bash", json!({"command": "make"}));
    // A request for a project not in the list (yet) still shows.
    let mut z = req("z", 9, 99, "WebFetch", json!({"url": "https://e.x"}));
    z.deadline_ms = NOW + 125_000;
    l.pending = vec![b, z, a];
    let s = screen_of(&l, &MenuState::new(MenuScreen::Inbox));
    let Main::Inbox(i) = &s.main else { panic!() };
    let rows: Vec<_> = i
        .pending
        .iter()
        .map(|r| (r.command.as_str(), r.sub.as_str(), r.left.as_str()))
        .collect();
    // V010-SPEC 9: no type word on a pending row (the chips carry the kinds).
    assert_eq!(
        rows,
        [
            ("Edit /x/y.rs", "there / theirs, Claude Code", "0:10"),
            ("make", "here / mine, Claude Code", "0:41"),
            ("WebFetch https://e.x", "workspace 9, Claude Code", "2:05"),
        ]
    );
    assert!(i.pending[0].cursor);
    assert!(i.decided.is_empty());
    assert_eq!(i.decided_head.count, Some(0));
    let Some(Side::Request(r)) = &s.side else {
        panic!()
    };
    assert_eq!(r.path, ["there", "theirs"]);
    assert_eq!(r.said, vec![t("re: theirs")]);
    assert!(r.earlier.is_empty());
    assert_eq!(r.buttons[0][1].label, "Always allow Edit");
    // Only workspaces with a request are waiting; the unknown project adds no row.
    let h = home_of(&l, &MenuState::default());
    let st: Vec<_> = h.table.rows().map(|r| r.status.is_some()).collect();
    assert_eq!(st, [true, true, false]);
    assert_eq!(s.shell.sidebar.waiting.count, Some(3));
}

#[test]
fn inbox_empty_has_no_side_and_no_cursor() {
    let l = live(vec![(project(1, "p", 0), vec![])]);
    let sc = scene(&l, &MenuState::new(MenuScreen::Inbox));
    assert!(sc.cursors().is_empty());
    let s = sc.screen.unwrap();
    assert!(s.side.is_none());
    let Main::Inbox(i) = s.main else { panic!() };
    assert_eq!((i.pending.len(), i.filters.len()), (0, 1));
}

#[test]
fn inbox_keys_answer_the_cursor_request() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    let mut second = req("r2", 1, 2, "Bash", json!({"command": "b"}));
    second.deadline_ms += 1;
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "a"})), second];
    let respond = |id: &str, decision, message: Option<&str>| {
        Action::Send(Call::PermissionRespond {
            request_id: id.into(),
            decision,
            updated_input: None,
            message: message.map(str::to_string),
        })
    };
    // An answer is held for its undo window (see `Held`): the key sends nothing, the call
    // waits in `st.held` until `due` sends it.
    let answer = |st: &mut MenuState, k: &str| {
        assert_eq!(key(st, &l, k), None);
        st.held.pop().map(|h| Action::Send(h.call))
    };
    let mut st = MenuState::new(MenuScreen::Inbox);
    pin(&mut st, &l);
    assert_eq!(
        answer(&mut st, "y"),
        Some(respond("r1", Decision::Allow, None))
    );
    // The cursor moved on to the next request.
    assert_eq!(st.request.as_deref(), Some("r2"));
    assert_eq!(
        answer(&mut st, "a"),
        Some(respond("r2", Decision::AllowAlways, None))
    );
    // Nothing pinned: the first key pins the cursor's request and answers nothing.
    st.request = None;
    assert_eq!(answer(&mut st, "n"), None);
    assert_eq!(
        answer(&mut st, "n"),
        Some(respond("r1", Decision::Deny, None))
    );
    // N: type a reason, Enter holds deny + message.
    st.request = Some("r2".into());
    assert_eq!(keys(&mut st, &l, &["N", "n", "o", "space", "y"]), []);
    let sc = scene(&l, &st);
    let Some(Side::Request(r)) = sc.screen.unwrap().side else {
        panic!()
    };
    assert_eq!(r.why.as_deref(), Some("no y"));
    assert_eq!(
        answer(&mut st, "enter"),
        Some(respond("r2", Decision::Deny, Some("no y")))
    );
    assert_eq!(st.editing, Editing::None);
    // Esc while typing drops the reason and sends nothing.
    assert_eq!(keys(&mut st, &l, &["N", "x", "escape"]), []);
    assert_eq!(st.text, "");
    // Enter opens the request's node on the canvas.
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(Action::Open {
            project: 1,
            node: Some(2),
            reader: false
        })
    );
}

#[test]
fn a_question_is_only_declined_in_the_inbox() {
    let q = json!({"questions": [{"question": "Which DB?", "header": "DB",
        "options": [{"label": "SQLite", "description": ""}]}]});
    let l = Live {
        pending: vec![req("q", 1, 2, "AskUserQuestion", q)],
        ..live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))])
    };
    let mut st = MenuState::new(MenuScreen::Inbox);
    pin(&mut st, &l);
    assert_eq!(keys(&mut st, &l, &["y", "a"]), []);
    assert!(st.held.is_empty());
    assert_eq!(key(&mut st, &l, "n"), None);
    let Some(Call::PermissionRespond { decision, .. }) = st.held.pop().map(|h| h.call) else {
        panic!()
    };
    assert_eq!(decision, Decision::Deny);
    let st = MenuState::new(MenuScreen::Inbox);
    let s = screen_of(&l, &st);
    let Some(Side::Request(r)) = s.side else {
        panic!()
    };
    assert_eq!(r.title, "Which DB?");
    assert_eq!(r.buttons[0].len(), 1);
}

#[test]
fn request_keys_do_nothing_outside_the_inbox() {
    let l = Live {
        pending: vec![req("r", 1, 2, "Bash", json!({"command": "x"}))],
        ..live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))])
    };
    for chats in [false, true] {
        let mut st = MenuState {
            chats,
            ..MenuState::default()
        };
        let acts = keys(&mut st, &l, &["y", "a", "N"]);
        assert!(
            acts.iter().all(|a| !matches!(a, Action::Send(_))),
            "chats {chats}: {acts:?}"
        );
    }
}

// ---- navigation -----------------------------------------------------------------------------

#[test]
fn h_j_k_l_and_enter_walk_workspaces_and_their_chats() {
    let mut ns = turn(1, None, "first", NOW - 2 * MIN);
    ns.extend(turn(3, None, "second", NOW - 3 * MIN));
    let l = live(vec![
        (project(1, "a", 0), ns),
        (project(2, "b", 0), turn(5, None, "b1", NOW - 10 * MIN)),
    ]);
    let mut st = MenuState::default();
    key(&mut st, &l, "j");
    assert_eq!(st.ws, Some(2));
    key(&mut st, &l, "k");
    assert_eq!(st.ws, Some(1));
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(Action::Open {
            project: 1,
            node: None,
            reader: false
        })
    );
    // l: into the details card's chat list; the table loses its cursor.
    st.details_collapsed = true;
    key(&mut st, &l, "l");
    assert!(st.chats && !st.details_collapsed);
    assert_eq!(scene(&l, &st).cursors(), ["first"]);
    key(&mut st, &l, "j");
    assert_eq!(scene(&l, &st).cursors(), ["second"]);
    assert_eq!(
        key(&mut st, &l, "r"),
        Some(Action::Open {
            project: 1,
            node: Some(4),
            reader: true
        })
    );
    // h (or esc) goes back to the table; esc then leaves the Hub.
    key(&mut st, &l, "h");
    assert_eq!(scene(&l, &st).cursors(), ["a"]);
    keys(&mut st, &l, &["l"]);
    assert_eq!(keys(&mut st, &l, &["escape", "escape"]), [Action::Close]);
    assert!(!st.chats);
}

#[test]
fn the_cursor_stays_on_its_workspace_when_rows_re_sort() {
    let mut l = live(vec![
        (project(1, "a", 0), turn(1, None, "x", NOW - MIN)),
        (project(2, "b", 0), turn(3, None, "y", NOW - 2 * MIN)),
    ]);
    let mut st = MenuState::default();
    key(&mut st, &l, "j");
    assert_eq!(scene(&l, &st).cursors(), ["b"]);
    // b becomes the most recent: it moves to the top and keeps the cursor.
    l.nodes.get_mut(&2).unwrap()[1].created_at = NOW;
    assert_eq!(names(&home_of(&l, &st)), ["b", "a"]);
    assert_eq!(scene(&l, &st).cursors(), ["b"]);
}

#[test]
fn filter_narrows_the_list_and_esc_clears_it() {
    let l = live(vec![
        (project(1, "alpha", 0), vec![]),
        (project(2, "beta", 0), vec![]),
    ]);
    let mut st = MenuState::default();
    keys(&mut st, &l, &["/", "b", "e", "x", "backspace", "enter"]);
    assert_eq!(st.filter, "be");
    assert_eq!(names(&home_of(&l, &st)), ["beta"]);
    // j / k move again once Enter ends typing; esc clears the filter, then leaves.
    assert_eq!(keys(&mut st, &l, &["escape"]), []);
    assert_eq!(names(&home_of(&l, &st)).len(), 2);
    assert_eq!(key(&mut st, &l, "escape"), Some(Action::Close));
}

#[test]
fn a_search_that_matches_a_chat_lists_its_workspace_and_counts_it() {
    let l = live(vec![
        (project(1, "pA", 0), turn(1, None, "branch gamma", NOW)),
        (project(2, "pB", 0), turn(3, None, "other", NOW)),
    ]);
    let mut st = MenuState::default();
    keys(&mut st, &l, &["/", "g", "a", "m", "enter"]);
    let sc = screen_of(&l, &st);
    let Main::Home(h) = &sc.main else { panic!() };
    // The Suggested card and the table agree, and so does the footer.
    assert_eq!(h.pickups.len(), 1);
    assert_eq!(names(h), ["pA"]);
    assert_eq!(sc.shell.status.position, "1 of 1");
}

#[test]
fn each_home_view_is_titled_by_its_sidebar_row() {
    let l = three();
    let mut st = MenuState::default();
    for (row, title) in [(0, "Home"), (1, "Starred"), (2, "Archive"), (3, "Trash")] {
        click(&mut st, &l, Click::Nav(row));
        // (Not `home_of`: an empty view has no cursor row, which `validate` counts.)
        let Some(Main::Home(h)) = scene(&l, &st).screen.map(|s| s.main) else {
            panic!()
        };
        assert_eq!(h.title, title);
    }
}

// ---- palette --------------------------------------------------------------------------------

#[test]
fn every_palette_command_does_something() {
    let l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    for (i, c) in COMMANDS.iter().enumerate() {
        // Start away from a screen command's target, so the move shows.
        let start = match c.cmd {
            Cmd::Screen(MenuScreen::Home) => MenuScreen::Inbox,
            _ => MenuScreen::Home,
        };
        let mut st = MenuState::new(start);
        key(&mut st, &l, ":");
        st.row = i;
        let before = st.clone();
        let act = key(&mut st, &l, "enter");
        // (Home's list keys change the sort or open a filter: `ui`.)
        let changed =
            st.screen != before.screen || st.layer == Layer::Settings || st.ui != before.ui;
        assert!(act.is_some() || changed, "{}", c.label);
        assert_ne!(st.layer, Layer::Palette, "{}", c.label);
    }
}

#[test]
fn palette_filters_runs_and_shows_only_real_commands() {
    let l = live(vec![(project(1, "p", 0), vec![])]);
    let mut st = MenuState::default();
    keys(&mut st, &l, &[":", "z", "o", "o", "m"]);
    let sc = scene(&l, &st);
    assert_eq!(sc.validate(), Ok(()));
    assert_eq!(sc.backdrop, Backdrop::Live);
    let Some(Overlay::Palette(p)) = &sc.overlay else {
        panic!()
    };
    let labels: Vec<_> = p
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .map(|r| r.label.as_str())
        .collect();
    assert_eq!(labels, ["Zoom in", "Zoom out", "Reset zoom"]);
    assert_eq!(p.matches, 3);
    // The screen behind has no cursor: the palette holds it.
    assert_eq!(sc.cursors(), ["Zoom in"]);
    keys(&mut st, &l, &["down"]);
    assert_eq!(key(&mut st, &l, "enter"), Some(Action::Run(&["-"])));
    assert_eq!(st.layer, Layer::None);
    // Nothing the daemon cannot do: no slash commands, attach, or the unbound `g b`.
    let all: Vec<&str> = COMMANDS.iter().map(|c| c.label).collect();
    for banned in ["/review", "Attach", "Browse files", "branch map", "Rerun"] {
        assert!(all.iter().all(|l| !l.contains(banned)), "{banned}");
    }
    assert!(COMMANDS.iter().all(|c| c.caps != ["g", "b"]));
}

#[test]
fn a_resolved_request_is_never_answered_by_a_key_meant_for_it() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    let mut second = req("r2", 1, 2, "Bash", json!({"command": "b"}));
    second.deadline_ms += 1;
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "a"})), second];
    // The palette's "Waiting on you" pins the request under the cursor.
    let mut st = MenuState::default();
    keys(&mut st, &l, &[":", "w", "a", "i", "t", "enter"]);
    assert_eq!(
        (st.screen, st.request.as_deref()),
        (MenuScreen::Inbox, Some("r1"))
    );
    // r1 times out before y lands: y answers nothing and pins r2, the one now shown.
    l.pending.remove(0);
    assert_eq!(key(&mut st, &l, "y"), None);
    assert!(st.held.is_empty());
    assert_eq!(st.request.as_deref(), Some("r2"));
    // A reason typed for r2 is dropped if r2 resolves before Enter.
    keys(&mut st, &l, &["N", "n", "o"]);
    l.pending.clear();
    l.pending
        .push(req("r3", 1, 2, "Bash", json!({"command": "c"})));
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert!(st.held.is_empty());
}

#[test]
fn changes_list_only_finished_edits() {
    let mut ns = turn(1, None, "go", NOW);
    ns[1].content.tools = vec![
        tool(
            "Edit",
            json!({"file_path": "/r/done.rs", "old_string": "a", "new_string": "b"}),
            Some("ok"),
        ),
        // The Write waiting for this approval: no result yet.
        tool(
            "Write",
            json!({"file_path": "/r/new.rs", "content": "x"}),
            None,
        ),
    ];
    let l = Live {
        pending: vec![req("r", 1, 2, "Write", json!({"file_path": "/r/new.rs"}))],
        ..live(vec![(project(1, "p", 0), ns)])
    };
    let s = screen_of(&l, &MenuState::new(MenuScreen::Inbox));
    let Some(Side::Request(r)) = s.side else {
        panic!()
    };
    let names: Vec<_> = r.changes.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["/r/done.rs"]);
}

// ---- settings -------------------------------------------------------------------------------

fn sheet(l: &Live, st: &MenuState) -> Settings {
    let sc = scene(l, st);
    assert_eq!(sc.validate(), Ok(()));
    match sc.overlay {
        Some(Overlay::Settings(s)) => *s,
        o => panic!("{o:?}"),
    }
}

fn set(key: &str, value: Value) -> Action {
    Action::Send(Call::SettingsSet {
        scope: "global".into(),
        key: key.into(),
        value,
    })
}

#[test]
fn settings_edit_the_timeout_and_the_model_only() {
    let mut l = live(vec![]);
    let mut st = MenuState {
        layer: Layer::Settings,
        ..MenuState::default()
    };
    let s = sheet(&l, &st);
    assert_eq!(
        (s.timeout.value, s.timeout.min, s.timeout.focused),
        (60, 1, true)
    );
    assert_eq!(s.model.as_ref().unwrap().value, "claude's default");
    assert!(!format!("{s:?}").contains("claude_bin"));
    // No invented data: misc-7's toggles, rules, per-tool timeouts and other pages are absent.
    assert!(s.toggles.is_empty() && s.always_allow.rows.is_empty());
    assert!(s.tool_timeouts.rows.is_empty() && s.when_passes.label.is_empty());
    assert_eq!(s.nav.len(), 1);
    assert_eq!(
        key(&mut st, &l, "l"),
        Some(set("permission_timeout_secs", json!(65)))
    );
    l.timeout_secs = Some(3);
    assert_eq!(
        key(&mut st, &l, "h"),
        Some(set("permission_timeout_secs", json!(1)))
    );
    l.timeout_secs = Some(TIMEOUT_MAX);
    assert_eq!(
        key(&mut st, &l, "l"),
        Some(set("permission_timeout_secs", json!(TIMEOUT_MAX)))
    );
    assert_eq!(sheet(&l, &st).timeout.max, TIMEOUT_MAX as u32);
    // The model: j, Enter, edit, Enter.
    l.model = Some("opus".into());
    keys(
        &mut st,
        &l,
        &[
            "j",
            "enter",
            "backspace",
            "backspace",
            "backspace",
            "backspace",
        ],
    );
    keys(&mut st, &l, &["h", "a", "i", "k", "u"]);
    let m = sheet(&l, &st).model.unwrap();
    assert!(m.editing && m.focused);
    assert_eq!(m.value, "haiku");
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(set("model", json!("haiku")))
    );
    // Clearing it sends null: claude's default.
    st.editing = Editing::Model;
    st.text.clear();
    assert_eq!(key(&mut st, &l, "enter"), Some(set("model", Value::Null)));
    // h / l on the model row change nothing; esc closes the sheet.
    assert_eq!(keys(&mut st, &l, &["h", "l", "escape"]), []);
    assert_eq!(st.layer, Layer::None);
}

#[test]
fn ctrl_m_in_the_palette_opens_the_model_field() {
    let l = Live {
        model: Some("sonnet".into()),
        ..live(vec![])
    };
    let mut st = MenuState::default();
    keys(&mut st, &l, &[":", "m", "o", "d", "e", "l", "enter"]);
    assert_eq!((st.layer, st.editing), (Layer::Settings, Editing::Model));
    assert_eq!(sheet(&l, &st).model.unwrap().value, "sonnet");
}

#[test]
fn fixture_scenes_are_untouched() {
    // The live additions are None / empty in every fixture.
    for n in ["menu-1", "menu-4", "misc-5", "misc-6", "misc-7"] {
        let sc = menu_fixtures::load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        assert_ne!(sc.backdrop, Backdrop::Live);
    }
    let Some(Overlay::Settings(s)) = menu_fixtures::load("misc-7").unwrap().overlay else {
        panic!()
    };
    assert!(s.model.is_none());
}

#[test]
fn the_bare_sheet_shows_the_two_live_rows() {
    // What the sheet falls back to if misc-7 does not load: valid, two rows, no sample data.
    let st = MenuState {
        layer: Layer::Settings,
        row: 1,
        ..MenuState::default()
    };
    let s = live_sheet(bare_settings(), &live(vec![]), &st);
    let sc = MenuScene {
        backdrop: Backdrop::Live,
        screen: None,
        overlay: Some(Overlay::Settings(Box::new(s.clone()))),
    };
    assert_eq!(sc.validate(), Ok(()));
    assert_eq!(sc.cursors(), ["Model"]);
    assert_eq!(s.timeout.value, 60);
    assert!(s.toggles.is_empty() && s.tool_timeouts.rows.is_empty());
    assert!(s.when_passes.label.is_empty());
}

// ---- mouse and UI-only controls ---------------------------------------------------------------

fn three() -> Live {
    live(vec![
        (project(1, "alpha", 0), turn(1, None, "a", NOW - 3 * MIN)),
        (project(2, "beta", 0), turn(3, None, "b", NOW - 2 * MIN)),
        (project(3, "gamma", 0), turn(5, None, "c", NOW - MIN)),
    ])
}

#[test]
fn clicking_a_column_sorts_and_the_same_column_again_reverses() {
    let l = three();
    let mut st = MenuState::default();
    assert_eq!(names(&home_of(&l, &st)), ["gamma", "beta", "alpha"]);
    click(&mut st, &l, Click::Ui(UiAction::Sort(0)));
    assert_eq!(names(&home_of(&l, &st)), ["alpha", "beta", "gamma"]);
    assert_eq!(home_of(&l, &st).table.sorted, 0);
    click(&mut st, &l, Click::Ui(UiAction::Sort(0)));
    assert_eq!(names(&home_of(&l, &st)), ["gamma", "beta", "alpha"]);
    assert!(!home_of(&l, &st).table.asc);
    // Back on Last active: newest first, the default.
    click(&mut st, &l, Click::Ui(UiAction::Sort(3)));
    assert_eq!(st.ui.sort, MenuUi::default().sort);
}

#[test]
fn status_filter_keeps_real_values_and_all_clears_it() {
    let mut l = three();
    l.pending
        .push(req("r1", 2, 3, "Bash", json!({"command": "ls"})));
    let mut st = MenuState::default();
    keys(&mut st, &l, &["f"]);
    assert!(st.ui.open.is_some());
    // The dropdown owns the keys: j moves its cursor, not the list.
    keys(&mut st, &l, &["j", "enter"]);
    assert_eq!(st.ui.filters[STATUS], 1);
    assert_eq!(names(&home_of(&l, &st)), ["beta"]);
    assert_eq!(
        home_of(&l, &st).filters[STATUS].label,
        "Status: Waiting on you"
    );
    keys(&mut st, &l, &["f", "k", "enter"]);
    assert_eq!(names(&home_of(&l, &st)).len(), 3);
    keys(&mut st, &l, &["f", "escape"]);
    assert_eq!(st.ui.open, None);
}

#[test]
fn a_click_on_a_row_moves_the_cursor_and_a_second_opens() {
    let l = three();
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::Row { col: 0, i: 2 }), None);
    assert_eq!(st.ws, Some(1));
    assert_eq!(
        click(&mut st, &l, Click::Row { col: 0, i: 2 }),
        Some(Action::Open {
            project: 1,
            node: None,
            reader: false
        })
    );
}

/// Tour v3: the inbox's Allow / Always / Deny buttons are clickable, through exactly the key's
/// path: the same held answer (same request id, decision, undo window) and the same toast.
#[test]
fn a_decision_click_holds_the_same_answer_as_its_key_and_only_in_the_inbox() {
    assert_eq!(KeyBtn::of("y"), Some(KeyBtn::Allow));
    assert_eq!(KeyBtn::of("a"), Some(KeyBtn::Always));
    assert_eq!(KeyBtn::of("n"), Some(KeyBtn::Deny));
    assert_eq!(KeyBtn::of("N"), None, "deny with a reason stays keys only");
    let mut l = three();
    l.pending
        .push(req("r1", 2, 3, "Bash", json!({"command": "ls"})));
    for (k, b) in [
        ("y", KeyBtn::Allow),
        ("a", KeyBtn::Always),
        ("n", KeyBtn::Deny),
    ] {
        let mut by_key = MenuState::new(MenuScreen::Inbox);
        pin(&mut by_key, &l);
        let mut by_click = by_key.clone();
        assert_eq!(key(&mut by_key, &l, k), None);
        assert_eq!(
            click(&mut by_click, &l, Click::Key(b)),
            None,
            "held, not sent"
        );
        assert_eq!(by_click.held.len(), 1);
        assert_eq!(by_click.held, by_key.held, "{k}");
        assert_eq!(by_click.toast, by_key.toast);
        // `u` takes a clicked answer back like a typed one.
        key(&mut by_click, &l, "u");
        assert!(by_click.held.is_empty());
    }
    // Off the inbox (or under the palette) a decision click does nothing.
    let mut st = MenuState::new(MenuScreen::Home);
    assert_eq!(click(&mut st, &l, Click::Key(KeyBtn::Always)), None);
    assert!(st.held.is_empty());
    let mut st = MenuState::new(MenuScreen::Inbox);
    pin(&mut st, &l);
    st.layer = Layer::Palette;
    click(&mut st, &l, Click::Key(KeyBtn::Allow));
    assert!(st.held.is_empty());
    // Other clicks on the inbox still never answer.
    let mut st = MenuState::new(MenuScreen::Inbox);
    pin(&mut st, &l);
    for c in [
        Click::Row { col: 0, i: 0 },
        Click::Ui(UiAction::Tab(1)),
        Click::Search,
    ] {
        assert!(!matches!(click(&mut st, &l, c), Some(Action::Send(_))));
    }
    assert!(st.held.is_empty());
}

#[test]
fn the_model_dropdown_picks_without_sending_and_the_slider_sends_once() {
    let l = three();
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Settings);
    assert_eq!(key(&mut st, &l, "m"), None);
    keys(&mut st, &l, &["j", "j", "enter"]);
    assert_eq!(st.ui.model, Some(2));
    let Overlay::Settings(s) = scene(&l, &st).overlay.unwrap() else {
        panic!()
    };
    assert_eq!(s.model.unwrap().value, "Sonnet 5.5");
    let a = click(&mut st, &l, Click::Timeout(90));
    assert_eq!(a, Some(set("permission_timeout_secs", json!(90))));
}

#[test]
fn slider_and_sheet_state() {
    assert_eq!(slider_value(0.5, 1, 601), 301);
    assert_eq!(slider_value(2., 1, 601), 601);
    assert_eq!(track_fraction(8., 0., 202., 202., 16.), 0.);
    assert_eq!(track_fraction(194., 0., 202., 202., 16.), 1.);
    let mut ui = SheetUi::default();
    ui.apply(SheetAction::Toggle(1));
    ui.apply(SheetAction::Toggle(1));
    assert!(ui.flipped.is_empty());
    ui.apply(SheetAction::DragTo(30));
    ui.apply(SheetAction::DragEnd);
    ui.scene_changed(30, 60);
    assert_eq!(ui.drag, None);
}

#[test]
fn sidebar_rows_route_home_workspaces_waiting_and_canvas() {
    let mut l = three();
    l.pending
        .push(req("r1", 2, 3, "Bash", json!({"command": "ls"})));
    let mut st = MenuState::default();
    // Waiting on you is pinned under the list, with its count as the badge.
    let sb = scene(&l, &st).screen.unwrap().shell.sidebar;
    assert_eq!(sb.nav.len(), 4, "Home, Starred, Archive, Trash");
    assert_eq!((sb.waiting.count, sb.waiting.alert), (Some(1), true));
    assert_eq!(sb.canvas_label, "Canvas");
    assert_eq!(click(&mut st, &l, Click::Waiting), None);
    assert_eq!(st.screen, MenuScreen::Inbox);
    // Nav(4) is the first workspace, after the four nav rows. Rewritten: one click used to only
    // put it under the cursor; a workspace row now switches to its canvas at once (the Hub keeps
    // it under the cursor for the next visit).
    let first = workspaces(&l)[0].p.id;
    assert_eq!(
        click(&mut st, &l, Click::Nav(4)),
        Some(Action::Open {
            project: first,
            node: None,
            reader: false
        })
    );
    assert_eq!(st.screen, MenuScreen::Home);
    assert_eq!(st.ws, Some(first));
    assert!(st.chats, "its chat list has the cursor");
    assert_eq!(click(&mut st, &l, Click::Nav(0)), None);
    assert_eq!(st.screen, MenuScreen::Home);
    // Starred is a Home view.
    assert_eq!(click(&mut st, &l, Click::Nav(1)), None);
    assert_eq!(
        (st.screen, st.home_view),
        (MenuScreen::Home, HomeView::Starred)
    );
    click(&mut st, &l, Click::Nav(0));
    assert_eq!(st.home_view, HomeView::All);
    assert_eq!(click(&mut st, &l, Click::Canvas), Some(Action::Close));
}

#[test]
fn i_and_the_chevron_collapse_the_details_only_where_a_side_card_can() {
    let l = three();
    let mut st = MenuState::default();
    let open = |st: &MenuState| scene(&l, st).screen.unwrap().side_open;
    assert!(open(&st));
    assert_eq!(key(&mut st, &l, "i"), None);
    assert!(!open(&st));
    assert_eq!(click(&mut st, &l, Click::Details), None);
    assert!(open(&st));
    // Typing `i` into the filter is text.
    keys(&mut st, &l, &["/", "i"]);
    assert!(open(&st) && st.filter == "i");
    // Not a screen with a collapsible card (the inbox's request pane): the key does nothing.
    st.filter.clear();
    st.editing = Editing::None;
    go(&mut st, MenuScreen::Inbox);
    assert_eq!(key(&mut st, &l, "i"), None);
    assert!(!st.details_collapsed);
}

#[test]
fn b_and_the_chevron_collapse_the_sidebar() {
    let l = three();
    let mut st = MenuState::default();
    let collapsed = |st: &MenuState| scene(&l, st).screen.unwrap().shell.sidebar.collapsed;
    assert!(!collapsed(&st));
    assert_eq!(key(&mut st, &l, "b"), None);
    assert!(collapsed(&st));
    assert_eq!(click(&mut st, &l, Click::Sidebar), None);
    assert!(!collapsed(&st));
    // Typing `b` into the filter is text, not the toggle.
    keys(&mut st, &l, &["/", "b"]);
    assert!(!collapsed(&st) && st.filter == "b");
}

// ---- star, collection, archive, trash (run5-ports item 4) --------------------------------------

fn update(
    a: &Action,
) -> (
    &ProjectId,
    &Option<bool>,
    &Option<String>,
    &Option<ItemState>,
) {
    // An undoable Hub action: its redo is the update.
    match a {
        Action::Do { redo, .. } => match &redo[..] {
            [
                Call::ProjectUpdate {
                    project_id,
                    starred,
                    collection,
                    state,
                },
            ] => (project_id, starred, collection, state),
            r => panic!("{r:?}"),
        },
        a => panic!("{a:?}"),
    }
}

/// The undo calls of an [`Action::Do`].
fn undo_of(a: &Action) -> &[Call] {
    match a {
        Action::Do { undo, .. } => undo,
        a => panic!("{a:?}"),
    }
}

#[test]
fn star_archive_and_trash_ask_the_daemon_and_pressing_again_restores() {
    let mut l = live(vec![
        (project(1, "alpha", 0), turn(1, None, "a", NOW - MIN)),
        (project(2, "beta", 0), turn(3, None, "b", NOW - 2 * MIN)),
    ]);
    let mut st = MenuState::default();
    let a = keys(&mut st, &l, &["*"]);
    assert_eq!(update(&a[0]), (&1, &Some(true), &None, &None));
    let a = keys(&mut st, &l, &["z"]);
    assert_eq!(
        update(&a[0]),
        (&1, &None, &None, &Some(ItemState::Archived))
    );
    // V010-SPEC 9: `dd` trashes (was `D`); one `d` alone does nothing.
    assert!(keys(&mut st, &l, &["d", "j"]).is_empty());
    keys(&mut st, &l, &["k"]);
    let a = keys(&mut st, &l, &["d", "d"]);
    assert_eq!(update(&a[0]), (&1, &None, &None, &Some(ItemState::Trashed)));
    // The daemon's answer: alpha is starred and trashed. Home hides it; Trash lists it and
    // Enter there restores it.
    l.projects[0].starred = true;
    l.projects[0].state = ItemState::Trashed;
    assert_eq!(names(&home_of(&l, &st)), ["beta"]);
    keys(&mut st, &l, &["v", "v", "v"]);
    assert_eq!(st.home_view, HomeView::Trash);
    assert_eq!(names(&home_of(&l, &st)), ["★ alpha"]);
    let a = keys(&mut st, &l, &["enter"]);
    assert_eq!(update(&a[0]), (&1, &None, &None, &Some(ItemState::Active)));
    // Back to Home, then Starred lists the starred workspace once it is restored.
    keys(&mut st, &l, &["v"]);
    assert_eq!(st.home_view, HomeView::All);
    l.projects[0].state = ItemState::Active;
    keys(&mut st, &l, &["v"]);
    assert_eq!(st.home_view, HomeView::Starred);
    assert_eq!(names(&home_of(&l, &st)), ["★ alpha"]);
}

#[test]
fn the_sidebar_counts_starred_archived_and_trashed_workspaces() {
    let mut l = live(vec![
        (project(1, "a", 0), turn(1, None, "a", NOW)),
        (project(2, "b", 0), turn(3, None, "b", NOW)),
        (project(3, "c", 0), turn(5, None, "c", NOW)),
    ]);
    l.projects[0].starred = true;
    l.projects[1].state = ItemState::Archived;
    l.projects[2].state = ItemState::Trashed;
    let sc = screen_of(&l, &MenuState::default());
    let nav: Vec<_> = sc
        .shell
        .sidebar
        .nav
        .iter()
        .map(|r| (r.label.as_str(), r.count, r.current))
        .collect();
    assert_eq!(
        nav,
        [
            ("Home", None, true),
            ("Starred", Some(1), false),
            ("Archive", Some(1), false),
            ("Trash", Some(1), false)
        ]
    );
    // Only active workspaces are listed in the sidebar's workspace rows.
    assert_eq!(sc.shell.sidebar.collections.len(), 1);
}

#[test]
fn m_types_a_collection_and_the_table_shows_it() {
    let mut l = live(vec![(project(1, "alpha", 0), turn(1, None, "a", NOW))]);
    let mut st = MenuState::default();
    keys(&mut st, &l, &["m"]);
    assert_eq!(st.editing, Editing::Collection);
    let a = keys(&mut st, &l, &["W", "o", "r", "k", "enter"]);
    assert_eq!(update(&a[0]), (&1, &None, &Some("Work".into()), &None));
    // Esc cancels.
    keys(&mut st, &l, &["m", "x", "escape"]);
    assert_eq!(st.editing, Editing::None);
    l.projects[0].collection = Some("Work".into());
    let row = home_of(&l, &st)
        .table
        .rows()
        .next()
        .unwrap()
        .collection
        .clone();
    assert_eq!(row, "Work");
}

#[test]
fn in_the_chat_list_the_keys_act_on_the_chat() {
    // Chat 1 -> 2 -> 3 -> 4, and a branch 5 -> 6 off reply 2.
    let mut ns = turn(1, None, "root chat", NOW - 5 * MIN);
    ns.extend(turn(3, Some(2), "next", NOW - 4 * MIN));
    ns.extend([
        user(5, Some(2), "side", NOW - MIN),
        reply(6, 5, "ok", NOW - MIN),
    ]);
    let mut l = live(vec![(project(1, "p", 0), ns)]);
    let mut st = MenuState::default();
    // `l` puts the cursor on the chat (branches are not listed).
    let a = keys(&mut st, &l, &["l", "d", "d"]);
    match &a[..] {
        [Action::Do { label, undo, redo }] => {
            assert_eq!(label, "trash root chat");
            // Trashing a chat also closes it on the canvas; the undo reopens it.
            match &redo[..] {
                [
                    Call::ChatUpdate {
                        node_id: 1,
                        by: Author::Owner,
                        state: Some(ItemState::Trashed),
                        ..
                    },
                    Call::ChatCanvas {
                        node_id: 1,
                        off_canvas: true,
                    },
                ] => {}
                r => panic!("{r:?}"),
            }
            match &undo[..] {
                [
                    Call::ChatUpdate {
                        state: Some(ItemState::Active),
                        starred: None,
                        ..
                    },
                    Call::ChatCanvas {
                        off_canvas: false, ..
                    },
                ] => {}
                u => panic!("{u:?}"),
            }
        }
        a => panic!("{a:?}"),
    }
    // Stored flags show in the row, and the stored title replaces the first message.
    l.nodes.get_mut(&1).unwrap()[0].content.state = ItemState::Trashed;
    l.nodes.get_mut(&1).unwrap()[0].content.title = Some("Parser work".into());
    let w = card_of(&l, &st);
    assert_eq!(w.recent.len(), 1, "the branch is not a chat");
    let row = &w.recent[0];
    assert_eq!(
        (row.name.as_str(), row.right.as_str()),
        ("Parser work", "trashed")
    );
    // Restoring a trashed (so closed) chat puts it back on the canvas too; undo closes it.
    l.nodes.get_mut(&1).unwrap()[0].content.off_canvas = true;
    match &keys(&mut st, &l, &["d", "d"])[..] {
        [Action::Do { label, undo, redo }] => {
            assert_eq!(label, "restore Parser work");
            assert!(redo.contains(&Call::ChatCanvas {
                node_id: 1,
                off_canvas: false
            }));
            assert!(undo.contains(&Call::ChatCanvas {
                node_id: 1,
                off_canvas: true
            }));
        }
        a => panic!("{a:?}"),
    }
}

#[test]
fn trashing_a_chat_whose_branch_runs_cancels_its_turn_first() {
    // Chat 1 -> 2, branch 3 -> 4 off reply 2 is still streaming.
    let mut ns = turn(1, None, "root chat", NOW - 5 * MIN);
    ns.extend([user(3, Some(2), "side", NOW - MIN), {
        let mut r = reply(4, 3, "", NOW - MIN);
        r.status = NodeStatus::Streaming;
        r
    }]);
    let l = live(vec![(project(1, "p", 0), ns)]);
    let mut st = MenuState::default();
    match &keys(&mut st, &l, &["l", "d", "d"])[..] {
        [Action::Do { redo, undo, .. }] => {
            assert_eq!(redo[0], Call::TurnCancel { node_id: Some(1) });
            assert!(!undo.iter().any(|c| matches!(c, Call::TurnCancel { .. })));
        }
        a => panic!("{a:?}"),
    }
}

// ---- Hub undo (V010-SPEC 3) -------------------------------------------------------------------

#[test]
fn hub_actions_carry_their_undo_and_u_ctrl_r_ask_the_stack() {
    let mut l = live(vec![(project(1, "alpha", 0), turn(1, None, "a", NOW))]);
    l.projects[0].collection = Some("Work".into());
    let mut st = MenuState::default();
    let ws = |starred, collection, state| Call::ProjectUpdate {
        project_id: 1,
        starred,
        collection,
        state,
    };
    let a = keys(&mut st, &l, &["*"]);
    assert_eq!(undo_of(&a[0]), [ws(Some(false), None, None)]);
    let a = keys(&mut st, &l, &["z"]);
    assert_eq!(undo_of(&a[0]), [ws(None, None, Some(ItemState::Active))]);
    // The collection move puts the old collection back; the same text is no action.
    let a = keys(
        &mut st,
        &l,
        &["m", "backspace", "backspace", "backspace", "backspace"],
    );
    assert!(a.is_empty());
    let a = keys(&mut st, &l, &["H", "o", "m", "e", "enter"]);
    assert_eq!(undo_of(&a[0]), [ws(None, Some("Work".into()), None)]);
    assert_eq!(keys(&mut st, &l, &["m", "enter"]), []);
    // u / ctrl-r outside a text field go to the Hub's stack; inside one they are text.
    assert_eq!(
        keys(&mut st, &l, &["u", "ctrl-r"]),
        [Action::Undo, Action::Redo]
    );
    keys(&mut st, &l, &["/", "u"]);
    assert_eq!(st.filter, "u");
}

#[test]
fn the_model_keeps_the_hub_stack_and_shows_what_it_undid() {
    use crate::state::{Model, View};
    let mut m = Model::new("/home/me");
    m.on_connected();
    m.view = View::Menu;
    let redo = vec![Call::ProjectUpdate {
        project_id: 1,
        starred: Some(true),
        collection: None,
        state: None,
    }];
    let undo = vec![Call::ProjectUpdate {
        project_id: 1,
        starred: Some(false),
        collection: None,
        state: None,
    }];
    let sent = m.perform(Action::Do {
        label: "star alpha".into(),
        undo: undo.clone(),
        redo: redo.clone(),
    });
    assert_eq!(sent, redo);
    assert_eq!(m.perform(Action::Undo), undo);
    assert_eq!(m.menu.toast.as_deref(), Some("undid star alpha"));
    assert_eq!(m.perform(Action::Redo), redo);
    assert_eq!(m.perform(Action::Redo), Vec::<Call>::new());
    assert_eq!(m.menu.toast.as_deref(), Some("nothing to redo"));
}

#[test]
fn new_workspace_is_the_folder_picker() {
    // The New button (and the Workspaces "+") and the palette row replay ctrl-o, which the view
    // turns into the picker. New keeps the Hub open, like ctrl-o pressed in the Hub.
    let l = live(vec![]);
    let mut st = MenuState::default();
    let a = click(&mut st, &l, Click::New).unwrap();
    assert_eq!(a, Action::PickFolder);
    let mut m = crate::state::Model::new("/home/me");
    m.on_connected();
    m.view = crate::state::View::Menu;
    assert!(m.perform(a).is_empty());
    assert_eq!(m.replay, ["ctrl-o"]);
    assert_eq!(m.view, crate::state::View::Menu);
    let found = matching("new workspace");
    assert_eq!(found[0].0.cmd, Cmd::Canvas(&["ctrl-o"]));
}

#[test]
fn inbox_chips_filter_the_list_and_say_what_is_empty() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    l.pending = vec![
        req("a", 1, 2, "Bash", json!({"command": "make"})),
        req("b", 1, 2, "Edit", json!({"file_path": "/x"})),
    ];
    let mut st = MenuState::new(MenuScreen::Inbox);
    fn inbox(l: &Live, st: &MenuState) -> Inbox {
        // (`scene`, not `screen_of`: an emptied list has no cursor to validate.)
        match scene(l, st).screen.unwrap().main {
            Main::Inbox(i) => i,
            m => panic!("{m:?}"),
        }
    }
    let i = inbox(&l, &st);
    let chips: Vec<_> = i
        .filters
        .iter()
        .map(|c| (c.label.as_str(), c.count, c.selected))
        .collect();
    assert_eq!(
        chips,
        [
            ("All", Some(2), true),
            ("Commands", Some(1), false),
            ("Edits", Some(1), false)
        ]
    );
    // Edits: only the edit is listed, and the cursor follows it.
    click(&mut st, &l, Click::Chip(2));
    let i = inbox(&l, &st);
    assert_eq!(i.pending.len(), 1);
    assert_eq!(i.pending[0].command, "Edit /x");
    assert_eq!(st.request.as_deref(), Some("b"));
    assert!(scene(&l, &st).validate().is_ok());
    // The edit is answered elsewhere: its chip stays chosen and says why the list is empty.
    l.pending.truncate(1);
    let i = inbox(&l, &st);
    assert_eq!(
        i.empty,
        Some((
            "No edits waiting".into(),
            "1 other request is waiting under All.".into()
        ))
    );
    click(&mut st, &l, Click::Chip(0));
    assert_eq!(inbox(&l, &st).empty, None);
}

#[test]
fn decided_today_lists_the_last_day_collapsed_and_earlier_in_this_chat() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    let done = |id: &str, outcome, reason: &str, at| DecidedPermission {
        request: req(id, 1, 2, "Bash", json!({"command": id})),
        outcome,
        reason: reason.into(),
        resolved_at: at,
    };
    l.decided = vec![
        done(
            "ls",
            PermissionOutcome::Allowed,
            "allowed always",
            NOW - 4 * MIN,
        ),
        done(
            "rm",
            PermissionOutcome::TimedOut,
            "timed out",
            NOW - 60 * MIN,
        ),
        done(
            "old",
            PermissionOutcome::Denied,
            "denied",
            NOW - 25 * 60 * MIN,
        ),
    ];
    l.pending = vec![req("p", 1, 2, "Bash", json!({"command": "make"}))];
    let mut st = MenuState::new(MenuScreen::Inbox);
    let s = screen_of(&l, &st);
    let Main::Inbox(i) = &s.main else { panic!() };
    let rows: Vec<_> = i
        .decided
        .iter()
        .map(|d| {
            (
                d.verdict,
                d.word.as_str(),
                d.command.as_str(),
                d.time.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (Verdict::Rule, "Allowed always", "ls", "4 min"),
            (Verdict::Denied, "Timed out, denied", "rm", "1 h"),
        ]
    );
    assert_eq!(i.decided[0].workspace.as_deref(), Some("p"));
    assert!(!i.decided_open, "collapsed until clicked");
    click(&mut st, &l, Click::Decided);
    assert!(st.decided_open);
    // The request pane lists this chat's earlier decisions (all of them, any day).
    let Some(Side::Request(r)) = &s.side else {
        panic!()
    };
    assert_eq!(r.earlier.len(), 3);
    assert_eq!(r.earlier_head.count, Some(3));
    assert_eq!(r.earlier[0].workspace, None);
}

#[test]
fn an_inbox_answer_waits_five_ticks_and_u_takes_it_back() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    let mut late = req("r2", 1, 2, "Bash", json!({"command": "b"}));
    late.deadline_ms = NOW + 60_000;
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "a"})), late];
    let mut st = MenuState::new(MenuScreen::Inbox);
    pin(&mut st, &l);
    key(&mut st, &l, "y");
    // Decided at once in the Hub: off the pending list, first in Decided today.
    let Main::Inbox(i) = screen_of(&l, &st).main else {
        panic!()
    };
    assert_eq!(i.pending.len(), 1);
    assert_eq!(
        (i.decided[0].word.as_str(), i.decided[0].time.as_str()),
        ("Allowed once", "u undo")
    );
    assert_eq!(st.toast.as_deref(), Some("Allowed once: a, u undoes"));
    // u takes it back (nothing sent), ctrl-r holds it again, u again drops it.
    assert_eq!(key(&mut st, &l, "u"), None);
    assert!(st.held.is_empty());
    assert_eq!(
        st.request.as_deref(),
        Some("r1"),
        "the cursor is back on it"
    );
    assert_eq!(st.toast.as_deref(), Some("undid allowed once: a"));
    assert_eq!(key(&mut st, &l, "ctrl-r"), None);
    assert_eq!(st.held.len(), 1);
    // Four ticks hold it, the fifth sends it.
    let now = NOW;
    for _ in 0..4 {
        assert!(due(&mut st, &l.pending, now).is_empty());
    }
    let sent = due(&mut st, &l.pending, now);
    assert!(
        matches!(&sent[..], [Call::PermissionRespond { request_id, decision: Decision::Allow, .. }] if request_id == "r1")
    );
    assert!(st.held.is_empty());
    // With nothing held, u / ctrl-r go to the Hub's stack.
    assert_eq!(
        keys(&mut st, &l, &["u", "ctrl-r"]),
        [Action::Undo, Action::Redo]
    );
    // A request near its deadline goes at once; one resolved elsewhere is dropped.
    st.request = Some("r2".into());
    key(&mut st, &l, "n");
    assert_eq!(due(&mut st, &l.pending, NOW + 58_500).len(), 1);
    st.request = Some("r2".into());
    key(&mut st, &l, "n");
    assert!(due(&mut st, &[], NOW).is_empty());
    assert!(st.held.is_empty());
}

#[test]
fn search_filters_the_suggested_cards_and_names_the_list() {
    let l = live(vec![
        (
            project(1, "alpha", 0),
            turn(1, None, "parser bug", NOW - MIN),
        ),
        (project(2, "beta", 0), turn(3, None, "docs", NOW - 2 * MIN)),
    ]);
    let mut st = MenuState::default();
    assert_eq!(
        screen_of(&l, &st).shell.top.search_placeholder,
        "Search Home"
    );
    // (`scene`, not `home_of`: a chat-title filter empties the table, so no cursor.)
    let titles = |st: &MenuState| -> Vec<String> {
        match scene(&l, st).screen.unwrap().main {
            Main::Home(h) => h.pickups.iter().map(|p| p.title.clone()).collect(),
            m => panic!("{m:?}"),
        }
    };
    // By chat title...
    keys(&mut st, &l, &["/", "p", "a", "r", "s"]);
    assert_eq!(titles(&st), ["parser bug"]);
    // ...and by workspace name.
    keys(&mut st, &l, &["escape", "/", "b", "e", "t"]);
    assert_eq!(titles(&st), ["docs"]);
    st.filter.clear();
    st.editing = Editing::None;
    st.home_view = HomeView::Trash;
    assert_eq!(
        scene(&l, &st).screen.unwrap().shell.top.search_placeholder,
        "Search Trash"
    );
}

#[test]
fn after_dd_the_cursor_goes_to_the_next_row_not_the_first() {
    let mut l = live(vec![
        (project(1, "a", 0), vec![]),
        (project(2, "b", 1), vec![]),
        (project(3, "c", 2), vec![]),
    ]);
    let mut st = MenuState::default();
    keys(&mut st, &l, &["j"]);
    let middle = card_of(&l, &st).title;
    keys(&mut st, &l, &["j"]);
    let next = card_of(&l, &st).title;
    keys(&mut st, &l, &["k", "d", "d"]);
    // The daemon's answer: the middle workspace is trashed and leaves the list.
    let p = l.projects.iter_mut().find(|p| p.name == middle).unwrap();
    p.state = ItemState::Trashed;
    assert_eq!(card_of(&l, &st).title, next);
}

#[test]
fn a_click_cancels_a_pending_d() {
    let l = three();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["d"]);
    click(&mut st, &l, Click::Ui(UiAction::Sort(0)));
    assert!(
        keys(&mut st, &l, &["d"]).is_empty(),
        "one d after a click trashes nothing"
    );
}
