use super::*;
use clerse_protocol::ProjectPatch;

fn sent(a: Option<Action>) -> (String, Vec<ProjectPatch>, Vec<ProjectPatch>) {
    let one = |calls: Vec<Call>| match <[Call; 1]>::try_from(calls) {
        Ok([Call::ProjectUpdateMany { updates }]) => updates,
        c => panic!("{c:?}"),
    };
    match a {
        Some(Action::Do { label, undo, redo }) => (label, one(redo), one(undo)),
        a => panic!("{a:?}"),
    }
}

#[test]
fn a_drag_from_an_unmarked_row_takes_that_canvas_alone() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", " "]);
    click(&mut st, &l, Click::DragStart(3));
    let a = click(&mut st, &l, Click::Drop(1));
    assert_eq!(
        sent(a),
        (
            "move 1 canvas to Work".into(),
            vec![to(4, WORK)],
            vec![to(4, INBOX)]
        )
    );
    assert_eq!(st.toast_text(), Some("Moved 1 canvas to Work"));
    assert_eq!(extra(&l, &st), "", "the move ends the marks");
}

#[test]
fn a_drag_from_a_picked_row_takes_every_picked_canvas_not_in_the_target() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", "v", "j", "j", "j"]);
    assert_eq!(extra(&l, &st), "Range · 5 marked");
    click(&mut st, &l, Click::DragStart(1));
    let a = click(&mut st, &l, Click::Drop(1));
    assert_eq!(
        sent(a),
        (
            "move 3 canvases to Work".into(),
            vec![to(1, WORK), to(2, WORK), to(4, WORK)],
            vec![to(1, INBOX), to(2, INBOX), to(4, INBOX)]
        )
    );
    assert_eq!(st.toast_text(), Some("Moved 3 canvases to Work"));
    assert_eq!((st.range, extra(&l, &st)), (None, s("")));
}

#[test]
fn a_drop_takes_the_moved_canvases_out_of_the_cut() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", " ", "x"]);
    assert_eq!(extra(&l, &st), "2 cut");
    click(&mut st, &l, Click::DragStart(0));
    click(&mut st, &l, Click::Drop(1));
    assert_eq!(extra(&l, &st), "1 cut");
}

#[test]
fn a_drop_into_the_collection_they_are_in_says_so() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["x", "j", "j", " "]);
    click(&mut st, &l, Click::DragStart(2));
    assert_eq!(click(&mut st, &l, Click::Drop(1)), None);
    assert_eq!(st.toast_text(), Some("Already in Work"));
    assert_eq!(extra(&l, &st), "1 marked · 1 cut");
}

#[test]
fn only_a_started_drag_on_a_draggable_row_drops() {
    let mut l = five();
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::Drop(1)), None);
    assert_eq!(st.toast, None);
    click(&mut st, &l, Click::DragStart(0));
    assert_eq!(click(&mut st, &l, Click::Drop(7)), None);
    assert_eq!(st.toast, None);
    click(&mut st, &l, Click::DragStart(9));
    assert_eq!(click(&mut st, &l, Click::Drop(1)), None);
    click(&mut st, &l, Click::DragStart(0));
    assert!(click(&mut st, &l, Click::Drop(1)).is_some());
    assert_eq!(
        click(&mut st, &l, Click::Drop(1)),
        None,
        "one drop per drag"
    );

    l.projects.to_mut()[3].state = ItemState::Archived;
    click(&mut st, &l, Click::Nav(1));
    assert!(!home_of(&l, &st).table.draggable);
    click(&mut st, &l, Click::DragStart(0));
    assert_eq!(click(&mut st, &l, Click::Drop(1)), None);

    click(&mut st, &l, Click::Nav(0));
    click(&mut st, &l, Click::Settings);
    click(&mut st, &l, Click::DragStart(0));
    click(&mut st, &l, Click::Dismiss);
    assert_eq!(click(&mut st, &l, Click::Drop(1)), None);
}

#[test]
fn rows_drag_in_recent_and_in_a_collection() {
    let l = five();
    let mut st = MenuState::default();
    assert!(home_of(&l, &st).table.draggable);
    click(&mut st, &l, Click::Collection(1));
    assert!(home_of(&l, &st).table.draggable);
}

#[test]
fn the_table_counts_the_picked_canvases_a_drag_takes() {
    let l = five();
    let mut st = MenuState::default();
    assert_eq!(home_of(&l, &st).table.picked, 0);
    keys(&mut st, &l, &[" ", " ", "/", "c", "enter"]);
    assert_eq!(names(&home_of(&l, &st)), ["c"]);
    assert_eq!(home_of(&l, &st).table.picked, 2);
}

#[test]
fn a_new_drag_replaces_one_that_was_not_dropped() {
    let l = five();
    let mut st = MenuState::default();
    click(&mut st, &l, Click::DragStart(0));
    click(&mut st, &l, Click::DragStart(3));
    let a = click(&mut st, &l, Click::Drop(1));
    assert_eq!(sent(a).1, [to(4, WORK)]);
}
