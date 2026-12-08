//! Yazi-style marking on the list (H4a, hub-spec 4, menu.js 256-292 and 1041-1094): `space`,
//! `v`, `x`, `p`, `d d` over the marked set, Esc's three steps, the toasts and the status bar.

use super::*;
use clerse_protocol::ProjectPatch;

const WORK: CollectionId = 2;

/// Five canvases, newest first: a, b (running), c (waiting), d, e. c and e are in Work, the
/// rest in the Inbox.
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
    l.activity.insert(2, Some(NOW - MIN));
    l.pending
        .push(req("r1", 3, 5, "Bash", json!({"command": "cargo test"})));
    l
}

/// The status bar's extras: "Range · 4 marked · 2 cut".
fn extra(l: &Live, st: &MenuState) -> String {
    screen_of(l, st).shell.status.extra
}

/// The rows drawn marked, and the ones drawn cut.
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

/// The patches of a lone `project.update_many`.
fn updates(calls: &[Call]) -> &[ProjectPatch] {
    match calls {
        [Call::ProjectUpdateMany { updates }] => updates,
        c => panic!("{c:?}"),
    }
}

/// An undoable `project.update_many`: its label, and the patches of its redo and its undo.
fn many(a: &Action) -> (&str, &[ProjectPatch], &[ProjectPatch]) {
    match a {
        Action::Do { label, undo, redo } => (label, updates(redo), updates(undo)),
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

fn state(project_id: ProjectId, s: ItemState) -> ProjectPatch {
    ProjectPatch {
        project_id,
        collection_id: None,
        state: Some(s),
    }
}

/// `space` marks (or unmarks) the cursor row, then the cursor moves down; at the last row it
/// stays.
#[test]
fn space_toggles_the_cursor_rows_mark_and_moves_down_clamped() {
    let l = five();
    let mut st = MenuState::default();
    assert!(keys(&mut st, &l, &[" "]).is_empty());
    assert_eq!((looks(&l, &st).0, cursor(&l, &st)), (vec![s("a")], s("b")));
    keys(&mut st, &l, &["k", " "]);
    assert_eq!((looks(&l, &st).0, cursor(&l, &st)), (vec![], s("b")));
    keys(&mut st, &l, &["j", "j", "j", " "]);
    assert_eq!((looks(&l, &st).0, cursor(&l, &st)), (vec![s("e")], s("e")));
    assert_eq!(extra(&l, &st), "1 marked");
}

/// `v` starts a range at the cursor; it picks every row between there and the cursor as the
/// cursor moves, besides the marks. A second `v`, or Esc, keeps its rows as marks.
#[test]
fn v_picks_a_live_range_and_a_second_v_or_esc_keeps_it() {
    let l = five();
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

/// Esc takes back one thing at a time: the range (its rows stay marked), then the marks and the
/// cut together, then the filter; then nothing, and it never leaves the Hub.
#[test]
fn esc_ends_the_range_then_clears_marks_and_cut_then_closes_the_filter() {
    let l = five();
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

/// `x` cuts the picked canvases (marks and a live range), else the cursor row; marks and range
/// end, and the cut rows fade until a paste.
#[test]
fn x_cuts_the_picked_canvases_else_the_cursor_row() {
    let l = five();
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

/// `p` pastes the cut into the collection on screen: the ones already there stay out of the
/// move, which is one undoable `project.update_many` (its undo puts each back where it was).
/// The cut was made in Recent: it lasts across the change of location. Recent says where a
/// paste goes; an empty cut and a cut already there say so.
#[test]
fn p_pastes_the_cut_into_the_collection_on_screen() {
    let l = five();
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

/// `d d` archives the targets but a running or waiting one (the status the pills read). All
/// of them busy: nothing changes and the marks stay. Otherwise one undoable call archives the
/// rest; marks end and the archived leave the cut. Any key between the two d's cancels.
#[test]
fn dd_archives_the_targets_and_keeps_the_running_ones() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["j", "j", "j", "v", "j", "x"]);
    keys(&mut st, &l, &["k", "k", "k", " ", " "]);
    assert!(keys(&mut st, &l, &["d", "d"]).is_empty());
    assert_eq!(st.toast_text(), Some("Chat is running, can't archive"));
    assert_eq!(extra(&l, &st), "2 marked · 2 cut");
    assert!(keys(&mut st, &l, &["d", " ", "d"]).is_empty());
    // That last d starts a new pair: one more d archives (d was marked by the space).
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

/// The cursor on a row `d d` archives goes to the next row that stays, else the one before.
/// (menu.js keeps the cursor's row number instead, so its cursor jumps to another canvas unless
/// its own row was archived; Rust keeps the canvas.)
#[test]
fn after_dd_on_a_range_the_cursor_skips_the_archived_rows() {
    let mut l = five();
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
    for p in &mut l.projects[3..] {
        p.state = ItemState::Archived;
    }
    assert_eq!(cursor(&l, &st), "c");
}

/// Archive takes no marking or moving: space, v, x, p and d d do nothing there.
#[test]
fn archive_takes_no_marks_cut_paste_or_archive() {
    let mut l = five();
    l.projects[3].state = ItemState::Archived;
    l.projects[4].state = ItemState::Archived;
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" "]);
    click(&mut st, &l, Click::Nav(1));
    click(&mut st, &l, Click::List);
    keys(&mut st, &l, &["k"]);
    let before = st.clone();
    assert!(keys(&mut st, &l, &[" ", "v", "x", "p", "d", "d"]).is_empty());
    assert_eq!(st, before);
}

/// Marks hold canvases: one the filter hides stays marked and counted, and shows marked again
/// when the filter closes.
#[test]
fn marks_outlive_a_filter() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", " ", "/", "c"]);
    assert_eq!(names(&home_of(&l, &st)), ["c"]);
    assert_eq!((looks(&l, &st).0, extra(&l, &st)), (vec![], s("2 marked")));
    keys(&mut st, &l, &["escape"]);
    assert_eq!(looks(&l, &st).0, ["a", "b"]);
}

/// `x` acts on every picked canvas, the ones a filter hides too (they are targets, as for the
/// count the status bar shows).
#[test]
fn x_cuts_marked_canvases_a_filter_hides() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &[" ", " ", "/", "c", "enter", "x"]);
    assert_eq!(names(&home_of(&l, &st)), ["c"]);
    assert_eq!(extra(&l, &st), "2 cut");
    assert_eq!(
        st.toast_text(),
        Some("Cut 2 canvases: go to a collection and press p")
    );
}

/// A range belongs to the list it was started in: going to another location keeps its rows as
/// marks (builder call; menu.js keeps the range's row numbers over the new list).
#[test]
fn a_new_location_keeps_the_range_as_marks() {
    let l = five();
    let mut st = MenuState::default();
    keys(&mut st, &l, &["v", "j"]);
    click(&mut st, &l, Click::Collection(1));
    assert_eq!((st.range, extra(&l, &st)), (None, s("2 marked")));
    click(&mut st, &l, Click::Nav(0));
    assert_eq!(looks(&l, &st).0, ["a", "b"]);
}

/// `p` with the sidebar's keys on a collection pastes there; on any other row it says where a
/// paste goes.
#[test]
fn p_on_a_sidebar_collection_pastes_there() {
    let l = five();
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
