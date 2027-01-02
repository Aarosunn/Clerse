use super::*;

fn collections(names: &[&str]) -> Vec<Collection> {
    names
        .iter()
        .enumerate()
        .map(|(i, n)| Collection {
            id: i as CollectionId + 1,
            name: (*n).into(),
            position: i as u32,
        })
        .collect()
}

fn filed() -> Live<'static> {
    let mut ns = turn(1, None, "a1", NOW - MIN);
    ns.extend(turn(3, None, "a2", NOW - MIN));
    let mut l = live(vec![
        (project(1, "alpha", 0), ns),
        (project(2, "beta", 0), turn(5, None, "b", NOW - 2 * MIN)),
        (project(3, "gamma", 0), turn(7, None, "c", NOW - 3 * MIN)),
        (project(4, "delta", 0), vec![]),
    ]);
    l.collections = collections(&["Inbox", "Clerse", "Desktop", "School"]).into();
    l.projects.to_mut()[0].collection_id = 2;
    l.projects.to_mut()[1].collection_id = 2;
    l.projects.to_mut()[1].state = ItemState::Archived;
    l.projects.to_mut()[3].collection_id = 3;
    crate::fixtures::menu::open_canvas(&mut l, 1);
    l
}

fn close_canvas(l: &mut Live) {
    let (project, nodes) = l.nodes.on_canvas.take().expect("an open canvas");
    (l.nodes.snapshots.to_mut()).insert(project, nodes.into_owned());
}

fn sidebar_of(l: &Live, st: &MenuState) -> Sidebar {
    scene(l, st).screen.unwrap().shell.sidebar
}

fn focus(l: &Live, st: &MenuState) -> Option<SideItem> {
    sidebar_of(l, st).focus
}

fn rows(rs: &[NavRow]) -> Vec<(&str, Option<u32>, bool)> {
    rs.iter()
        .map(|r| (r.label.as_str(), r.count, r.current))
        .collect()
}

fn focused(l: &Live, item: SideItem) -> MenuState {
    let mut st = MenuState::default();
    key(&mut st, l, "ctrl-h");
    for _ in 0..20 {
        key(&mut st, l, "k");
    }
    for _ in 0..20 {
        if focus(l, &st) == Some(item) {
            return st;
        }
        key(&mut st, l, "j");
    }
    panic!("{item:?} never focused")
}

fn mv(collection_id: CollectionId, to: u32) -> Call {
    Call::CollectionMove { collection_id, to }
}

#[test]
fn the_sidebar_lists_collections_in_order_with_their_counts_and_a_new_collection_row() {
    let mut l = filed();
    let st = MenuState::default();
    let sb = sidebar_of(&l, &st);
    assert_eq!(sb.new_label, "New");
    assert_eq!(
        rows(&sb.nav),
        [("Recent", None, true), ("Archive", Some(1), false)]
    );
    assert_eq!(sb.collections_header, "Collections");
    assert_eq!(
        rows(&sb.collections),
        [
            ("Inbox", Some(1), false),
            ("Clerse", Some(1), false),
            ("Desktop", Some(1), false),
            ("School", Some(0), false),
        ]
    );
    assert!(sb.collections.iter().all(|r| r.glyph == Glyph::Folder));
    assert_eq!(sb.add_collection, "New collection");
    assert_eq!(sb.name_field, None);
    assert_eq!(sb.focus, None, "the list has the keyboard");
    assert_eq!(
        (sb.waiting.label.as_str(), sb.waiting.count),
        ("Waiting", None)
    );
    assert_eq!((sb.canvas_label.as_str(), sb.canvas_off), ("Canvas", false));
    assert_eq!(sb.daemon, "Daemon running");
    assert_eq!(sb.daemon_detail, "3 canvases, 4 chats");
    l.pending
        .to_mut()
        .push(req("r1", 3, 7, "Bash", json!({"command": "ls"})));
    close_canvas(&mut l);
    l.connected = false;
    let sb = sidebar_of(&l, &st);
    assert_eq!((sb.waiting.count, sb.waiting.alert), (Some(1), true));
    assert!(sb.canvas_off);
    assert_eq!(sb.daemon, "Daemon stopped");
    l.unreachable = Some(Cow::Owned(NoDaemon::Newer { replaced: true }));
    assert_eq!(sidebar_of(&l, &st).daemon, "Other version runs");
    l.unreachable = Some(Cow::Owned(NoDaemon::Locked("no key".into())));
    assert_eq!(sidebar_of(&l, &st).daemon, "Daemon running");
    l.unreachable = Some(Cow::Owned(NoDaemon::Starting(None)));
    assert_eq!(sidebar_of(&l, &st).daemon, "Daemon starting");
    l.unreachable = None;
    let mut over = MenuState::default();
    click(&mut over, &l, Click::Waiting);
    let sb = sidebar_of(&l, &over);
    assert!(!sb.waiting.current);
    let current: Vec<_> = sb
        .nav
        .iter()
        .chain(&sb.collections)
        .filter(|r| r.current)
        .collect();
    assert_eq!(current.len(), 1);
    assert!(sb.nav[0].current);
    let one = live(vec![(project(1, "a", 0), turn(1, None, "x", NOW))]);
    assert_eq!(
        sidebar_of(&one, &st).daemon_detail,
        "1 canvas, 1 chat",
        "singular"
    );
}

