use super::*;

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
        key(&mut st, &l, "c"),
        Some(Action::Open {
            project: 1,
            node: Some(4),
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

/// The Hub has no command palette (menu.js: "ctrl k and : open nothing"): both keys leave the
/// Hub as it was, on Home and in the inbox.
#[test]
fn ctrl_k_and_colon_do_nothing_in_the_hub() {
    let l = three();
    for screen in [MenuScreen::Home, MenuScreen::Inbox] {
        let mut st = MenuState::new(screen);
        key(&mut st, &l, "j");
        let before = st.clone();
        for k in ["ctrl-k", ":"] {
            assert_eq!(key(&mut st, &l, k), None, "{k}");
            assert_eq!(st, before, "{k}");
            assert_eq!(scene(&l, &st).overlay, None, "{k}");
        }
    }
}
