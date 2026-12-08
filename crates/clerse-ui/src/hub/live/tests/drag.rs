//! Dragging list rows onto a sidebar collection (H4b, hub-spec 5, menu.js 1186-1211): which
//! canvases a drag takes, where a drop counts, what it sends and says.

use super::*;
use clerse_protocol::ProjectPatch;

const WORK: CollectionId = 2;

/// Five canvases, newest first: a, b, c, d, e (ids 1 to 5). c and e are in Work, the rest in
/// the Inbox. The sidebar lists Inbox (0) and Work (1).
fn five() -> Live {
    let mut l = live(
        ["a", "b", "c", "d", "e"]
            .into_iter()
            .zip(1..)
            .map(|(name, i)| {
                (
                    project(i, name, 0),
                    turn(2 * i - 1, None, name, NOW - i * MIN),
                )
            })
            .collect(),
    );
    l.collections.push(Collection {
        id: WORK,
        name: "Work".into(),
        position: 1,
    });
    l.projects[2].collection_id = WORK;
    l.projects[4].collection_id = WORK;
    l
}

/// What a drop sent: its label and the patches of its redo and its undo (one call each).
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

fn to(project_id: ProjectId, collection_id: CollectionId) -> ProjectPatch {
    ProjectPatch {
        project_id,
        collection_id: Some(collection_id),
        state: None,
    }
}

fn extra(l: &Live, st: &MenuState) -> String {
    screen_of(l, st).shell.status.extra
}

/// A drag that starts on a row the marks do not hold takes that canvas alone, whatever is
/// marked; the move clears the marks.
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

/// A drag that starts on a picked row (a mark or the live range) takes every picked canvas, as
/// one `project.update_many`; the ones already in the target stay out of it, each undo puts a
/// canvas back where it was.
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

/// Canvases that move leave the cut list; the rest of it stays.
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

/// A drop where every dragged canvas already is says so and sends nothing; marks and the cut
/// stay, as for a paste.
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

/// A drag ends with its drop, and a drop with no drag, a collection the list lacks, or a drag
/// that started where rows do not drag (Archive, an open sheet, past the list) does nothing.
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

    l.projects[3].state = ItemState::Archived;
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

/// Recent and a collection's list drag; Archive's does not.
#[test]
fn rows_drag_in_recent_and_in_a_collection() {
    let l = five();
    let mut st = MenuState::default();
    assert!(home_of(&l, &st).table.draggable);
    click(&mut st, &l, Click::Collection(1));
    assert!(home_of(&l, &st).table.draggable);
}

/// The scene says how many canvases a drag from a marked row takes: every picked one, the
/// ones a filter hides too.
#[test]
fn the_table_counts_the_picked_canvases_a_drag_takes() {
    let l = five();
    let mut st = MenuState::default();
    assert_eq!(home_of(&l, &st).table.picked, 0);
    keys(&mut st, &l, &[" ", " ", "/", "c", "enter"]);
    assert_eq!(names(&home_of(&l, &st)), ["c"]);
    assert_eq!(home_of(&l, &st).table.picked, 2);
}

/// A drag that was never dropped (released elsewhere) leaves nothing behind: the next one
/// starts fresh.
#[test]
fn a_new_drag_replaces_one_that_was_not_dropped() {
    let l = five();
    let mut st = MenuState::default();
    click(&mut st, &l, Click::DragStart(0));
    click(&mut st, &l, Click::DragStart(3));
    let a = click(&mut st, &l, Click::Drop(1));
    assert_eq!(sent(a).1, [to(4, WORK)]);
}
