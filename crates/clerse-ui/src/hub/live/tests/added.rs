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
        assert_eq!(begin_add(&mut st, &l), want, "{click:?}");
    }
}

#[test]
fn a_new_canvas_is_the_cursors_row_at_the_top_of_recent_and_stays_shut() {
    let mut l = filed();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["j", "/", "a"]);
    let before = {
        begin_add(&mut st, &l);
        st.adding.take().unwrap()
    };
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
    begin_add(&mut st, &l);
    let p = fresh(&mut l, INBOX);
    let before = st.adding.take().unwrap();
    added(&mut st, &l, &p, before);
    assert_eq!(st.home_view, HomeView::Recent);

    let mut l = filed();
    let mut st = MenuState::default();
    click_on(&mut st, &l, Click::Collection(1));
    let c = begin_add(&mut st, &l).unwrap();
    let p = fresh(&mut l, c);
    let before = st.adding.take().unwrap();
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
    keys(&mut st, &l, &["/", "x", "escape"]);
    let before = {
        begin_add(&mut st, &l);
        st.adding.take().unwrap()
    };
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
    begin_add(&mut st, &l);
    let before = st.adding.take().unwrap();
    // The restore's `project_updated` may land before the answer: what counts is the call's
    // time.
    l.projects[3].state = ItemState::Active;
    let p = l.projects[3].clone();
    added(&mut st, &l, &p, before);
    assert_eq!(st.home_view, HomeView::Recent);
    assert_eq!(
        st.toast_text(),
        Some("Already a canvas in Inbox, restored from Archive, opening it")
    );
    let h = home_of(&l, &st);
    assert_eq!(h.table.rows().find(|r| r.cursor).unwrap().name, "delta");
    assert!(st.opening.is_some());
}

/// A later add replaces the opening: the first timer opens nothing.
#[test]
fn a_second_existing_canvas_replaces_the_first_opening() {
    let l = filed();
    let mut st = MenuState::default();
    let mut serials = vec![];
    for i in [0, 1] {
        begin_add(&mut st, &l);
        let before = st.adding.take().unwrap();
        added(&mut st, &l, &l.projects[i].clone(), before);
        serials.push(open_timer(&mut st).unwrap());
    }
    assert_eq!(open_due(&mut st, serials[0]), None);
    assert!(matches!(
        open_due(&mut st, serials[1]),
        Some(Action::Open { project: 2, .. })
    ));
}

fn click_on(st: &mut MenuState, l: &Live, c: Click) {
    click(st, l, c);
    click(st, l, Click::List);
}
