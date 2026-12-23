use super::*;

// ---- navigation -----------------------------------------------------------------------------

#[test]
fn j_k_enter_and_c_walk_and_open_workspaces() {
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
    let open = Some(Action::Open {
        project: 1,
        node: None,
    });
    assert_eq!(key(&mut st, &l, "enter"), open);
    assert_eq!(key(&mut st, &l, "c"), open);
    // h and l no longer walk into a chat list (the details card went in H1): nothing moves.
    for k in ["l", "right", "h", "left"] {
        assert_eq!(key(&mut st, &l, k), None, "{k}");
        assert_eq!(scene(&l, &st).cursors(), ["a"], "{k}");
    }
    // (H3: Esc no longer leaves the Hub; `esc_closes_the_filter_then_does_nothing` has it.)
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

/// `/` opens the filter in the top bar; it keeps the canvases whose name, or the title of one of
/// their chats, holds the text, any case. (How the box shows it, typing or not:
/// `the_search_box_names_the_location_until_the_filter_opens`.)
#[test]
fn the_filter_keeps_canvases_whose_name_or_chat_holds_its_text() {
    let l = live(vec![
        (project(1, "alpha", 0), turn(1, None, "beta notes", NOW)),
        (project(2, "Beta", 0), vec![]),
        (project(3, "gamma", 0), vec![]),
    ]);
    let mut st = MenuState::default();
    keys(&mut st, &l, &["/", "E", "T", "x", "backspace"]);
    assert_eq!(st.filter.as_deref(), Some("ET"));
    let sc = screen_of(&l, &st);
    let h = &sc.main;
    assert_eq!(names(h), ["alpha", "Beta"], "alpha by its chat");
    // The head and the status bar count what is shown.
    assert_eq!(h.table_head.count, Some(2));
    assert_eq!(sc.shell.status.position, "1 of 2");
    keys(&mut st, &l, &["a", " ", "N"]);
    assert_eq!(names(&home_of(&l, &st)), ["alpha"]);
}

#[test]
fn backspace_in_the_filter_takes_a_whole_character() {
    let l = live(vec![(project(1, "alpha", 0), vec![])]);
    let mut st = MenuState::default();
    let family = "👨‍👩‍👧";
    keys(&mut st, &l, &["/", "a", family, "backspace"]);
    assert_eq!(st.filter.as_deref(), Some("a"));
}

/// A canvas the filter found by a chat's title opens at that chat, the newest of several; one
/// found by its name, or without a filter, where one was last.
#[test]
fn a_canvas_found_by_a_chat_opens_at_that_chat() {
    let mut ns = turn(1, None, "dark mode", NOW - 9 * MIN);
    ns.extend(turn(3, None, "Dark mode again", NOW - 5 * MIN));
    ns.extend(turn(5, None, "tests", NOW));
    let l = live(vec![(project(1, "alpha", 0), ns)]);
    let opened = |typed: &[&str]| {
        let mut st = MenuState::default();
        keys(&mut st, &l, typed);
        match key(&mut st, &l, "enter") {
            Some(Action::Open { project: 1, node }) => node,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(opened(&["/", "d", "a", "r", "k", "down"]), Some(4));
    assert_eq!(opened(&["/", "t", "e", "s", "down"]), Some(6));
    assert_eq!(opened(&["/", "a", "l", "p", "down"]), None);
    assert_eq!(opened(&["/", "down"]), None);
    assert_eq!(opened(&[]), None);
}

/// Esc takes back one thing at a time and never leaves the Hub (menu.js "v0: Esc
/// never leaves the Hub list"). In the field it clears and closes the filter; on the list it
/// closes an open filter (after range, marks and cut, H4a), then does nothing. Enter or Down
/// in the field hands the keys back with the text kept. Tab still leaves.
#[test]
fn esc_closes_the_filter_then_does_nothing() {
    let l = three();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["/", "b"]);
    assert_eq!(keys(&mut st, &l, &["escape"]), []);
    assert_eq!((st.editing, st.filter.clone()), (Editing::None, None));
    keys(&mut st, &l, &["/", "b", "down"]);
    assert_eq!(
        (st.editing, st.filter.as_deref()),
        (Editing::None, Some("b"))
    );
    assert_eq!(names(&home_of(&l, &st)), ["beta"]);
    assert_eq!(keys(&mut st, &l, &["escape"]), []);
    assert_eq!(st.filter, None);
    assert_eq!(names(&home_of(&l, &st)).len(), 3);
    // An open but empty filter closes the same way.
    keys(&mut st, &l, &["/", "enter", "escape"]);
    assert_eq!(st.filter, None);
    let before = st.clone();
    assert_eq!(keys(&mut st, &l, &["escape"]), []);
    assert_eq!(st, before);
    assert_eq!(keys(&mut st, &l, &["tab"]), [Action::Close]);
}

/// `/` always starts an empty filter (menu.js resets `S.search`); a click on the box opens it
/// keeping what was typed. Going to another location, or reopening the Hub, closes it.
#[test]
fn slash_starts_afresh_a_click_keeps_the_text_and_a_new_location_closes_it() {
    let l = three();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["/", "a", "enter"]);
    click(&mut st, &l, Click::Search);
    assert_eq!(
        (st.editing, st.filter.as_deref()),
        (Editing::Filter, Some("a"))
    );
    keys(&mut st, &l, &["enter", "/"]);
    assert_eq!(
        (st.editing, st.filter.as_deref()),
        (Editing::Filter, Some(""))
    );
    keys(&mut st, &l, &["escape"]);
    click(&mut st, &l, Click::Search);
    assert_eq!(st.filter.as_deref(), Some(""));
    keys(&mut st, &l, &["g", "enter"]);
    click(&mut st, &l, Click::Nav(1));
    assert_eq!(st.filter, None);
    keys(&mut st, &l, &["/", "g"]);
    st.opened();
    assert_eq!((st.editing, st.filter.clone()), (Editing::None, None));
}

#[test]
fn each_home_view_is_titled_by_its_sidebar_row() {
    let l = three();
    let mut st = MenuState::default();
    for (row, title) in [(0, "Recent"), (1, "Archive")] {
        click(&mut st, &l, Click::Nav(row));
        assert_eq!(home_of(&l, &st).title, title);
    }
}

/// The Hub has no command palette (menu.js: "ctrl k and : open nothing"): both keys leave the
/// Hub as it was, on the list and over Waiting.
#[test]
fn ctrl_k_and_colon_do_nothing_in_the_hub() {
    let l = three();
    for waiting in [false, true] {
        let mut st = MenuState::default();
        if waiting {
            click(&mut st, &l, Click::Waiting);
        }
        key(&mut st, &l, "j");
        let before = st.clone();
        let overlay = scene(&l, &st).overlay;
        for k in ["ctrl-k", ":"] {
            assert_eq!(key(&mut st, &l, k), None, "{k}");
            assert_eq!(st, before, "{k}");
            assert_eq!(scene(&l, &st).overlay, overlay, "{k}");
        }
    }
}
