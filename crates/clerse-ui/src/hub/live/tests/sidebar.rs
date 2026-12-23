//! The sidebar (H2b): collections with counts, the name field, collapse, keyboard
//! focus, reorder and delete, the daemon card, the status bar.
use super::*;

/// Collections with ids 1.. in list order (the Inbox first, as the daemon lists them).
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

/// Inbox (1), Clerse (2), Desktop (3), School (4, empty). alpha and the archived beta are in
/// Clerse, gamma in the Inbox, delta in Desktop. Chats: alpha 2, beta 1, gamma 1, delta 0.
fn filed() -> Live {
    let mut ns = turn(1, None, "a1", NOW - MIN);
    ns.extend(turn(3, None, "a2", NOW - MIN));
    let mut l = live(vec![
        (project(1, "alpha", 0), ns),
        (project(2, "beta", 0), turn(5, None, "b", NOW - 2 * MIN)),
        (project(3, "gamma", 0), turn(7, None, "c", NOW - 3 * MIN)),
        (project(4, "delta", 0), vec![]),
    ]);
    l.collections = collections(&["Inbox", "Clerse", "Desktop", "School"]);
    l.projects[0].collection_id = 2;
    l.projects[1].collection_id = 2;
    l.projects[1].state = ItemState::Archived;
    l.projects[3].collection_id = 3;
    l.canvas = Some(1);
    l
}

fn sidebar_of(l: &Live, st: &MenuState) -> Sidebar {
    scene(l, st).screen.unwrap().shell.sidebar
}

/// The sidebar's focus as the scene draws it.
fn focus(l: &Live, st: &MenuState) -> Option<SideItem> {
    sidebar_of(l, st).focus
}

fn rows(rs: &[NavRow]) -> Vec<(&str, Option<u32>, bool)> {
    rs.iter()
        .map(|r| (r.label.as_str(), r.count, r.current))
        .collect()
}

/// A state with the keyboard in the sidebar on `item`: from the top (New), down.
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
    // Every collection counts its workspaces that are not archived, and shows 0 too (a call: the
    // preview hides 0 on its seeded rows).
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
    // The daemon card: canvases not archived; chats in every workspace.
    assert_eq!(sb.daemon, "Daemon running");
    assert_eq!(sb.daemon_detail, "3 canvases, 4 chats");
    // A pending request is the Waiting badge; no canvas dims the Canvas row; offline the card
    // says the daemon stopped.
    l.pending
        .push(req("r1", 3, 7, "Bash", json!({"command": "ls"})));
    l.canvas = None;
    l.connected = false;
    let sb = sidebar_of(&l, &st);
    assert_eq!((sb.waiting.count, sb.waiting.alert), (Some(1), true));
    assert!(sb.canvas_off);
    assert_eq!(sb.daemon, "Daemon stopped");
    // Not when one runs that this window can't work with.
    l.unreachable = Some(NoDaemon::Newer { replaced: true });
    assert_eq!(sidebar_of(&l, &st).daemon, "Other version runs");
    l.unreachable = Some(NoDaemon::Starting(None));
    assert_eq!(sidebar_of(&l, &st).daemon, "Daemon starting");
    l.unreachable = None;
    // H2b review: Waiting is never the current row, not even with its sheet open.
    // H6: the sheet sits over the list, so the list's location (Recent) stays current behind
    // it (menu.js `go('inbox')` sets only the overlay).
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
    // One canvas with one chat reads singular.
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
    // Clerse lists alpha, not the archived beta.
    let h = &sc.main;
    assert_eq!(names(h), ["alpha"]);
    assert_eq!(h.title, "Clerse");
    assert_eq!(sc.shell.status.location, "Clerse");
    assert_eq!(sc.shell.top.search_placeholder, "Search Clerse");
    assert_eq!(
        sc.shell.top.search_key, None,
        "menu.js has no keycap in the box"
    );
    assert!(sc.shell.sidebar.collections[1].current);
    assert!(!sc.shell.sidebar.nav[0].current);
    // `dd` archives in a collection as in Recent (the list has the keys after a press on it).
    // Rewritten (H4a): the label counts the canvases, it no longer names one.
    click(&mut st, &l, Click::List);
    let a = keys(&mut st, &l, &["d", "d"]);
    assert!(matches!(&a[..], [Action::Do { label, .. }] if label == "archive 1 canvas"));
    // Deleted elsewhere: the location reads Recent.
    l.collections.remove(1);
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
    // `b` is not the toggle any more (menu.js: `[`).
    key(&mut st, &l, "b");
    assert_eq!(state(&st), (false, false));
    // Under 960 px the sidebar shows icons; `[` opens it all the same, `[` again collapses it.
    st.narrow = true;
    key(&mut st, &l, "[");
    assert_eq!(state(&st), (false, true));
    key(&mut st, &l, "[");
    assert_eq!(state(&st), (true, false));
    click(&mut st, &l, Click::Sidebar);
    assert_eq!(state(&st), (false, true));
    // Typing `[` into the filter is text, not the toggle.
    keys(&mut st, &l, &["/", "["]);
    assert_eq!(
        (state(&st), st.filter.as_deref()),
        ((false, true), Some("["))
    );
}

