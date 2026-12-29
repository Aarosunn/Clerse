use super::*;

fn filed() -> Live<'static> {
    let mut l = three();
    l.collections.to_mut().push(Collection {
        id: 2,
        name: "Work".into(),
        position: 1,
    });
    l.projects.to_mut()[0].collection_id = 2;
    let mut delta = project(4, "delta", 0);
    delta.state = ItemState::Archived;
    l.projects.to_mut().push(delta);
    l
}

fn fresh(l: &mut Live, collection_id: CollectionId) -> Project {
    let p = Project {
        collection_id,
        ..project(9, "fresh", NOW)
    };
    l.projects.to_mut().push(p.clone());
    p
}

#[test]
fn a_new_canvas_goes_to_the_viewed_collection_else_the_inbox() {
    let l = filed();
    for (click, want) in [
        (Click::Nav(0), None),
        (Click::Nav(1), None),
        (Click::Collection(1), Some(2)),
    ] {
        let mut st = MenuState::default();
        click_on(&mut st, &l, click.clone());
        assert_eq!(begin(&mut st, &l).0, want, "{click:?}");
    }
}

#[test]
fn a_new_canvas_is_the_cursors_row_at_the_top_of_recent_and_stays_shut() {
    let mut l = filed();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["j", "/", "a"]);
    let (_, before) = begin(&mut st, &l);
    let p = fresh(&mut l, INBOX);
    added(&mut st, &l, &p, before);
    assert_eq!((st.filter.as_deref(), st.editing), (None, Editing::None));
    let h = home_of(&l, &st);
    assert_eq!(names(&h)[0], "fresh");
    assert_eq!(h.table.rows().position(|r| r.cursor), Some(0));
    assert_eq!((st.toast_text(), st.opening), (None, None));
    assert_eq!(open_timer(&mut st), None);
}

#[test]
fn a_new_canvas_from_archive_shows_in_recent_and_from_a_collection_stays_there() {
    let mut l = filed();
    let mut st = MenuState::default();
    click_on(&mut st, &l, Click::Nav(1));
    let (_, before) = begin(&mut st, &l);
    let p = fresh(&mut l, INBOX);
    added(&mut st, &l, &p, before);
    assert_eq!(st.home_view, HomeView::Recent);

    let mut l = filed();
    let mut st = MenuState::default();
    click_on(&mut st, &l, Click::Collection(1));
    let (c, before) = begin(&mut st, &l);
    let p = fresh(&mut l, c.unwrap());
    added(&mut st, &l, &p, before);
    assert_eq!(st.home_view, HomeView::Collection(2));
    let h = home_of(&l, &st);
    assert_eq!(names(&h), ["fresh", "alpha"]);
    assert_eq!(h.table.rows().position(|r| r.cursor), Some(0));
}

#[test]
fn an_existing_canvas_is_shown_in_recent_said_and_opened_after_the_toast() {
    let l = filed();
    let mut st = MenuState::default();
    click_on(&mut st, &l, Click::Collection(1));
    keys(&mut st, &l, &["/", "x", "enter"]);
    assert_eq!(st.filter.as_deref(), Some("x"));
    let (_, before) = begin(&mut st, &l);
    added(&mut st, &l, &l.projects[0].clone(), before);
    assert_eq!(
        (st.home_view, st.filter.as_deref()),
        (HomeView::Recent, None)
    );
    let h = home_of(&l, &st);
    let cur = h.table.rows().find(|r| r.cursor).unwrap();
    assert_eq!(cur.name, "alpha");
    assert_eq!(
        st.toast_text(),
        Some("Already a canvas in Work, opening it")
    );
    let serial = open_timer(&mut st).unwrap();
    assert_eq!(open_timer(&mut st), None);
    assert_eq!(open_due(&mut st, serial + 1), None);
    assert_eq!(
        open_due(&mut st, serial),
        Some(Action::Open {
            project: 1,
            node: None
        })
    );
    assert_eq!(open_due(&mut st, serial), None);
}

