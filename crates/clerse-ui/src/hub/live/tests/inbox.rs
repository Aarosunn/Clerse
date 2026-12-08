use super::*;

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

#[test]
fn a_resolved_request_is_never_answered_by_a_key_meant_for_it() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    let mut second = req("r2", 1, 2, "Bash", json!({"command": "b"}));
    second.deadline_ms += 1;
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "a"})), second];
    // The sidebar's "Waiting on you" pins the request under the cursor. (Moved from the palette
    // tests, which went with the palette in H1: the palette's "Waiting on you" did the same.)
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Waiting);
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
