use super::*;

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

#[test]
fn a_decision_click_holds_the_same_answer_as_its_key_and_only_in_waiting() {
    let mut l = three();
    l.pending
        .to_mut()
        .push(req("r1", 2, 3, "Bash", json!({"command": "ls"})));
    for (k, b) in [
        ("y", KeyBtn::Allow),
        ("a", KeyBtn::Always),
        ("n", KeyBtn::Deny),
    ] {
        let mut by_key = MenuState::default();
        click(&mut by_key, &l, Click::Waiting);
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
        key(&mut by_click, &l, "u");
        assert!(by_click.held.is_empty());
    }
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::Key(KeyBtn::Always)), None);
    assert!(st.held.is_empty());
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Waiting);
    st.layer = Layer::Settings;
    click(&mut st, &l, Click::Key(KeyBtn::Allow));
    assert!(st.held.is_empty());
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Waiting);
    for c in [Click::Row(0), Click::List, Click::Search] {
        assert!(!matches!(click(&mut st, &l, c), Some(Action::Send(_))));
    }
    assert!(st.held.is_empty());
}

#[test]
fn the_slider_sends_once() {
    let l = three();
    let mut st = MenuState::default();
    open_settings(&mut st, Some(Section::Permissions));
    key(&mut st, &l, "l");
    let a = click(&mut st, &l, Click::Timeout(90));
    assert_eq!(a, Some(set("permission_timeout_secs", json!(90))));
}

#[test]
fn slider_and_sheet_state() {
    assert_eq!(slider_value(0.5, 1, 601, 1), 301);
    assert_eq!(slider_value(2., 1, 601, 1), 601);
    assert_eq!(track_fraction(8., 0., 202., 202., 16.), 0.);
    assert_eq!(track_fraction(194., 0., 202., 202., 16.), 1.);
    let mut ui = SheetUi::default();
    ui.apply(SheetAction::DragTo(30));
    ui.apply(SheetAction::DragEnd);
    ui.scene_changed(30, 60);
    assert_eq!(ui.drag, None);
}

#[test]
fn sidebar_rows_route_home_waiting_and_canvas() {
    let mut l = three();
    crate::fixtures::menu::open_canvas(&mut l, 1);
    l.pending
        .to_mut()
        .push(req("r1", 2, 3, "Bash", json!({"command": "ls"})));
    let mut st = MenuState::default();
    let sb = scene(&l, &st).screen.unwrap().shell.sidebar;
    assert_eq!(sb.nav.len(), 2, "Recent, Archive");
    assert_eq!((sb.waiting.count, sb.waiting.alert), (Some(1), true));
    assert_eq!(sb.canvas_label, "Canvas");
    assert_eq!(click(&mut st, &l, Click::Waiting), None);
    assert_eq!(st.layer, Layer::Waiting);
    assert_eq!(click(&mut st, &l, Click::Nav(1)), None);
    assert_eq!((st.layer, st.home_view), (Layer::Waiting, HomeView::Recent));
    click(&mut st, &l, Click::Dismiss);
    assert_eq!(click(&mut st, &l, Click::Nav(2)), None);
    assert_eq!(st.home_view, HomeView::Recent, "no third nav row");
    assert_eq!(click(&mut st, &l, Click::Nav(1)), None);
    assert_eq!((st.layer, st.home_view), (Layer::None, HomeView::Archive));
    click(&mut st, &l, Click::Nav(0));
    assert_eq!(st.home_view, HomeView::Recent);
    assert_eq!(click(&mut st, &l, Click::Canvas), Some(Action::Close));
}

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
    keys(&mut st, &l, &["/", "["]);
    assert!(!collapsed(&st) && st.filter.as_deref() == Some("["));
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Waiting);
    assert_eq!(key(&mut st, &l, "["), None);
    assert!(!st.sidebar_collapsed);
}

fn set_state(project_id: ProjectId, state: ItemState) -> Call {
    Call::ProjectUpdateMany {
        updates: vec![clerse_protocol::ProjectPatch {
            project_id,
            collection_id: None,
            state: Some(state),
        }],
    }
}