#[test]
fn a_collection_row_is_a_location_for_the_list_the_title_the_status_and_the_search() {
    let mut l = filed();
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::Collection(1)), None);
    assert_eq!(st.home_view, HomeView::Collection(2));
    let sc = screen_of(&l, &st);
    let h = &sc.main;
    assert_eq!(names(h), ["alpha"]);
    assert_eq!(h.title, "Clerse");
    assert_eq!(sc.shell.status.location, "Clerse");
    assert_eq!(sc.shell.top.search_placeholder, "Search Clerse");
    assert!(sc.shell.sidebar.collections[1].current);
    assert!(!sc.shell.sidebar.nav[0].current);
    click(&mut st, &l, Click::List);
    let a = keys(&mut st, &l, &["d", "d"]);
    assert!(matches!(&a[..], [Action::Do { label, .. }] if label == "archive 1 canvas"));
    l.collections.to_mut().remove(1);
    let sc = screen_of(&l, &st);
    assert_eq!(sc.shell.status.location, "Recent");
    assert!(sc.shell.sidebar.nav[0].current);
}

#[test]
fn the_toggle_opens_the_sidebar_in_a_narrow_window_too() {
    let l = filed();
    let mut st = MenuState::default();
    let state = |st: &MenuState| {
        let sb = sidebar_of(&l, st);
        (sb.collapsed, sb.wide_anyway)
    };
    assert_eq!(key(&mut st, &l, "["), None);
    assert_eq!(state(&st), (true, false));
    assert_eq!(click(&mut st, &l, Click::Sidebar), None);
    assert_eq!(state(&st), (false, false));
    key(&mut st, &l, "b");
    assert_eq!(state(&st), (false, false));
    st.narrow = true;
    key(&mut st, &l, "[");
    assert_eq!(state(&st), (false, true));
    key(&mut st, &l, "[");
    assert_eq!(state(&st), (true, false));
    click(&mut st, &l, Click::Sidebar);
    assert_eq!(state(&st), (false, true));
    keys(&mut st, &l, &["/", "["]);
    assert_eq!(
        (state(&st), st.filter.as_deref()),
        ((false, true), Some("["))
    );
}

fn typed_under(sb: &Sidebar, item: SideItem) -> Option<String> {
    let field = sb.name_field.clone()?;
    assert_eq!(field.under, item);
    Some(field.typed)
}

