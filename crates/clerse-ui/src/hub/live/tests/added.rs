//! H8a: the Hub's New, after the folder picker (hub-spec 6).
use super::*;

/// alpha, beta, gamma (newest) plus an archived delta, filed: alpha in Work, the rest in the
/// Inbox.
fn filed() -> Live {
    let mut l = three();
    l.collections.push(Collection {
        id: 2,
        name: "Work".into(),
        position: 1,
    });
    l.projects[0].collection_id = 2;
    let mut delta = project(4, "delta", 0);
    delta.state = ItemState::Archived;
    l.projects.push(delta);
    l
}

/// The daemon's new canvas: made now, so newest of all.
fn fresh(l: &mut Live, collection_id: CollectionId) -> Project {
    let p = Project {
        collection_id,
        ..project(9, "fresh", NOW)
    };
    l.projects.push(p.clone());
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
    // No toast, nothing to open, nothing to undo.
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
    // alpha (in Work): the daemon answers the canvas it has for the path.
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
    // One timer per opening; it opens only the opening it was started for.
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
    // The restore's `project_updated` may land before the answer: what counts is the call's
    // time.
    l.projects[3].state = ItemState::Active;
    l.projects[3].restored_at = Some(NOW);
    let p = l.projects[3].clone();
    added(&mut st, &l, &p, before);
    assert_eq!(st.home_view, HomeView::Recent);
    assert_eq!(
        st.toast_text(),
        Some("Already a canvas in Inbox, restored from Archive, opening it")
    );
    // Restored now: the top of Recent, though it has no message newer than the others'.
    let h = home_of(&l, &st);
    assert_eq!(names(&h)[0], "delta");
    assert_eq!(h.table.rows().position(|r| r.cursor), Some(0));
    assert!(st.opening.is_some());
}

/// A later add replaces the opening: the first timer opens nothing.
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

/// The Hub asks the folder picker's answer to be added: the collection it files a new canvas in,
/// and its snapshot as the daemon's answer finds it.
fn begin(st: &mut MenuState, l: &Live) -> (Option<CollectionId>, Adding) {
    let call = begin_add(st, l, "/home/me/picked".into());
    let Call::ProjectAdd { collection_id, .. } = call else {
        panic!("{call:?}")
    };
    (collection_id, add_answered(st, &call).expect("in flight"))
}

/// H8afix: whatever was open when the add went out (a sheet, a text field, the sidebar's keys)
/// is closed when its answer comes, new canvas or existing: Enter then opens the
/// canvas under the cursor, and never answers a request behind it.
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
        // Opened while the picker was up.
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
        // The closed sheet's own keys sheet went with it (on the list: the list's `?` sheet).
        let keys_sheet = match layer {
            Layer::Settings => st.sheet.keys,
            _ => st.keys,
        };
        assert!(!keys_sheet, "{layer:?}");
        assert_eq!(st.ws, Some(p.id));
    }
}

/// H8afix: an existing canvas waiting to open is dropped by the next add, sent or answered: its
/// timer must not open it behind the new canvas.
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

    // Two adds out at once; the existing one's answer comes first.
    let (_, first) = begin(&mut st, &l);
    let (_, second) = begin(&mut st, &l);
    added(&mut st, &l, &l.projects[0].clone(), first);
    let serial = open_timer(&mut st).unwrap();
    let p = fresh(&mut l, INBOX);
    added(&mut st, &l, &p, second);
    assert_eq!(st.opening, None);
    assert_eq!(open_due(&mut st, serial), None);
}

/// MERGE-C doubt: opening Waiting or Settings while an existing canvas waits out its toast
/// cancels that open: its timer must not close the sheet the user just opened.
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

/// Hfix: the timer opens the canvas only while nothing is open over the list (a sheet, the
/// list's `?` sheet, a text field): the user moved on, and the opening is dropped.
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

/// H8afix: the cursor jumps to the added canvas, so a live `v` range ends when the add goes out
/// (its rows join the marks) and one started while the picker was up is dropped.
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

/// H8afix (hub-spec 6: the viewed collection, else the Inbox): from Waiting or over the settings
/// sheet no collection is viewed, though Home behind still names one; the new canvas goes to the
/// Inbox and the Hub lands on Recent, where it shows.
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

/// H8afix: New is a click away from nothing open: not over a sheet (Settings, Waiting) or while a text
/// field other than the filter (which the click ends) takes the keys.
#[test]
fn new_is_ignored_while_a_sheet_or_a_field_is_open() {
    let l = filed();
    let mut st = MenuState::default();
    assert!(can_add(&st));
    for layer in [Layer::Settings, Layer::Waiting] {
        st.layer = layer;
        assert!(!can_add(&st));
        assert_eq!(click(&mut st, &l, Click::New), None, "{layer:?}");
    }
    // The list's own `?` sheet is modal: New waits for it to close.
    let mut st = MenuState {
        keys: true,
        ..MenuState::default()
    };
    assert!(!can_add(&st));
    assert_eq!(click(&mut st, &l, Click::New), None);
    for e in [Editing::Why, Editing::Model, Editing::Collection] {
        let mut st = MenuState {
            editing: e,
            ..MenuState::default()
        };
        assert!(!can_add(&st));
        assert_eq!(click(&mut st, &l, Click::New), None, "{e:?}");
    }
    let mut st = MenuState::default();
    keys(&mut st, &l, &["/", "a"]);
    assert_eq!(click(&mut st, &l, Click::New), Some(Action::PickFolder));
}

/// H8afix: each add in flight is answered with the snapshot taken when it went out, matched by
/// its call; one never answered (refused, never sent) is dropped with its call.
#[test]
fn adds_in_flight_are_matched_by_their_call() {
    let mut l = filed();
    let mut st = MenuState::default();
    let first = begin_add(&mut st, &l, "/a".into());
    l.projects[3].state = ItemState::Active;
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