#[test]
fn an_archived_canvas_says_it_was_restored() {
    let mut l = filed();
    let mut st = MenuState::default();
    click_on(&mut st, &l, Click::Nav(1));
    let (_, before) = begin(&mut st, &l);
    l.projects.to_mut()[3].state = ItemState::Active;
    l.projects.to_mut()[3].restored_at = Some(NOW);
    let p = l.projects[3].clone();
    added(&mut st, &l, &p, before);
    assert_eq!(st.home_view, HomeView::Recent);
    assert_eq!(
        st.toast_text(),
        Some("Already a canvas in Inbox, restored from Archive, opening it")
    );
    let h = home_of(&l, &st);
    assert_eq!(names(&h)[0], "delta");
    assert_eq!(h.table.rows().position(|r| r.cursor), Some(0));
    assert!(st.opening.is_some());
}

#[test]
fn a_second_existing_canvas_replaces_the_first_opening() {
    let l = filed();
    let mut st = MenuState::default();
    let mut serials = vec![];
    for i in [0, 1] {
        let (_, before) = begin(&mut st, &l);
        added(&mut st, &l, &l.projects[i].clone(), before);
        serials.push(open_timer(&mut st).unwrap());
    }
    assert_eq!(open_due(&mut st, serials[0]), None);
    assert!(matches!(
        open_due(&mut st, serials[1]),
        Some(Action::Open { project: 2, .. })
    ));
}

fn begin(st: &mut MenuState, l: &Live) -> (Option<CollectionId>, Adding) {
    let call = begin_add(st, l, "/home/me/picked".into());
    let Call::ProjectAdd { collection_id, .. } = call else {
        panic!("{call:?}")
    };
    (collection_id, add_answered(st, &call).expect("in flight"))
}

#[test]
fn an_answered_add_leaves_nothing_open_and_the_list_has_the_keys() {
    for (layer, existing) in [Layer::None, Layer::Settings, Layer::Waiting]
        .into_iter()
        .flat_map(|layer| [(layer, false), (layer, true)])
    {
        let mut l = filed();
        let mut st = MenuState::default();
        keys(&mut st, &l, &["ctrl-h"]);
        assert_eq!(st.zone, Zone::Side);
        let (_, before) = begin(&mut st, &l);
        st.layer = layer;
        st.keys = true;
        st.sheet.keys = true;
        st.editing = Editing::Why;
        st.text = "not now".into();
        let p = match existing {
            true => l.projects[1].clone(),
            false => fresh(&mut l, INBOX),
        };
        added(&mut st, &l, &p, before);
        assert_eq!(
            (st.layer, st.editing, st.text.as_str(), st.zone),
            (Layer::None, Editing::None, "", Zone::List),
            "{layer:?}, existing: {existing}"
        );
        let keys_sheet = match layer {
            Layer::Settings => st.sheet.keys,
            _ => st.keys,
        };
        assert!(!keys_sheet, "{layer:?}");
        assert_eq!(st.ws, Some(p.id));
    }
}

#[test]
fn a_later_add_drops_the_opening_that_was_waiting() {
    let mut l = filed();
    let mut st = MenuState::default();
    let (_, before) = begin(&mut st, &l);
    added(&mut st, &l, &l.projects[0].clone(), before);
    let serial = open_timer(&mut st).unwrap();
    begin(&mut st, &l);
    assert_eq!(st.opening, None, "dropped when the next add goes out");
    assert_eq!(open_due(&mut st, serial), None);

    let (_, first) = begin(&mut st, &l);
    let (_, second) = begin(&mut st, &l);
    added(&mut st, &l, &l.projects[0].clone(), first);
    let serial = open_timer(&mut st).unwrap();
    let p = fresh(&mut l, INBOX);
    added(&mut st, &l, &p, second);
    assert_eq!(st.opening, None);
    assert_eq!(open_due(&mut st, serial), None);
}

#[test]
fn opening_waiting_or_settings_cancels_the_pending_open() {
    for c in [Click::Waiting, Click::Settings, Click::Daemon] {
        let l = filed();
        let mut st = MenuState::default();
        let (_, before) = begin(&mut st, &l);
        added(&mut st, &l, &l.projects[0].clone(), before);
        let serial = open_timer(&mut st).unwrap();
        click_on(&mut st, &l, c.clone());
        assert_ne!(st.layer, Layer::None, "{c:?}");
        assert_eq!(st.opening, None, "{c:?}");
        assert_eq!(open_due(&mut st, serial), None, "{c:?}");
    }
}

