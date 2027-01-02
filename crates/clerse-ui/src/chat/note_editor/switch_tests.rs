use clerse_math::edit::Kind;
use gpui::{Bounds, Modifiers, TestAppContext, VisualTestContext};

use super::math::MathField;
use super::math_tests::{chat, math_of, text, typed};
use super::*;

fn select(e: &Entity<NoteEditor>, words: &str, cx: &mut VisualTestContext) {
    let start = e.read_with(cx, |e, _| e.text().find(words).unwrap());
    select_range(e, start..start + words.len(), cx);
}

fn select_range(e: &Entity<NoteEditor>, range: Range<usize>, cx: &mut VisualTestContext) {
    e.update_in(cx, |e, w, cx| {
        let (from, to) = (range.start, range.end);
        match e.math.is_some() {
            true => {
                let field: &mut dyn std::any::Any = &mut **e.math.as_mut().unwrap();
                let field: &mut MathField = field.downcast_mut().unwrap();
                let is_changed = field.moved(|m| {
                    let doc = m.doc();
                    let (from, to) = (doc.place_at(from), doc.place_at(to));
                    m.place(clerse_math::cursor::Cursor::top(from), false);
                    m.place(clerse_math::cursor::Cursor::top(to), true);
                });
                e.after_math(TextChanged(is_changed), cx);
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
    let button = e.read_with(cx, |e, _| e.selection_turns_into())?;
    Some(match button.label {
        "Math" => Kind::Math,
        "Text" => Kind::Text,
        other => panic!("{other}"),
    })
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
        w.focus(&e.focus, cx);
        e
    });
    e.update_in(cx, |e, w, cx| e.select_all(&SelectAll, w, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("switch-math").is_none());
}

struct Page(Entity<NoteEditor>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let around = gpui::div().size_full().flex().flex_col().justify_end();
        around.child(self.0.clone())
    }
}

const HIGH: f32 = 400.;

fn low_box<'a>(
    text: &str,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<NoteEditor>, &'a mut VisualTestContext) {
    gpui::on_marks(|marks, _| {
        let mark = marks.iter().find(|mark| mark.name == "switch-math");
        BUTTON_OF_LAST_FRAME.set(mark.map(|mark| mark.bounds));
    });
    let (page, cx) = cx.add_window_view(|w, cx| {
        let e = cx.new(|cx| NoteEditor::field(text, chat_box(), w, cx));
        w.focus(&e.read(cx).focus.clone(), cx);
        Page(e)
    });
    cx.update(|_, cx| crate::app::bind_keys(cx));
    cx.simulate_resize(size(px(width), px(HIGH)));
    let e = page.read_with(cx, |page, _| page.0.clone());
    (e, cx)
}

thread_local! {
    static BUTTON_OF_LAST_FRAME: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
}

fn button(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.run_until_parked();
    BUTTON_OF_LAST_FRAME.get()
}

fn place_of(e: &Entity<NoteEditor>, words: &str, cx: &VisualTestContext) -> Point<Pixels> {
    e.read_with(cx, |e, _| {
        let at = e.text().find(words).unwrap();
        match math_of(e) {
            Some(m) => {
                let at = clerse_math::cursor::Cursor::top(m.editor.doc().place_at(at));
                m.origin + m.drawn().unwrap().caret(&at, None).unwrap().origin
            }
            None => e.layout.as_ref().unwrap().point_of(at),
        }
    })
}

fn assert_over(button: Bounds<Pixels>, at: Point<Pixels>, what: &str) {
    let gap = at.y - button.bottom();
    assert!((gap - px(5.)).abs() < px(1.), "{what}: {gap:?}");
}

const LONG: &str = "first words and then some more of them until the row is full, \
    a/b in the middle, and a good many others behind it so that the whole takes \
    more rows than the box shows at once, down to the last";

#[gpui::test]
fn the_button_stands_right_above_the_first_selected_row(cx: &mut TestAppContext) {
    for formula in ["", " \\(x^2\\)"] {
        let (e, cx) = low_box(&format!("{LONG}{formula}"), 300., cx);
        for words in ["last", "shows at", "at once", "than"] {
            select(&e, words, cx);
            let (at, button) = (place_of(&e, words, cx), button(cx).unwrap());
            assert_over(button, at, words);
            assert!((button.left() - at.x).abs() < px(1.), "{words}");
        }
    }
}

#[gpui::test]
fn the_button_stands_over_the_row_of_the_words_at_its_start(cx: &mut TestAppContext) {
    for formula in ["", " \\(x^2\\)"] {
        let (e, cx) = low_box(&format!("{LONG}{formula}"), 300., cx);
        let words = LONG.split_inclusive(' ').scan(0, |at, word| {
            *at += word.len();
            Some((*at - word.len(), word))
        });
        let mut row = None;
        for (at, word) in words.collect::<Vec<_>>() {
            let after = place_of(&e, &LONG[at + 1..], cx);
            if row.is_some_and(|row| after.y > row) && after.y > px(HIGH - 80.) {
                select_range(&e, at..at + word.len(), cx);
                let after = place_of(&e, &LONG[at + 1..], cx);
                let button = button(cx).unwrap();
                assert_over(button, after, word);
                assert_eq!(button.left(), px(0.), "{word}");
            }
            row = Some(after.y);
        }
    }
}

#[gpui::test]
fn the_button_stays_in_a_narrow_window_and_follows_a_new_width(cx: &mut TestAppContext) {
    let words = "some words of a row and the end xy";
    let (e, cx) = low_box(words, 260., cx);
    select(&e, "xy", cx);
    for width in [260., 130., 90., 400.] {
        cx.simulate_resize(size(px(width), px(HIGH)));
        let (at, button) = (place_of(&e, "y", cx), button(cx).unwrap());
        assert!(button.right() <= px(width) && button.left() >= px(0.));
        assert_over(button, at, &width.to_string());
    }
}

#[gpui::test]
fn the_button_goes_with_the_words_when_the_box_scrolls(cx: &mut TestAppContext) {
    for formula in ["", " \\(x^2\\)"] {
        let (e, cx) = low_box(&format!("{LONG}{formula}"), 200., cx);
        let scroll = e.read_with(cx, |e, _| e.scroll.clone().unwrap());
        let to = |y: Pixels, cx: &mut VisualTestContext| {
            scroll.set_offset(point(px(0.), -y));
            e.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        };
        select(&e, "last", cx);
        assert!(button(cx).is_some());
        to(px(0.), cx);
        assert!(button(cx).is_none(), "the words are below the box");
        select(&e, "first", cx);
        to(px(0.), cx);
        assert!(button(cx).is_some());
        to(px(60.), cx);
        assert!(button(cx).is_none(), "the words are above the box");
        select(&e, "a/b in the middle, and a good many others", cx);
        let start = place_of(&e, "a/b", cx).y - scroll.bounds().top() - scroll.offset().y;
        to(start + px(21.), cx);
        let button = button(cx).expect("a part of the words is in sight");
        assert_over(button, scroll.bounds().origin, "the edge of the box");
    }
}

#[gpui::test]
fn the_button_comes_when_the_mouse_is_let_go_or_shift_selects(cx: &mut TestAppContext) {
    let (e, cx) = low_box("area a/b here", 300., cx);
    let row = px(HIGH - 10.);
    let (from, to) = (place_of(&e, "a/b", cx).x, place_of(&e, " here", cx).x);
    cx.simulate_mouse_down(point(from, row), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(point(to, row), MouseButton::Left, Modifiers::default());
    assert_eq!(e.read_with(cx, |e, _| e.selected()), "a/b");
    assert!(button(cx).is_none());
    cx.simulate_mouse_up(point(to, row), MouseButton::Left, Modifiers::default());
    assert!(button(cx).is_some());
    cx.simulate_keystrokes("end");
    assert!(button(cx).is_none());
    cx.simulate_keystrokes("shift-left");
    assert!(button(cx).is_some());
    cx.simulate_keystrokes("ctrl-a ctrl-shift-m");
    assert_eq!(text(&e, cx), "\\(area \\frac{a}{b} here\\)");
}

#[gpui::test]
fn after_a_press_on_the_button_one_goes_on_typing_behind_the_words(cx: &mut TestAppContext) {
    let (e, cx) = low_box("area a/b", 300., cx);
    for (words, after) in [
        ("a/b", "area \\(\\frac{a}{b}\\) is"),
        ("\\(\\frac{a}{b}\\)", "area a/b is is"),
    ] {
        let end = e.read_with(cx, |e, _| e.text().find(words).unwrap() + words.len());
        e.update(cx, |e, cx| e.go(Go::End, false, cx));
        while e.read_with(cx, |e, _| e.caret()) > end {
            cx.simulate_keystrokes("left");
        }
        let start = end - words.len();
        while e.read_with(cx, |e, _| e.selection().start) > start {
            cx.simulate_keystrokes("shift-left");
        }
        let button = button(cx).unwrap();
        cx.simulate_click(button.center(), Modifiers::default());
        assert!(cx.update(|w, cx| e.read(cx).focus.is_focused(w)));
        typed(&e, " is", cx);
        assert_eq!(text(&e, cx), after);
    }
}

#[gpui::test]
fn a_composition_shows_no_button_and_the_key_leaves_it_alone(cx: &mut TestAppContext) {
    for before in ["", "\\(x^2\\) "] {
        let (e, cx) = low_box(&format!("{before}word "), 300., cx);
        e.update_in(cx, |e, w, cx| {
            e.replace_and_mark_text_in_range(None, "ni", Some(0..2), w, cx);
        });
        cx.run_until_parked();
        assert!(button(cx).is_none(), "{before}");
        cx.simulate_keystrokes("ctrl-shift-m");
        assert_eq!(text(&e, cx), format!("{before}word ni"));
        assert!(e.read_with(cx, |e, _| e.marked().is_some()), "{before}");
        e.update_in(cx, |e, w, cx| e.replace_text_in_range(None, "you", w, cx));
        assert_eq!(text(&e, cx), format!("{before}word you"));
    }
}

#[gpui::test]
fn the_button_says_what_the_key_does_however_long_the_words_are(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    let words = "a + ".repeat(200) + "b";
    e.update(cx, |e, _| e.fill(words.clone()));
    cx.update(|_, cx| crate::app::bind_keys(cx));
    cx.simulate_keystrokes("ctrl-a");
    assert_eq!(turns_into(&e, cx), Some(Kind::Math));
    cx.simulate_keystrokes("ctrl-shift-m");
    assert_eq!(text(&e, cx), format!("\\({words}\\)"));
}

#[gpui::test]
fn a_second_press_and_every_undo_give_the_same_text(cx: &mut TestAppContext) {
    for start in ["so y = 5/(a)", "one\nso \\(x \\to 0\\)"] {
        let (e, cx) = low_box(start, 300., cx);
        cx.simulate_keystrokes("ctrl-shift-m");
        let switched = text(&e, cx);
        assert_ne!(switched, start);
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&e, cx), start);
        cx.simulate_keystrokes("ctrl-shift-z");
        assert_eq!(text(&e, cx), switched);
        cx.simulate_keystrokes("ctrl-shift-m");
        assert_eq!(text(&e, cx), start);
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(text(&e, cx), start);
    }
}

#[gpui::test]
fn the_key_does_nothing_in_a_note_and_in_a_plain_line(cx: &mut TestAppContext) {
    let (e, cx) = cx.add_window_view(|w, cx| {
        let e = NoteEditor::new("a/b", None, w, cx);
        w.focus(&e.focus, cx);
        e
    });
    cx.update(|_, cx| crate::app::bind_keys(cx));
    cx.simulate_keystrokes("ctrl-a ctrl-shift-m");
    assert_eq!(text(&e, cx), "a/b");
    assert_eq!(e.read_with(cx, |e, _| e.selected()), "a/b");
    let (line, cx) = cx.add_window_view(|w, cx| crate::chat::input::TextInput::new("", w, cx));
    line.update_in(cx, |line, w, cx| {
        w.focus(&line.focus_handle(cx), cx);
        line.replace_text_in_range(None, "a/b", w, cx);
    });
    cx.simulate_keystrokes("ctrl-shift-m");
    line.update_in(cx, |line, w, cx| {
        let whole = line.text_for_range(0..9, &mut None, w, cx);
        assert_eq!(whole.as_deref(), Some("a/b"));
    });
}