fn redo_of(a: &Action) -> &[Call] {
    match a {
        Action::Do { redo, .. } => redo,
        a => panic!("{a:?}"),
    }
}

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
    for k in ["*", "z"] {
        let before = st.clone();
        assert_eq!(key(&mut st, &l, k), None, "{k}");
        assert_eq!(st, before, "{k}");
    }
    assert!(keys(&mut st, &l, &["d", "j"]).is_empty());
    keys(&mut st, &l, &["k"]);
    let a = keys(&mut st, &l, &["d", "d"]);
    assert_eq!(redo_of(&a[0]), [set_state(1, ItemState::Archived)]);
    assert!(matches!(&a[0], Action::Do { label, .. } if label == "archive 1 canvas"));
    assert_eq!(st.toast_text(), Some("Archived 1 canvas"));
    assert_eq!(undo_of(&a[0]), [set_state(1, ItemState::Active)]);
    l.projects.to_mut()[0].state = ItemState::Archived;
    assert_eq!(names(&home_of(&l, &st)), ["beta"]);
    click(&mut st, &l, Click::Nav(1));
    assert_eq!(names(&home_of(&l, &st)), ["alpha"]);
    click(&mut st, &l, Click::List);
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
    l.projects.to_mut()[1].state = ItemState::Archived;
    l.projects.to_mut()[2].state = ItemState::Archived;
    let mut st = MenuState::default();
    let sc = screen_of(&l, &st);
    let nav: Vec<_> = sc
        .shell
        .sidebar
        .nav
        .iter()
        .map(|r| (r.label.as_str(), r.count, r.current))
        .collect();
    assert_eq!(nav, [("Recent", None, true), ("Archive", Some(2), false)]);
    assert_eq!(sc.shell.sidebar.collections[0].count, Some(1));
    assert_eq!(names(&home_of(&l, &st)), ["a"]);
    assert_eq!(home_of(&l, &st).title, "Recent");
    click(&mut st, &l, Click::Nav(1));
    let sc = screen_of(&l, &st);
    assert_eq!(sc.shell.status.location, "Archive");
    assert!(sc.shell.sidebar.nav[1].current);
    assert_eq!(names(&home_of(&l, &st)), ["b", "c"]);
    assert_eq!(home_of(&l, &st).title, "Archive");
    l.projects.to_mut()[1].state = ItemState::Active;
    l.projects.to_mut()[2].state = ItemState::Active;
    let sc = screen_of(&l, &MenuState::default());
    assert_eq!(sc.shell.sidebar.nav[1].count, None);
}

#[test]
fn an_unknown_workspace_state_lists_under_recent_like_active() {
    let mut l = live(vec![
        (project(1, "a", 0), turn(1, None, "a", NOW)),
        (project(2, "b", 0), turn(3, None, "b", NOW - MIN)),
    ]);
    l.projects.to_mut()[1].state = ItemState::Unknown;
    let mut st = MenuState::default();
    assert_eq!(names(&home_of(&l, &st)), ["a", "b"]);
    assert_eq!(
        screen_of(&l, &st).shell.sidebar.collections[0].count,
        Some(2)
    );
    assert_eq!(screen_of(&l, &st).shell.sidebar.nav[1].count, None);
    click(&mut st, &l, Click::Nav(1));
    let h = scene(&l, &st).screen.unwrap().main;
    assert!(names(&h).is_empty());
}

#[test]
fn clicks_under_the_lists_keys_sheet_do_nothing() {
    let l = live(vec![(project(1, "alpha", 0), turn(1, None, "a", NOW))]);
    let under = [
        Click::AddCollection,
        Click::New,
        Click::Row(0),
        Click::Nav(1),
        Click::Collection(0),
        Click::Sidebar,
        Click::Search,
        Click::Settings,
        Click::Waiting,
        Click::Canvas,
        Click::Daemon,
        Click::List,
    ];
    for c in under {
        let mut st = MenuState::default();
        key(&mut st, &l, "?");
        let before = MenuState {
            mouse: true,
            ..st.clone()
        };
        assert_eq!(click(&mut st, &l, c.clone()), None, "{c:?}");
        assert_eq!(st, before, "{c:?}: nothing changed but the pointer in use");
    }
    let mut st = MenuState::default();
    key(&mut st, &l, "?");
    assert_eq!(click(&mut st, &l, Click::Pointer), None);
    assert!(st.keys);
    click(&mut st, &l, Click::SheetKeys);
    assert!(!st.keys);
}

#[test]
fn hub_actions_carry_their_undo_and_u_ctrl_r_ask_the_stack() {
    let mut l = live(vec![(project(1, "alpha", 0), turn(1, None, "a", NOW))]);
    l.projects.to_mut()[0].collection_id = 7;
    let mut st = MenuState::default();
    let a = keys(&mut st, &l, &["d", "d"]);
    assert_eq!(undo_of(&a[0]), [set_state(1, ItemState::Active)]);
    assert_eq!(
        keys(&mut st, &l, &["u", "ctrl-r"]),
        [Action::Undo, Action::Redo]
    );
    keys(&mut st, &l, &["/", "u"]);
    assert_eq!(st.filter.as_deref(), Some("u"));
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
        rules_go: None,
    }];
    let undo = vec![Call::ProjectUpdate {
        project_id: 1,
        collection_id: None,
        state: Some(ItemState::Active),
        rules_go: None,
    }];
    let sent = m.perform(Action::Do {
        label: "archive alpha".into(),
        undo: undo.clone(),
        redo: redo.clone(),
    });
    assert_eq!(sent, redo);
    assert_eq!(m.perform(Action::Undo), undo);
    assert_eq!(m.menu.toast_text(), Some("Undid: archive alpha"));
    assert_eq!(m.perform(Action::Redo), redo);
    assert_eq!(m.perform(Action::Redo), Vec::<Call>::new());
    assert_eq!(m.menu.toast_text(), Some("Nothing to redo"));
}