#[test]
fn new_collection_opens_the_name_field_enter_adds_and_esc_or_a_click_away_cancels() {
    let l = filed();
    let mut st = MenuState::default();
    let field = |st: &MenuState| typed_under(&sidebar_of(&l, st), SideItem::AddCollection);
    assert_eq!(click(&mut st, &l, Click::AddCollection), None);
    assert_eq!(field(&st).as_deref(), Some(""));
    keys(
        &mut st,
        &l,
        &[" ", "R", "e", "[", "j", "d", "x", "backspace", " "],
    );
    assert_eq!(field(&st).as_deref(), Some(" Re[jd "));
    assert!(!sidebar_of(&l, &st).collapsed);
    let sb = sidebar_of(&l, &st);
    assert_eq!((sb.focus, sb.nav[0].current), (None, true));
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(Action::Send(Box::new(Call::CollectionAdd {
            name: "Re[jd".into()
        })))
    );
    assert_eq!(field(&st), None);
    assert_eq!(sidebar_of(&l, &st).focus, Some(SideItem::AddCollection));
    click(&mut st, &l, Click::AddCollection);
    keys(&mut st, &l, &["C", "l", "e", "r", "s", "e"]);
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert_eq!(field(&st).as_deref(), Some("Clerse"));
    assert_eq!(st.toast_text(), Some("A collection already has that name"));
    key(&mut st, &l, "escape");
    click(&mut st, &l, Click::AddCollection);
    keys(&mut st, &l, &[" ", " "]);
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert_eq!(field(&st), None);
    click(&mut st, &l, Click::AddCollection);
    keys(&mut st, &l, &["x", "y"]);
    assert_eq!(key(&mut st, &l, "escape"), None);
    assert_eq!(field(&st), None);
    click(&mut st, &l, Click::AddCollection);
    assert_eq!(field(&st).as_deref(), Some(""));
    key(&mut st, &l, "z");
    assert_eq!(click(&mut st, &l, Click::FieldAway), None);
    assert_eq!(field(&st), None);
    assert_eq!(st.editing, Editing::None);
}

#[test]
fn new_collection_on_the_icon_sidebar_opens_it_first() {
    let l = filed();
    let typed = |sb: &Sidebar| typed_under(sb, SideItem::AddCollection);
    let mut st = MenuState {
        sidebar_collapsed: true,
        ..MenuState::default()
    };
    click(&mut st, &l, Click::AddCollection);
    let sb = sidebar_of(&l, &st);
    assert_eq!((sb.collapsed, typed(&sb).as_deref()), (false, Some("")));
    let mut st = MenuState {
        narrow: true,
        ..MenuState::default()
    };
    click(&mut st, &l, Click::AddCollection);
    let sb = sidebar_of(&l, &st);
    assert_eq!(
        (sb.collapsed, sb.wide_anyway, typed(&sb).as_deref()),
        (false, true, Some(""))
    );
}

#[test]
fn ctrl_h_focuses_the_current_row_and_j_k_walk_every_sidebar_item() {
    let l = filed();
    let mut st = MenuState::default();
    key(&mut st, &l, "ctrl-h");
    assert_eq!(st.zone, Zone::Side);
    assert_eq!(focus(&l, &st), Some(SideItem::Nav(0)), "starts on Recent");
    assert!(home_of(&l, &st).table.quiet);
    let mut seen = vec![focus(&l, &st).unwrap()];
    for _ in 0..12 {
        key(&mut st, &l, "j");
        seen.push(focus(&l, &st).unwrap());
    }
    use SideItem::*;
    assert_eq!(
        seen,
        [
            Nav(0),
            Nav(1),
            Collection(0),
            Collection(1),
            Collection(2),
            Collection(3),
            AddCollection,
            Waiting,
            Canvas,
            Daemon,
            Daemon,
            Daemon,
            Daemon,
        ],
        "clamped at the daemon card"
    );
    for _ in 0..12 {
        key(&mut st, &l, "k");
    }
    assert_eq!(focus(&l, &st), Some(New), "clamped at New");
    key(&mut st, &l, "j");
    key(&mut st, &l, "ctrl-l");
    assert_eq!((st.zone, focus(&l, &st)), (Zone::List, None));
    assert!(!home_of(&l, &st).table.quiet);
    key(&mut st, &l, "ctrl-h");
    assert_eq!(focus(&l, &st), Some(Nav(0)));
    assert_eq!(click(&mut st, &l, Click::Pointer), None);
    assert_eq!(focus(&l, &st), None);
    assert!(!home_of(&l, &st).table.quiet);
    assert_eq!(st.zone, Zone::Side, "the sidebar keeps the keys");
    key(&mut st, &l, "j");
    assert_eq!(focus(&l, &st), Some(Nav(1)));
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Waiting);
    st.zone = Zone::List;
    key(&mut st, &l, "ctrl-h");
    assert_eq!((st.zone, focus(&l, &st)), (Zone::List, None));
}

