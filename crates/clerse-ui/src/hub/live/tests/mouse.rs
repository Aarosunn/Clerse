use super::*;

// ---- mouse and UI-only controls ---------------------------------------------------------------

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
fn a_click_on_a_row_moves_the_cursor_and_a_second_opens() {
    let l = three();
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::Row(2)), None);
    assert_eq!(st.ws, Some(1));
    assert_eq!(
        click(&mut st, &l, Click::Row(2)),
        Some(Action::Open {
            project: 1,
            node: None,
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
    // Off the inbox (or under the settings sheet) a decision click does nothing.
    let mut st = MenuState::new(MenuScreen::Home);
    assert_eq!(click(&mut st, &l, Click::Key(KeyBtn::Always)), None);
    assert!(st.held.is_empty());
    let mut st = MenuState::new(MenuScreen::Inbox);
    pin(&mut st, &l);
    st.layer = Layer::Settings;
    click(&mut st, &l, Click::Key(KeyBtn::Allow));
    assert!(st.held.is_empty());
    // Other clicks on the inbox still never answer.
    let mut st = MenuState::new(MenuScreen::Inbox);
    pin(&mut st, &l);
    for c in [Click::Row(0), Click::Ui(UiAction::Sort(0)), Click::Search] {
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
    let Some(Overlay::Settings(s)) = scene(&l, &st).overlay else {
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

/// Rewritten (H2b): the sidebar lists collections, not workspaces, so no row opens a workspace;
/// `Nav` past Recent and Archive is nothing. The Canvas row needs a canvas to go back to.
#[test]
fn sidebar_rows_route_home_waiting_and_canvas() {
    let mut l = three();
    l.canvas = Some(1);
    l.pending
        .push(req("r1", 2, 3, "Bash", json!({"command": "ls"})));
    let mut st = MenuState::default();
    // Waiting is pinned under the list, with its count as the badge.
    let sb = scene(&l, &st).screen.unwrap().shell.sidebar;
    assert_eq!(sb.nav.len(), 2, "Recent, Archive");
    assert_eq!((sb.waiting.count, sb.waiting.alert), (Some(1), true));
    assert_eq!(sb.canvas_label, "Canvas");
    assert_eq!(click(&mut st, &l, Click::Waiting), None);
    assert_eq!(st.screen, MenuScreen::Inbox);
    assert_eq!(click(&mut st, &l, Click::Nav(2)), None);
    assert_eq!(st.screen, MenuScreen::Inbox, "no third nav row");
    assert_eq!(click(&mut st, &l, Click::Nav(0)), None);
    assert_eq!(st.screen, MenuScreen::Home);
    // Archive is a Home view.
    assert_eq!(click(&mut st, &l, Click::Nav(1)), None);
    assert_eq!(
        (st.screen, st.home_view),
        (MenuScreen::Home, HomeView::Archive)
    );
    click(&mut st, &l, Click::Nav(0));
    assert_eq!(st.home_view, HomeView::Recent);
    assert_eq!(click(&mut st, &l, Click::Canvas), Some(Action::Close));
}

/// Rewritten (H2b): the toggle key is `[` (menu.js), not `b`.
#[test]
fn bracket_and_the_chevron_collapse_the_sidebar() {
    let l = three();
    let mut st = MenuState::default();
    let collapsed = |st: &MenuState| scene(&l, st).screen.unwrap().shell.sidebar.collapsed;
    assert!(!collapsed(&st));
    assert_eq!(key(&mut st, &l, "["), None);
    assert!(collapsed(&st));
    assert_eq!(click(&mut st, &l, Click::Sidebar), None);
    assert!(!collapsed(&st));
    // Typing `[` into the filter is text, not the toggle.
    keys(&mut st, &l, &["/", "["]);
    assert!(!collapsed(&st) && st.filter == "[");
    // H2b review: over the inbox `[` does nothing (menu.js: only with no overlay, and the inbox
    // is one there), like ctrl-h.
    let mut st = MenuState::new(MenuScreen::Inbox);
    assert_eq!(key(&mut st, &l, "["), None);
    assert!(!st.sidebar_collapsed);
}

// ---- archive (`dd`; H1 cut star and trash) ----------------------------------------------------

fn update(a: &Action) -> (&ProjectId, &Option<CollectionId>, &Option<ItemState>) {
    // An undoable Hub action: its redo is the update.
    match a {
        Action::Do { redo, .. } => match &redo[..] {
            [
                Call::ProjectUpdate {
                    project_id,
                    collection_id,
                    state,
                },
            ] => (project_id, collection_id, state),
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
fn dd_archives_in_recent_and_archive_opens_without_restoring() {
    let mut l = live(vec![
        (project(1, "alpha", 0), turn(1, None, "a", NOW - MIN)),
        (project(2, "beta", 0), turn(3, None, "b", NOW - 2 * MIN)),
    ]);
    let mut st = MenuState::default();
    // The star, old-archive and view-cycle keys are gone (H1).
    for k in ["*", "z", "v"] {
        let before = st.clone();
        assert_eq!(key(&mut st, &l, k), None, "{k}");
        assert_eq!(st, before, "{k}");
    }
    // One `d` alone does nothing; `dd` archives the cursor workspace, and its undo makes it
    // active again.
    assert!(keys(&mut st, &l, &["d", "j"]).is_empty());
    keys(&mut st, &l, &["k"]);
    let a = keys(&mut st, &l, &["d", "d"]);
    assert_eq!(update(&a[0]), (&1, &None, &Some(ItemState::Archived)));
    assert!(matches!(&a[0], Action::Do { label, .. } if label == "archive alpha"));
    assert_eq!(
        undo_of(&a[0]),
        [Call::ProjectUpdate {
            project_id: 1,
            collection_id: None,
            state: Some(ItemState::Active),
        }]
    );
    // The daemon's answer: alpha is archived. Recent hides it; Archive lists it.
    l.projects[0].state = ItemState::Archived;
    assert_eq!(names(&home_of(&l, &st)), ["beta"]);
    click(&mut st, &l, Click::Nav(1));
    assert_eq!(names(&home_of(&l, &st)), ["alpha"]);
    // (H2b: the sidebar click gave the sidebar the keys; a press on the list takes them back.)
    click(&mut st, &l, Click::List);
    // In Archive `dd` does nothing (no key restores), and Enter only opens it.
    assert!(keys(&mut st, &l, &["d", "d"]).is_empty());
    assert_eq!(
        keys(&mut st, &l, &["enter"]),
        [Action::Open {
            project: 1,
            node: None,
        }]
    );
}

#[test]
fn recent_lists_active_workspaces_and_archive_the_archived_with_its_count() {
    let mut l = live(vec![
        (project(1, "a", 0), turn(1, None, "a", NOW)),
        (project(2, "b", 0), turn(3, None, "b", NOW - MIN)),
        (project(3, "c", 0), turn(5, None, "c", NOW - 2 * MIN)),
    ]);
    l.projects[1].state = ItemState::Archived;
    l.projects[2].state = ItemState::Archived;
    let mut st = MenuState::default();
    let sc = screen_of(&l, &st);
    let nav: Vec<_> = sc
        .shell
        .sidebar
        .nav
        .iter()
        .map(|r| (r.label.as_str(), r.count, r.current))
        .collect();
    // Recent has no count; Archive counts the archived.
    assert_eq!(nav, [("Recent", None, true), ("Archive", Some(2), false)]);
    // Rewritten (H2b): the sidebar lists collections, not workspaces; a collection counts only
    // its active workspaces.
    assert_eq!(sc.shell.sidebar.collections[0].count, Some(1));
    assert_eq!(names(&home_of(&l, &st)), ["a"]);
    assert_eq!(home_of(&l, &st).title, "Recent");
    click(&mut st, &l, Click::Nav(1));
    let sc = screen_of(&l, &st);
    assert_eq!(sc.shell.status.location, "Archive");
    assert!(sc.shell.sidebar.nav[1].current);
    assert_eq!(names(&home_of(&l, &st)), ["b", "c"]);
    assert_eq!(home_of(&l, &st).title, "Archive");
    // No archived workspace: no count.
    l.projects[1].state = ItemState::Active;
    l.projects[2].state = ItemState::Active;
    let sc = screen_of(&l, &MenuState::default());
    assert_eq!(sc.shell.sidebar.nav[1].count, None);
}

/// H1 review: a state this client does not know (a newer daemon's) reads as `Unknown`, which
/// lists like Active (records.rs): Recent and the sidebar's workspace rows show it, Archive not.
#[test]
fn an_unknown_workspace_state_lists_under_recent_like_active() {
    let mut l = live(vec![
        (project(1, "a", 0), turn(1, None, "a", NOW)),
        (project(2, "b", 0), turn(3, None, "b", NOW - MIN)),
    ]);
    l.projects[1].state = ItemState::Unknown;
    let mut st = MenuState::default();
    assert_eq!(names(&home_of(&l, &st)), ["a", "b"]);
    // Rewritten (H2b): the Inbox's count, not a workspace row, takes it in.
    assert_eq!(
        screen_of(&l, &st).shell.sidebar.collections[0].count,
        Some(2)
    );
    assert_eq!(screen_of(&l, &st).shell.sidebar.nav[1].count, None);
    click(&mut st, &l, Click::Nav(1));
    // (An empty table has no cursor, so `home_of`'s one-cursor check does not apply here.)
    match scene(&l, &st).screen.map(|s| s.main) {
        Some(Main::Home(h)) => assert!(names(&h).is_empty()),
        m => panic!("{m:?}"),
    }
}

#[test]
fn hub_actions_carry_their_undo_and_u_ctrl_r_ask_the_stack() {
    let mut l = live(vec![(project(1, "alpha", 0), turn(1, None, "a", NOW))]);
    l.projects[0].collection_id = 7;
    let mut st = MenuState::default();
    let ws = |collection_id, state| Call::ProjectUpdate {
        project_id: 1,
        collection_id,
        state,
    };
    let a = keys(&mut st, &l, &["d", "d"]);
    assert_eq!(undo_of(&a[0]), [ws(None, Some(ItemState::Active))]);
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
        collection_id: None,
        state: Some(ItemState::Archived),
    }];
    let undo = vec![Call::ProjectUpdate {
        project_id: 1,
        collection_id: None,
        state: Some(ItemState::Active),
    }];
    let sent = m.perform(Action::Do {
        label: "archive alpha".into(),
        undo: undo.clone(),
        redo: redo.clone(),
    });
    assert_eq!(sent, redo);
    assert_eq!(m.perform(Action::Undo), undo);
    assert_eq!(m.menu.toast_text(), Some("undid archive alpha"));
    assert_eq!(m.perform(Action::Redo), redo);
    assert_eq!(m.perform(Action::Redo), Vec::<Call>::new());
    assert_eq!(m.menu.toast_text(), Some("nothing to redo"));
}

#[test]
fn new_workspace_is_the_folder_picker() {
    // The New button (and the Workspaces "+") flag the folder picker, which the view opens.
    // New keeps the Hub open, like ctrl-o pressed in the Hub.
    let l = live(vec![]);
    let mut st = MenuState::default();
    let a = click(&mut st, &l, Click::New).unwrap();
    assert_eq!(a, Action::PickFolder);
    let mut m = crate::state::Model::new("/home/me");
    m.on_connected();
    m.view = crate::state::View::Menu;
    assert!(m.perform(a).is_empty());
    assert!(m.pick_folder);
    assert_eq!(m.view, crate::state::View::Menu);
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
    assert_eq!(st.toast_text(), Some("Allowed once: a, u undoes"));
    // u takes it back (nothing sent), ctrl-r holds it again, u again drops it.
    assert_eq!(key(&mut st, &l, "u"), None);
    assert!(st.held.is_empty());
    assert_eq!(
        st.request.as_deref(),
        Some("r1"),
        "the cursor is back on it"
    );
    assert_eq!(st.toast_text(), Some("undid allowed once: a"));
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
fn search_matches_a_chat_title_or_a_name_and_names_the_list() {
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
        "Search Recent"
    );
    let shown = |st: &MenuState| -> Vec<String> {
        match scene(&l, st).screen.unwrap().main {
            Main::Home(h) => names(&h),
            m => panic!("{m:?}"),
        }
    };
    // By chat title...
    keys(&mut st, &l, &["/", "p", "a", "r", "s"]);
    assert_eq!(shown(&st), ["alpha"]);
    // ...and by workspace name.
    keys(&mut st, &l, &["escape", "/", "b", "e", "t"]);
    assert_eq!(shown(&st), ["beta"]);
    st.filter.clear();
    st.editing = Editing::None;
    st.home_view = HomeView::Archive;
    assert_eq!(
        scene(&l, &st).screen.unwrap().shell.top.search_placeholder,
        "Search Archive"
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
    let cursor = |l: &Live, st: &MenuState| scene(l, st).cursors()[0].clone();
    keys(&mut st, &l, &["j"]);
    let middle = cursor(&l, &st);
    keys(&mut st, &l, &["j"]);
    let next = cursor(&l, &st);
    keys(&mut st, &l, &["k", "d", "d"]);
    // The daemon's answer: the middle workspace is archived and leaves the list.
    let p = l.projects.iter_mut().find(|p| p.name == middle).unwrap();
    p.state = ItemState::Archived;
    assert_eq!(cursor(&l, &st), next);
}

#[test]
fn a_click_cancels_a_pending_d() {
    let l = three();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["d"]);
    click(&mut st, &l, Click::Ui(UiAction::Sort(0)));
    assert!(
        keys(&mut st, &l, &["d"]).is_empty(),
        "one d after a click archives nothing"
    );
}