#[test]
fn new_collection_opens_the_name_field_enter_adds_and_esc_or_a_click_away_cancels() {
    let l = filed();
    let mut st = MenuState::default();
    let field = |st: &MenuState| sidebar_of(&l, st).name_field;
    assert_eq!(click(&mut st, &l, Click::AddCollection), None);
    assert_eq!(field(&st).as_deref(), Some(""));
    // Every key is text while it is open, `[`, `j` and `d` too.
    keys(
        &mut st,
        &l,
        &[" ", "R", "e", "[", "j", "d", "x", "backspace", " "],
    );
    assert_eq!(field(&st).as_deref(), Some(" Re[jd "));
    assert!(!sidebar_of(&l, &st).collapsed);
    // Typing leaves the sidebar as the click drew it (menu.js does not redraw under a field):
    // Recent stays the pill, no focus mark on "New collection".
    let sb = sidebar_of(&l, &st);
    assert_eq!((sb.focus, sb.nav[0].current), (None, true));
    // Enter adds it (trimmed) and closes the field; the keyboard's mark is back.
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(Action::Send(Call::CollectionAdd {
            name: "Re[jd".into()
        }))
    );
    assert_eq!(field(&st), None);
    assert_eq!(sidebar_of(&l, &st).focus, Some(SideItem::AddCollection));
    // A name the list already has: nothing is sent, and it stays in the field.
    click(&mut st, &l, Click::AddCollection);
    keys(&mut st, &l, &["C", "l", "e", "r", "s", "e"]);
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert_eq!(field(&st).as_deref(), Some("Clerse"));
    assert_eq!(st.toast_text(), Some("A collection already has that name"));
    key(&mut st, &l, "escape");
    // Nothing typed: nothing is sent.
    click(&mut st, &l, Click::AddCollection);
    keys(&mut st, &l, &[" ", " "]);
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert_eq!(field(&st), None);
    // Esc cancels, and the next field starts empty.
    click(&mut st, &l, Click::AddCollection);
    keys(&mut st, &l, &["x", "y"]);
    assert_eq!(key(&mut st, &l, "escape"), None);
    assert_eq!(field(&st), None);
    click(&mut st, &l, Click::AddCollection);
    assert_eq!(field(&st).as_deref(), Some(""));
    // A press anywhere else cancels it too.
    key(&mut st, &l, "z");
    assert_eq!(click(&mut st, &l, Click::FieldAway), None);
    assert_eq!(field(&st), None);
    assert_eq!(st.editing, Editing::None);
}