#[test]
fn enter_on_a_sidebar_item_clicks_it_and_hands_the_keys_to_the_list() {
    let l = filed();
    let mut st = focused(&l, SideItem::Nav(1));
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert_eq!((st.home_view, st.zone), (HomeView::Archive, Zone::List));
    let mut st = focused(&l, SideItem::Collection(2));
    key(&mut st, &l, "enter");
    assert_eq!(
        (st.home_view, st.zone),
        (HomeView::Collection(3), Zone::List)
    );
    let mut st = focused(&l, SideItem::New);
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert_eq!((st.editing, st.zone), (Editing::Project, Zone::List));
    let mut st = focused(&l, SideItem::AddCollection);
    key(&mut st, &l, "enter");
    assert_eq!(st.editing, Editing::Collection);
    let mut st = focused(&l, SideItem::Waiting);
    key(&mut st, &l, "enter");
    assert_eq!(st.layer, Layer::Waiting);
    let mut st = focused(&l, SideItem::Canvas);
    assert_eq!(key(&mut st, &l, "enter"), Some(Action::Close));
    let mut st = focused(&l, SideItem::Daemon);
    key(&mut st, &l, "enter");
    assert_eq!((st.layer, st.zone), (Layer::Settings, Zone::List));
    assert_eq!(st.sheet.section, Section::Daemon);
}

#[test]
fn a_click_on_a_sidebar_row_gives_it_the_keys_and_a_list_click_takes_them_back() {
    let l = filed();
    const DESKTOP: CollectionId = 3;
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Collection(2));
    assert_eq!(st.zone, Zone::Side);
    assert_eq!(
        focus(&l, &st),
        None,
        "a click is the pointer: no focus mark"
    );
    key(&mut st, &l, "j");
    assert_eq!(
        focus(&l, &st),
        Some(SideItem::Collection(3)),
        "School's row"
    );
    assert_eq!(
        st.home_view,
        HomeView::Collection(DESKTOP),
        "j moves the focus only"
    );
    click(&mut st, &l, Click::List);
    assert_eq!(st.zone, Zone::List);
    click(&mut st, &l, Click::Nav(1));
    assert_eq!(st.zone, Zone::Side);
    click(&mut st, &l, Click::Row(0));
    assert_eq!(st.zone, Zone::List);
}

#[test]
fn the_canvas_row_goes_back_or_says_there_is_no_canvas() {
    let mut l = filed();
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::Canvas), Some(Action::Close));
    close_canvas(&mut l);
    assert_eq!(click(&mut st, &l, Click::Canvas), None);
    assert_eq!(st.toast_text(), Some("No canvas yet: + New adds one"));
}

#[test]
fn double_angle_brackets_move_the_focused_collection_and_the_inbox_stays_first() {
    let mut l = filed();
    let mut st = focused(&l, SideItem::Collection(2));
    assert_eq!(
        keys(&mut st, &l, &["<", "<"]),
        [Action::Do {
            label: "move collection Desktop".into(),
            undo: vec![mv(3, 2)],
            redo: vec![mv(3, 1)],
        }]
    );
    assert_eq!(
        keys(&mut st, &l, &[">", ">"]),
        [Action::Do {
            label: "move collection Desktop".into(),
            undo: vec![mv(3, 2)],
            redo: vec![mv(3, 3)],
        }]
    );
    assert_eq!(st.toast, None, "a move says nothing");
    assert!(keys(&mut st, &l, &["<", ">", "<", "j", "k", "<"]).is_empty());
    for (item, k) in [
        (SideItem::Collection(1), "<"),
        (SideItem::Collection(0), "<"),
        (SideItem::Collection(0), ">"),
        (SideItem::Collection(3), ">"),
        (SideItem::Nav(1), "<"),
        (SideItem::AddCollection, ">"),
    ] {
        let mut st = focused(&l, item);
        assert!(keys(&mut st, &l, &[k, k]).is_empty(), "{item:?} {k}");
        assert_eq!(st.toast, None, "{item:?} {k}");
    }
    let mut st = focused(&l, SideItem::Collection(2));
    let desktop = l.collections.to_mut().remove(2);
    l.collections.to_mut().insert(1, desktop);
    assert_eq!(focus(&l, &st), Some(SideItem::Collection(1)));
    assert_eq!(key(&mut st, &l, "j"), None);
    assert_eq!(focus(&l, &st), Some(SideItem::Collection(2)), "now Clerse");
}