#[test]
fn the_pending_open_waits_for_nothing_over_the_list() {
    let set: [fn(&mut MenuState); 4] = [
        |st| st.layer = Layer::Waiting,
        |st| st.layer = Layer::Settings,
        |st| st.keys = true,
        |st| st.editing = Editing::Filter,
    ];
    for (i, over) in set.into_iter().enumerate() {
        let l = filed();
        let mut st = MenuState::default();
        let (_, before) = begin(&mut st, &l);
        added(&mut st, &l, &l.projects[0].clone(), before);
        let serial = open_timer(&mut st).unwrap();
        over(&mut st);
        assert_eq!(open_due(&mut st, serial), None, "case {i}");
        assert_eq!(st.opening, None, "case {i}: dropped");
    }
}

#[test]
fn an_add_ends_the_range() {
    let mut l = filed();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["v", "j"]);
    let (_, before) = begin(&mut st, &l);
    assert_eq!(st.range, None);
    assert_eq!(st.marked, BTreeSet::from([3, 2]));
    keys(&mut st, &l, &["v"]);
    let p = fresh(&mut l, INBOX);
    added(&mut st, &l, &p, before);
    assert_eq!(st.range, None);
    assert_eq!(st.marked, BTreeSet::from([3, 2]));
}

#[test]
fn a_new_canvas_from_waiting_or_settings_goes_to_the_inbox_and_recent() {
    for over in [Click::Waiting, Click::Settings] {
        let mut l = filed();
        let mut st = MenuState::default();
        click_on(&mut st, &l, Click::Collection(1));
        click(&mut st, &l, over.clone());
        let (c, before) = begin(&mut st, &l);
        assert_eq!(c, None, "{over:?}");
        let p = fresh(&mut l, INBOX);
        added(&mut st, &l, &p, before);
        assert_eq!(st.home_view, HomeView::Recent, "{over:?}");
        let h = home_of(&l, &st);
        assert_eq!(h.table.rows().find(|r| r.cursor).unwrap().name, "fresh");
    }
}

#[test]
fn new_is_ignored_while_a_sheet_or_a_field_is_open() {
    let l = filed();
    let mut st = MenuState::default();
    assert!(can_add(&st));
    for layer in [Layer::Settings, Layer::Waiting] {
        st.layer = layer;
        assert!(!can_add(&st));
        assert_eq!(click(&mut st, &l, Click::New), None, "{layer:?}");
        assert_eq!(st.editing, Editing::None, "{layer:?}");
    }
    let mut st = MenuState {
        keys: true,
        ..MenuState::default()
    };
    assert!(!can_add(&st));
    assert_eq!(click(&mut st, &l, Click::New), None);
    for e in [Editing::Why, Editing::Collection] {
        let mut st = MenuState {
            editing: e,
            ..MenuState::default()
        };
        assert!(!can_add(&st));
        assert_eq!(click(&mut st, &l, Click::New), None, "{e:?}");
        assert_eq!(st.editing, e);
    }
    let mut st = MenuState::default();
    keys(&mut st, &l, &["/", "a"]);
    assert_eq!(click(&mut st, &l, Click::New), None);
    assert_eq!(st.editing, Editing::Project);
}

#[test]
fn adds_in_flight_are_matched_by_their_call() {
    let mut l = filed();
    let mut st = MenuState::default();
    let first = begin_add(&mut st, &l, "/a".into());
    l.projects.to_mut()[3].state = ItemState::Active;
    let second = begin_add(&mut st, &l, "/b".into());
    let other = Call::ProjectAdd {
        path: "/c".into(),
        collection_id: None,
    };
    assert_eq!(add_answered(&mut st, &other), None);
    let b = add_answered(&mut st, &second).unwrap();
    let a = add_answered(&mut st, &first).unwrap();
    assert_ne!(a, b, "delta was archived when the first went out only");
    assert_eq!(add_answered(&mut st, &first), None, "answered once");
    assert!(st.adding.is_empty());
}

fn click_on(st: &mut MenuState, l: &Live, c: Click) {
    click(st, l, c);
    click(st, l, Click::List);
}