#[test]
fn new_collection_on_the_icon_sidebar_opens_it_first() {
    let l = filed();
    let mut st = MenuState {
        sidebar_collapsed: true,
        ..MenuState::default()
    };
    click(&mut st, &l, Click::AddCollection);
    let sb = sidebar_of(&l, &st);
    assert_eq!((sb.collapsed, sb.name_field.as_deref()), (false, Some("")));
    // In a narrow window too (menu.js: under 960 px the field used to open hidden).
    let mut st = MenuState {
        narrow: true,
        ..MenuState::default()
    };
    click(&mut st, &l, Click::AddCollection);
    let sb = sidebar_of(&l, &st);
    assert_eq!(
        (sb.collapsed, sb.wide_anyway, sb.name_field.as_deref()),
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
    // While the sidebar has the keyboard the list's cursor row goes quiet (still its cursor).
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
    // ctrl-l gives the list the keys; ctrl-h comes back to the row it was on.
    key(&mut st, &l, "ctrl-l");
    assert_eq!((st.zone, focus(&l, &st)), (Zone::List, None));
    assert!(!home_of(&l, &st).table.quiet);
    key(&mut st, &l, "ctrl-h");
    assert_eq!(focus(&l, &st), Some(Nav(0)));
    // The pointer moving hides the mark (the keyboard is not in use); a key brings it back.
    assert_eq!(click(&mut st, &l, Click::Pointer), None);
    assert_eq!(focus(&l, &st), None);
    assert!(!home_of(&l, &st).table.quiet);
    assert_eq!(st.zone, Zone::Side, "the sidebar keeps the keys");
    key(&mut st, &l, "j");
    assert_eq!(focus(&l, &st), Some(Nav(1)));
    // Over Waiting the sidebar takes no keys (menu.js: Waiting is an overlay).
    // (The click on the Waiting row gave the sidebar the keys, as any row click does; hand them
    // to the list to see ctrl-h take nothing back.)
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
    assert_eq!(key(&mut st, &l, "enter"), Some(Action::PickFolder));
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
    // A `Click` / `SideItem` holds a row index, a `HomeView` a collection id: row 2 is Desktop
    // (id 3), row 3 School (id 4).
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
    // A press on the list (a row, or the card around it) gives the list the keys.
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
    l.canvas = None;
    assert_eq!(click(&mut st, &l, Click::Canvas), None);
    assert_eq!(st.toast_text(), Some("No canvas yet: + New adds one"));
}

#[test]
fn double_angle_brackets_move_the_focused_collection_and_the_inbox_stays_first() {
    let mut l = filed();
    // Desktop (id 3) is at index 2: `< <` moves it to 1, `> >` to 3; each undo moves it back.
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
    // The two presses must be the same key, in a row.
    assert!(keys(&mut st, &l, &["<", ">", "<", "j", "k", "<"]).is_empty());
    // Refused silently: nothing moves before the Inbox, the Inbox never moves, nothing moves
    // past the end, and only a collection moves.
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
    // The daemon's answer re-orders the list: the focus stays on Desktop.
    let mut st = focused(&l, SideItem::Collection(2));
    let desktop = l.collections.remove(2);
    l.collections.insert(1, desktop);
    assert_eq!(focus(&l, &st), Some(SideItem::Collection(1)));
    assert_eq!(key(&mut st, &l, "j"), None);
    assert_eq!(focus(&l, &st), Some(SideItem::Collection(2)), "now Clerse");
}

#[test]
fn dd_deletes_the_focused_collection_into_the_inbox_and_the_inbox_refuses() {
    let l = filed();
    // Clerse (id 2) holds alpha and the archived beta: both are in the undo until the daemon's
    // answer names what moved.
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
    // Rewritten (H2b review): until the answer nothing is said and Home stays put; the focus
    // moves to the next row at once.
    assert_eq!(st.toast, None);
    assert_eq!(st.home_view, HomeView::Collection(2));
    assert_eq!(st.side, Some(SideFocus::View(HomeView::Collection(3))));
    // The answer: the toast counts what the daemon moved; the viewed collection went, so Home
    // shows Recent.
    collection_deleted(&mut st, 2, 2);
    assert_eq!(
        st.toast_text(),
        Some("Deleted Clerse, 2 canvases moved to Inbox · u undoes")
    );
    assert_eq!(st.home_view, HomeView::Recent);
    // One canvas, and none. The last collection hands the focus to New collection.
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
    // An answer no `d d` waits for (a redo, `ctrl-r`): it says nothing of its own.
    let mut st = MenuState::default();
    collection_deleted(&mut st, 2, 1);
    assert_eq!(st.toast, None);
    // Refused: the focus goes back to the collection (the error itself is the Model's toast);
    // Home was never changed.
    let mut st = focused(&l, SideItem::Collection(2));
    st.home_view = HomeView::Collection(3);
    keys(&mut st, &l, &["d", "d"]);
    collection_refused(&mut st, 3);
    let desktop = Some(SideFocus::View(HomeView::Collection(3)));
    assert_eq!((st.side, st.home_view), (desktop, HomeView::Collection(3)));
    assert_eq!(st.toast, None);
    // Unless the keyboard moved on meanwhile: it stays where the user put it.
    keys(&mut st, &l, &["d", "d", "j"]);
    let moved_to = st.side;
    collection_refused(&mut st, 3);
    assert_eq!(st.side, moved_to);
    // The Inbox can't be deleted: a toast, no call.
    let mut st = focused(&l, SideItem::Collection(0));
    assert!(keys(&mut st, &l, &["d", "d"]).is_empty());
    assert_eq!(st.toast_text(), Some("Inbox can't be deleted"));
    // On any other row `d` does nothing; a key between the two d's cancels.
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
    // A viewed collection stays (menu.js keeps `S.coll`).
    st.home_view = HomeView::Collection(3);
    st.opened();
    assert_eq!(st.home_view, HomeView::Collection(3));
    // H4a: marks, the range and the cut start afresh (menu.js `open()`).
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
            keys: "?".into(),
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
    // A key does not take it down (the view does, after TOAST_MS).
    key(&mut st, &l, "k");
    assert_eq!(scene(&l, &st).toast, Some(first.clone()));
    key(&mut st, &l, "j");
    keys(&mut st, &l, &["d", "d"]);
    let again = scene(&l, &st).toast.unwrap();
    assert_eq!(again.text, first.text);
    assert_ne!(again.serial, first.serial, "a new toast, so it shows again");
}

/// H8b: `u` and `ctrl-r` are the Hub's undo and redo, except where they are text
/// (the filter, the collection name) or under the `?` sheet, which is modal.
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
    // The list's keys sheet: `?` shows it, nothing acts under it, `?` or Esc closes it.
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
    // A press on its dim closes it.
    key(&mut st, &l, "?");
    click(&mut st, &l, Click::SheetKeys);
    assert!(!st.keys);
}

/// A canvas that comes to the top of the list does not get under the cursor.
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
    let other = (l.projects.iter_mut())
        .find(|p| p.id != first && p.state == clerse_protocol::ItemState::Active)
        .unwrap();
    other.restored_at = Some(i64::MAX);
    assert_eq!(open(&mut st, &l), first);
}