#[test]
fn dd_deletes_the_focused_collection_into_the_inbox_and_the_inbox_refuses() {
    let l = filed();
    let mut st = focused(&l, SideItem::Collection(1));
    st.home_view = HomeView::Collection(2);
    assert!(keys(&mut st, &l, &["d"]).is_empty(), "one d arms");
    assert_eq!(
        keys(&mut st, &l, &["d"]),
        [Action::Do {
            label: "delete collection Clerse".into(),
            undo: vec![Call::CollectionRestore {
                collection_id: 2,
                project_ids: vec![1, 2],
            }],
            redo: vec![Call::CollectionDelete { collection_id: 2 }],
        }]
    );
    assert_eq!(st.toast, None);
    assert_eq!(st.home_view, HomeView::Collection(2));
    assert_eq!(st.side, Some(SideFocus::View(HomeView::Collection(3))));
    collection_deleted(&mut st, 2, 2);
    assert_eq!(
        st.toast_text(),
        Some("Deleted Clerse, 2 canvases moved to Inbox · u undoes")
    );
    assert_eq!(st.home_view, HomeView::Recent);
    let mut st = focused(&l, SideItem::Collection(2));
    keys(&mut st, &l, &["d", "d"]);
    collection_deleted(&mut st, 3, 1);
    assert_eq!(
        st.toast_text(),
        Some("Deleted Desktop, 1 canvas moved to Inbox · u undoes")
    );
    let mut st = focused(&l, SideItem::Collection(3));
    keys(&mut st, &l, &["d", "d"]);
    collection_deleted(&mut st, 4, 0);
    assert_eq!(st.toast_text(), Some("Deleted School · u undoes"));
    assert_eq!(st.side, Some(SideFocus::AddCollection));
    let mut st = MenuState::default();
    collection_deleted(&mut st, 2, 1);
    assert_eq!(st.toast, None);
    let mut st = focused(&l, SideItem::Collection(2));
    st.home_view = HomeView::Collection(3);
    keys(&mut st, &l, &["d", "d"]);
    collection_refused(&mut st, 3);
    let desktop = Some(SideFocus::View(HomeView::Collection(3)));
    assert_eq!((st.side, st.home_view), (desktop, HomeView::Collection(3)));
    assert_eq!(st.toast, None);
    keys(&mut st, &l, &["d", "d", "j"]);
    let moved_to = st.side;
    collection_refused(&mut st, 3);
    assert_eq!(st.side, moved_to);
    let mut st = focused(&l, SideItem::Collection(0));
    assert!(keys(&mut st, &l, &["d", "d"]).is_empty());
    assert_eq!(st.toast_text(), Some("Inbox can't be deleted"));
    for item in [SideItem::Nav(0), SideItem::Waiting, SideItem::New] {
        let mut st = focused(&l, item);
        assert!(keys(&mut st, &l, &["d", "d"]).is_empty(), "{item:?}");
        assert_eq!(st.toast, None, "{item:?}");
    }
    let mut st = focused(&l, SideItem::Collection(2));
    assert!(keys(&mut st, &l, &["d", "/", "d"]).is_empty());
}

#[test]
fn the_hub_reopens_on_the_list_with_no_field_and_archive_goes_back_to_recent() {
    let l = filed();
    let mut st = focused(&l, SideItem::AddCollection);
    key(&mut st, &l, "enter");
    keys(&mut st, &l, &["x"]);
    st.home_view = HomeView::Archive;
    st.zone = Zone::Side;
    st.opened();
    assert_eq!(
        (st.zone, st.editing, st.side, st.home_view),
        (Zone::List, Editing::None, None, HomeView::Recent)
    );
    assert_eq!(sidebar_of(&l, &st).name_field, None);
    st.home_view = HomeView::Collection(3);
    st.opened();
    assert_eq!(st.home_view, HomeView::Collection(3));
    st.home_view = HomeView::Recent;
    keys(&mut st, &l, &["x", " ", "v"]);
    st.opened();
    assert_eq!(
        (st.marked.len(), st.range, st.cut.len()),
        (0, None, 0),
        "{st:?}"
    );
}

