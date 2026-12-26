use super::*;
use clerse_protocol::ProjectPatch;

fn busy_five() -> Live<'static> {
    let mut l = five();
    l.activity.to_mut().insert(2, Some(NOW - MIN));
    l.pending
        .to_mut()
        .push(req("r1", 3, 5, "Bash", json!({"command": "cargo test"})));
    l
}

fn looks(l: &Live, st: &MenuState) -> (Vec<String>, Vec<String>) {
    let h = home_of(l, st);
    let pick = |f: fn(&WsRow) -> bool| -> Vec<String> {
        h.table
            .rows()
            .filter(|r| f(r))
            .map(|r| r.name.clone())
            .collect()
    };
    (pick(|r| r.marked), pick(|r| r.cut))
}

fn cursor(l: &Live, st: &MenuState) -> String {
    scene(l, st).cursors()[0].clone()
}

fn updates(calls: &[Call]) -> &[ProjectPatch] {
    match calls {
        [Call::ProjectUpdateMany { updates }] => updates,
        c => panic!("{c:?}"),
    }
}

fn many(a: &Action) -> (&str, &[ProjectPatch], &[ProjectPatch]) {
    match a {
        Action::Do { label, undo, redo } => (label, updates(redo), updates(undo)),
        a => panic!("{a:?}"),
    }
}

fn state(project_id: ProjectId, s: ItemState) -> ProjectPatch {
    ProjectPatch {
        project_id,
        collection_id: None,
        state: Some(s),
    }
}

#[test]
fn space_toggles_the_cursor_rows_mark_and_moves_down_clamped() {
    let l = busy_five();
    let mut st = MenuState::default();
    assert!(keys(&mut st, &l, &[" "]).is_empty());
    assert_eq!((looks(&l, &st).0, cursor(&l, &st)), (vec![s("a")], s("b")));
    keys(&mut st, &l, &["k", " "]);
    assert_eq!((looks(&l, &st).0, cursor(&l, &st)), (vec![], s("b")));
    keys(&mut st, &l, &["j", "j", "j", " "]);
    assert_eq!((looks(&l, &st).0, cursor(&l, &st)), (vec![s("e")], s("e")));
    assert_eq!(extra(&l, &st), "1 marked");
}

#[test]
fn v_picks_a_live_range_and_a_second_v_or_esc_keeps_it() {
    let l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", "v"]);
    assert_eq!(extra(&l, &st), "Range · 2 marked");
    keys(&mut st, &l, &["j", "j"]);
    assert_eq!(extra(&l, &st), "Range · 4 marked");
    assert_eq!(looks(&l, &st).0, ["a", "b", "c", "d"]);
    keys(&mut st, &l, &["k"]);
    assert_eq!(
        looks(&l, &st).0,
        ["a", "b", "c"],
        "live as the cursor moves"
    );
    keys(&mut st, &l, &["v"]);
    assert_eq!(extra(&l, &st), "3 marked");
    keys(&mut st, &l, &["j", "v", "j"]);
    assert_eq!(extra(&l, &st), "Range · 5 marked");
    keys(&mut st, &l, &["escape"]);
    assert_eq!(extra(&l, &st), "5 marked");
    assert_eq!(st.range, None);
}

#[test]
fn esc_ends_the_range_then_clears_marks_and_cut_then_closes_the_filter() {
    let l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["x", "j", " ", "v", "/", "enter"]);
    assert_eq!(extra(&l, &st), "Range · 2 marked · 1 cut");
    keys(&mut st, &l, &["escape"]);
    assert_eq!(extra(&l, &st), "2 marked · 1 cut");
    keys(&mut st, &l, &["escape"]);
    assert_eq!((extra(&l, &st), st.filter.as_deref()), (s(""), Some("")));
    keys(&mut st, &l, &["escape"]);
    assert_eq!(st.filter, None);
    let before = st.clone();
    assert!(keys(&mut st, &l, &["escape"]).is_empty());
    assert_eq!(st, before);
}

#[test]
fn x_cuts_the_picked_canvases_else_the_cursor_row() {
    let l = busy_five();
    let mut st = MenuState::default();
    assert!(keys(&mut st, &l, &["x"]).is_empty());
    assert_eq!(
        st.toast_text(),
        Some("Cut 1 canvas: go to a collection and press p")
    );
    assert_eq!(
        (looks(&l, &st).1, extra(&l, &st)),
        (vec![s("a")], s("1 cut"))
    );
    keys(&mut st, &l, &["j", " ", "v", "j", "x"]);
    assert_eq!(
        st.toast_text(),
        Some("Cut 3 canvases: go to a collection and press p")
    );
    assert_eq!(looks(&l, &st), (vec![], vec![s("b"), s("c"), s("d")]));
    assert_eq!((st.range, extra(&l, &st)), (None, s("3 cut")));
}

