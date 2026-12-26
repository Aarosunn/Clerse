use clerse_math::edit::Kind;
use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::math_tests::{chat, text, typed};
use super::*;

fn select(e: &Entity<NoteEditor>, words: &str, cx: &mut VisualTestContext) {
    e.update_in(cx, |e, w, cx| {
        let start = e.text().find(words).unwrap();
        let (from, to) = (start, start + words.len());
        match e.math.is_some() {
            true => {
                e.move_in_math(cx, |m| {
                    let doc = m.doc();
                    let (from, to) = (doc.place_at(from), doc.place_at(to));
                    m.place(clerse_math::cursor::Cursor::top(from), false);
                    m.place(clerse_math::cursor::Cursor::top(to), true);
                });
            }
            false => {
                e.moved(cx, |b| b.move_to(from, false));
                e.moved(cx, |b| b.move_to(to, true));
            }
        }
        w.refresh();
    });
    cx.run_until_parked();
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

fn turns_into(e: &Entity<NoteEditor>, cx: &VisualTestContext) -> Option<Kind> {
    e.read_with(cx, |e, _| e.selection_turns_into())
}

#[gpui::test]
fn the_button_turns_what_is_selected_into_math_and_back(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "area a/b here", cx);
    assert!(cx.debug_bounds("switch-math").is_none());
    select(&e, "a/b", cx);
    let button = cx
        .debug_bounds("switch-math")
        .expect("a button at the selection");
    cx.simulate_click(button.center(), Modifiers::default());
    assert_eq!(text(&e, cx), "area \\(\\frac{a}{b}\\) here");
    select(&e, "\\(\\frac{a}{b}\\)", cx);
    assert_eq!(turns_into(&e, cx), Some(Kind::Text));
    let button = cx
        .debug_bounds("switch-math")
        .expect("a button at the selection");
    cx.simulate_click(button.center(), Modifiers::default());
    assert_eq!(text(&e, cx), "area a/b here");
}

#[gpui::test]
fn the_key_switches_and_undo_takes_it_back(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    cx.update(|_, cx| crate::app::bind_keys(cx));
    typed(&e, "area a/b here", cx);
    select(&e, "a/b", cx);
    cx.simulate_keystrokes("ctrl-shift-m");
    assert_eq!(text(&e, cx), "area \\(\\frac{a}{b}\\) here");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&e, cx), "area a/b here");
}

#[gpui::test]
fn there_is_no_button_where_it_could_do_nothing(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "one\ntwo `a/b` x", cx);
    for words in ["one\ntwo", "a/b", " "] {
        select(&e, words, cx);
        assert_eq!(turns_into(&e, cx), None, "{words:?}");
        assert!(cx.debug_bounds("switch-math").is_none(), "{words:?}");
    }
    select(&e, "x", cx);
    assert_eq!(turns_into(&e, cx), Some(Kind::Math));
}

#[gpui::test]
fn a_note_has_no_button(cx: &mut TestAppContext) {
    let (e, cx) = cx.add_window_view(|w, cx| {
        let e = NoteEditor::new("a/b", None, w, cx);
        w.focus(&e.focus);
        e
    });
    e.update_in(cx, |e, w, cx| e.select_all(&SelectAll, w, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("switch-math").is_none());
}