#[test]
fn the_status_bar_reads_the_location_n_of_m_and_the_keys_hint() {
    let l = filed();
    let mut st = MenuState::default();
    let status = |l: &Live, st: &MenuState| scene(l, st).screen.unwrap().shell.status;
    let s = status(&l, &st);
    assert_eq!(
        (s.location.as_str(), s.position.as_str(), s.extra.as_str()),
        ("Recent", "1 of 3", "")
    );
    assert_eq!(
        s.hints,
        [Hint {
            key: KeyBtn::Keys,
            label: "keys".into()
        }]
    );
    key(&mut st, &l, "j");
    assert_eq!(status(&l, &st).position, "2 of 3");
    click(&mut st, &l, Click::Collection(3));
    assert_eq!(
        status(&l, &st).position,
        "0 of 0",
        "School (row 3) is empty"
    );
}

#[test]
fn a_toast_shows_again_when_said_again_and_a_key_leaves_it() {
    let l = filed();
    let mut st = focused(&l, SideItem::Collection(0));
    keys(&mut st, &l, &["d", "d"]);
    let first = scene(&l, &st).toast.unwrap();
    assert_eq!(first.text, "Inbox can't be deleted");
    key(&mut st, &l, "k");
    assert_eq!(scene(&l, &st).toast, Some(first.clone()));
    key(&mut st, &l, "j");
    keys(&mut st, &l, &["d", "d"]);
    let again = scene(&l, &st).toast.unwrap();
    assert_eq!(again.text, first.text);
    assert_ne!(again.serial, first.serial, "a new toast, so it shows again");
}

#[test]
fn u_is_ignored_in_a_text_field_and_under_the_keys_sheet() {
    let l = filed();
    let mut st = MenuState::default();
    assert_eq!(
        keys(&mut st, &l, &["u", "ctrl-r"]),
        [Action::Undo, Action::Redo]
    );
    assert_eq!(keys(&mut st, &l, &["/", "u"]), []);
    assert_eq!(st.filter.as_deref(), Some("u"));
    key(&mut st, &l, "escape");
    click(&mut st, &l, Click::AddCollection);
    assert_eq!(keys(&mut st, &l, &["u", "ctrl-r"]), []);
    assert_eq!(st.text, "u");
    key(&mut st, &l, "escape");
    let mut st = MenuState::default();
    key(&mut st, &l, "?");
    let k = scene(&l, &st).keys.expect("the keys sheet is up");
    assert_eq!(k.title, "Keys");
    assert_eq!(
        k.groups
            .iter()
            .map(|g| g.title.as_str())
            .collect::<Vec<_>>(),
        ["Keys here", "On a collection", "Everywhere"]
    );
    assert_eq!(k.groups[2].rows[0], ("u".into(), "Undo".into()));
    assert_eq!(keys(&mut st, &l, &["u", "ctrl-r", "j", "d", "d"]), []);
    assert_eq!(st.ws, None, "j did not move");
    key(&mut st, &l, "escape");
    assert!(scene(&l, &st).keys.is_none());
    key(&mut st, &l, "?");
    key(&mut st, &l, "?");
    assert!(!st.keys);
    key(&mut st, &l, "?");
    click(&mut st, &l, Click::SheetKeys);
    assert!(!st.keys);
}

#[test]
fn the_cursor_stays_on_its_canvas_when_another_becomes_the_newest() {
    let mut l = filed();
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Nav(0));
    let open = |st: &mut MenuState, l: &Live| match key(st, l, "enter") {
        Some(Action::Open { project, .. }) => project,
        other => panic!("{other:?}"),
    };
    click(&mut st, &l, Click::List);
    let first = open(&mut st, &l);
    let other = (l.projects.to_mut().iter_mut())
        .find(|p| p.id != first && p.state == clerse_protocol::ItemState::Active)
        .unwrap();
    other.restored_at = Some(i64::MAX);
    assert_eq!(open(&mut st, &l), first);
}