#[test]
fn p_pastes_the_cut_into_the_collection_on_screen() {
    let l = busy_five();
    let mut st = MenuState::default();
    assert!(keys(&mut st, &l, &["p"]).is_empty());
    assert_eq!(
        st.toast_text(),
        Some("Paste goes into a collection: ctrl h, pick one, p")
    );
    let work = |st: &mut MenuState| {
        click(st, &l, Click::Collection(1));
        click(st, &l, Click::List);
    };
    work(&mut st);
    assert!(keys(&mut st, &l, &["p"]).is_empty());
    assert_eq!(
        st.toast_text(),
        Some("Nothing cut: x cuts the marked canvases")
    );
    click(&mut st, &l, Click::Nav(0));
    click(&mut st, &l, Click::List);
    keys(&mut st, &l, &[" ", "j", " ", "x"]);
    work(&mut st);
    assert_eq!(names(&home_of(&l, &st)), ["c", "e"]);
    keys(&mut st, &l, &[" "]);
    let a = keys(&mut st, &l, &["p"]);
    assert_eq!(
        many(&a[0]),
        (
            "move 1 canvas to Work",
            &[to(1, WORK)][..],
            &[to(1, INBOX)][..]
        )
    );
    assert_eq!(st.toast_text(), Some("Moved 1 canvas to Work"));
    assert_eq!(extra(&l, &st), "", "no cut, no marks");
    keys(&mut st, &l, &["k", "x", "p"]);
    assert_eq!(st.toast_text(), Some("Already in Work"));
    assert_eq!(extra(&l, &st), "1 cut", "the cut stays");
}

#[test]
fn dd_archives_the_targets_and_keeps_the_running_ones() {
    let l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["j", "j", "j", "v", "j", "x"]);
    keys(&mut st, &l, &["k", "k", "k", " ", " "]);
    assert!(keys(&mut st, &l, &["d", "d"]).is_empty());
    assert_eq!(st.toast_text(), Some("Chat is running, can't archive"));
    assert_eq!(extra(&l, &st), "2 marked · 2 cut");
    assert!(keys(&mut st, &l, &["d", " ", "d"]).is_empty());
    let a = keys(&mut st, &l, &["d"]);
    assert_eq!(
        many(&a[0]),
        (
            "archive 1 canvas",
            &[state(4, ItemState::Archived)][..],
            &[state(4, ItemState::Active)][..]
        )
    );
    assert_eq!(st.toast_text(), Some("Archived 1 canvas, 2 running kept"));
    assert_eq!(looks(&l, &st), (vec![], vec![s("e")]));
}

#[test]
fn after_dd_on_a_range_the_cursor_skips_the_archived_rows() {
    let mut l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["j", "j", "j", "v", "j"]);
    let a = keys(&mut st, &l, &["d", "d"]);
    assert_eq!(
        many(&a[0]),
        (
            "archive 2 canvases",
            &[state(4, ItemState::Archived), state(5, ItemState::Archived)][..],
            &[state(4, ItemState::Active), state(5, ItemState::Active)][..]
        )
    );
    for p in &mut l.projects.to_mut()[3..] {
        p.state = ItemState::Archived;
    }
    assert_eq!(cursor(&l, &st), "c");
}

#[test]
fn archive_takes_no_marks_cut_paste_or_archive() {
    let mut l = busy_five();
    l.projects.to_mut()[3].state = ItemState::Archived;
    l.projects.to_mut()[4].state = ItemState::Archived;
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" "]);
    click(&mut st, &l, Click::Nav(1));
    click(&mut st, &l, Click::List);
    keys(&mut st, &l, &["k"]);
    let before = st.clone();
    assert!(keys(&mut st, &l, &[" ", "v", "x", "p", "d", "d"]).is_empty());
    assert_eq!(st, before);
}

#[test]
fn marks_outlive_a_filter() {
    let l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", " ", "/", "c"]);
    assert_eq!(names(&home_of(&l, &st)), ["c"]);
    assert_eq!((looks(&l, &st).0, extra(&l, &st)), (vec![], s("2 marked")));
    keys(&mut st, &l, &["escape"]);
    assert_eq!(looks(&l, &st).0, ["a", "b"]);
}

#[test]
fn x_cuts_marked_canvases_a_filter_hides() {
    let l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", " ", "/", "c", "enter", "x"]);
    assert_eq!(names(&home_of(&l, &st)), ["c"]);
    assert_eq!(extra(&l, &st), "2 cut");
    assert_eq!(
        st.toast_text(),
        Some("Cut 2 canvases: go to a collection and press p")
    );
}

#[test]
fn a_new_location_keeps_the_range_as_marks() {
    let l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["v", "j"]);
    click(&mut st, &l, Click::Collection(1));
    assert_eq!((st.range, extra(&l, &st)), (None, s("2 marked")));
    click(&mut st, &l, Click::Nav(0));
    assert_eq!(looks(&l, &st).0, ["a", "b"]);
}

#[test]
fn p_on_a_sidebar_collection_pastes_there() {
    let l = busy_five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["x", "ctrl-h"]);
    assert!(keys(&mut st, &l, &["p"]).is_empty());
    assert_eq!(st.toast_text(), Some("Paste goes into a collection"));
    keys(&mut st, &l, &["j", "j", "p"]);
    assert_eq!(st.toast_text(), Some("Already in Inbox"));
    let a = keys(&mut st, &l, &["j", "p"]);
    assert_eq!(many(&a[0]).1, [to(1, WORK)]);
    assert_eq!(st.toast_text(), Some("Moved 1 canvas to Work"));
    assert_eq!(st.zone, Zone::Side, "the sidebar keeps the keys");
}
