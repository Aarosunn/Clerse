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