#[test]
fn new_workspace_is_the_folder_picker() {
    let l = live(vec![]);
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::New), None);
    assert_eq!(st.editing, Editing::Project, "a blank one needs no folder");
    let mut m = crate::state::Model::new("/home/me");
    m.on_connected();
    m.view = crate::state::View::Menu;
    assert!(m.can_pick_folder());
    m.menu_click(Click::New);
    assert!(!m.can_pick_folder(), "not over the name being typed");
    m.menu_click(Click::FieldAway);
    assert!(m.can_pick_folder());
    let add = Call::ProjectAdd {
        path: "/home/me/a".into(),
        collection_id: None,
    };
    assert_eq!(m.add_folder("/home/me/a".into()), [add]);
    assert_eq!(m.view, crate::state::View::Menu);
}

#[test]
fn a_waiting_answer_waits_five_ticks_and_u_takes_it_back() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    let mut late = req("r2", 1, 2, "Bash", json!({"command": "b"}));
    late.deadline_ms = Some(NOW + 60_000);
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "a"})), late].into();
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Waiting);
    key(&mut st, &l, "y");
    let Some(Overlay::Waiting(w)) = scene(&l, &st).overlay else {
        panic!()
    };
    assert_eq!(w.rows.len(), 1);
    assert_eq!(st.toast_text(), Some("Allowed once: Bash a · u undoes"));
    assert_eq!(key(&mut st, &l, "u"), None);
    assert!(st.held.is_empty());
    assert_eq!(
        st.request.as_deref(),
        Some("r1"),
        "the cursor is back on it"
    );
    assert_eq!(st.toast_text(), Some("undid allowed once: Bash a"));
    assert_eq!(key(&mut st, &l, "ctrl-r"), None);
    assert_eq!(st.held.len(), 1);
    let now = NOW;
    for _ in 0..4 {
        assert!(due(&mut st, &l.pending, now).is_empty());
    }
    let sent = due(&mut st, &l.pending, now);
    assert!(
        matches!(&sent[..], [Call::PermissionRespond { request_id, decision: Decision::Allow, .. }] if request_id == "r1")
    );
    assert!(st.held.is_empty());
    assert!(keys(&mut st, &l, &["u", "ctrl-r"]).is_empty());
    assert_eq!(st.toast_text(), Some("Nothing to redo"));
    st.request = Some("r2".into());
    key(&mut st, &l, "n");
    assert_eq!(due(&mut st, &l.pending, NOW + 58_500).len(), 1);
    st.request = Some("r2".into());
    key(&mut st, &l, "n");
    assert!(due(&mut st, &[], NOW).is_empty());
    assert!(st.held.is_empty());
}

#[test]
fn the_search_box_names_the_location_until_the_filter_opens() {
    let l = three();
    let mut st = MenuState::default();
    let top = |st: &MenuState| screen_of(&l, st).shell.top;
    assert_eq!(
        (top(&st).search_placeholder, top(&st).filter),
        ("Search Recent".to_string(), None)
    );
    keys(&mut st, &l, &["/"]);
    assert_eq!(
        top(&st).filter,
        Some(Filter {
            text: String::new(),
            typing: true
        })
    );
    keys(&mut st, &l, &["l", "enter"]);
    assert_eq!(
        top(&st).filter,
        Some(Filter {
            text: "l".into(),
            typing: false
        })
    );
    click(&mut st, &l, Click::Nav(1));
    assert_eq!(
        (top(&st).search_placeholder, top(&st).filter),
        ("Search Archive".to_string(), None)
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
    let p = l
        .projects
        .to_mut()
        .iter_mut()
        .find(|p| p.name == middle)
        .unwrap();
    p.state = ItemState::Archived;
    assert_eq!(cursor(&l, &st), next);
}

#[test]
fn a_click_cancels_a_pending_d() {
    let l = three();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["d"]);
    click(&mut st, &l, Click::List);
    assert!(
        keys(&mut st, &l, &["d"]).is_empty(),
        "one d after a click archives nothing"
    );
}
