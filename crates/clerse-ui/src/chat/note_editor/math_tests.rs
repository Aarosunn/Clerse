use std::cell::RefCell;

use super::*;
use gpui::{TestAppContext, VisualTestContext};

pub(super) type Told = Rc<RefCell<Vec<String>>>;

pub(super) fn chat(cx: &mut TestAppContext) -> (Entity<NoteEditor>, Told, &mut VisualTestContext) {
    let (e, cx) = cx.add_window_view(|w, cx| {
        let e = NoteEditor::composer("Message", chat_box(), w, cx);
        w.focus(&e.focus);
        e
    });
    let told = Told::default();
    cx.update(|_, cx| {
        let sent = told.clone();
        cx.subscribe(&e, move |_, s: &Submitted, _| {
            sent.borrow_mut().push(s.0.clone());
        })
        .detach();
        let steps = told.clone();
        cx.subscribe(&e, move |_, s: &HistoryStep, _| {
            steps.borrow_mut().push(format!("history {}", s.0));
        })
        .detach();
    });
    (e, told, cx)
}

pub(super) fn typed(e: &Entity<NoteEditor>, keys: &str, cx: &mut VisualTestContext) {
    e.update_in(cx, |e, w, cx| {
        for key in keys.chars() {
            e.replace_text_in_range(None, &key.to_string(), w, cx);
        }
    });
    cx.run_until_parked();
}

pub(super) fn text(e: &Entity<NoteEditor>, cx: &VisualTestContext) -> String {
    e.read_with(cx, |e, _| e.text().to_string())
}

fn is_in_math(e: &Entity<NoteEditor>, cx: &VisualTestContext) -> bool {
    e.read_with(cx, |e, _| e.math.is_some())
}

#[gpui::test]
fn a_formula_is_saved_and_sent_with_its_marks(cx: &mut TestAppContext) {
    let (e, told, cx) = chat(cx);
    typed(&e, "so x^2 costs $5", cx);
    assert_eq!(text(&e, cx), "so \\(x^2\\) costs $5");
    e.update_in(cx, |e, w, cx| {
        assert_eq!(e.caret(), e.text().len());
        e.enter(&Submit, w, cx);
        assert!(e.math.is_none() && e.text().is_empty());
    });
    assert_eq!(*told.borrow(), ["so \\(x^2\\) costs $5"]);
}

#[gpui::test]
fn text_without_a_formula_stays_a_plain_text(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    let plain = "user_id (see it) $x$ a/b [1] C:\\dir @me 3 > 2, f(x)?\n";
    typed(&e, plain, cx);
    assert_eq!(text(&e, cx), plain);
    assert!(!is_in_math(&e, cx));
}

#[gpui::test]
fn a_note_shows_the_code_as_it_is(cx: &mut TestAppContext) {
    let (e, cx) = cx.add_window_view(|w, cx| NoteEditor::new("\\(x^2\\)", None, w, cx));
    typed(&e, " y^2", cx);
    assert!(!is_in_math(&e, cx));
    assert_eq!(text(&e, cx), "\\(x^2\\) y^2");
}

#[gpui::test]
fn undo_goes_back_through_the_formula_to_the_text_before_and_redo_returns(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "so x^2 is", cx);
    let mut seen = vec![text(&e, cx)];
    for _ in 0..20 {
        e.update_in(cx, |e, w, cx| e.undo(&Undo, w, cx));
        seen.push(text(&e, cx));
    }
    seen.dedup();
    assert_eq!(seen.last().unwrap(), "");
    assert!(seen.iter().any(|t| t == "so x"), "{seen:?}");
    let mut again = vec![String::new()];
    for _ in 0..20 {
        e.update_in(cx, |e, w, cx| e.redo(&Redo, w, cx));
        again.push(text(&e, cx));
    }
    again.dedup();
    again.reverse();
    assert_eq!(again, seen);
    e.update_in(cx, |e, w, cx| {
        for _ in 0..20 {
            e.undo(&Undo, w, cx);
        }
    });
    typed(&e, "new", cx);
    e.update_in(cx, |e, w, cx| e.redo(&Redo, w, cx));
    assert_eq!(text(&e, cx), "new");
}

#[gpui::test]
fn copy_cut_and_paste_carry_the_formula(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "so x^2 is", cx);
    e.update_in(cx, |e, w, cx| {
        e.select_all(&SelectAll, w, cx);
        e.cut(&Cut, w, cx);
        assert_eq!(e.text(), "");
        e.paste(&Paste, w, cx);
        assert_eq!(e.text(), "so \\(x^2\\) is");
        e.fill("and ".into());
        assert!(e.math.is_none());
        e.paste(&Paste, w, cx);
        assert_eq!(e.text(), "and so \\(x^2\\) is");
        assert!(e.math.is_some());
    });
}

#[gpui::test]
fn a_text_that_is_put_in_comes_back_letter_by_letter(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    let old = "\\( a \\le \\dfrac12 \\) then @fi";
    e.update_in(cx, |e, _, _| {
        e.fill_at(old.into(), old.len() - 3);
        assert!(e.math.is_some());
        assert_eq!((e.text(), e.caret()), (old, old.len() - 3));
        e.recall(old.into());
        assert_eq!((e.text(), e.caret()), (old, old.len()));
        e.fill_at(old.into(), 5);
        assert_eq!(e.caret(), old.find(" then").unwrap());
    });
}

#[gpui::test]
fn up_and_down_past_the_ends_walk_the_history(cx: &mut TestAppContext) {
    let (e, told, cx) = chat(cx);
    typed(&e, "one\nso 1/2 x^2 is\nend", cx);
    e.update_in(cx, |e, w, cx| {
        e.up(&Up, w, cx);
        e.up(&Up, w, cx);
        e.up(&Up, w, cx);
    });
    assert_eq!(*told.borrow(), ["history -1"]);
    e.update_in(cx, |e, w, cx| {
        assert_eq!(e.caret(), 0);
        for _ in 0..3 {
            e.down(&Down, w, cx);
        }
    });
    assert_eq!(told.borrow().len(), 2);
}

#[gpui::test]
fn a_dead_key_starts_a_power(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "x", cx);
    e.update_in(cx, |e, w, cx| {
        e.replace_and_mark_text_in_range(None, "^", None, w, cx);
        assert_eq!(e.text(), "x^");
        e.replace_text_in_range(None, "^", w, cx);
        e.replace_and_mark_text_in_range(None, "ni", None, w, cx);
        e.replace_text_in_range(None, "2", w, cx);
        assert_eq!(e.text(), "\\(x^2\\)");
        e.replace_and_mark_text_in_range(None, "a", None, w, cx);
        e.fill("new".into());
        e.replace_text_in_range(None, "!", w, cx);
        assert_eq!(e.text(), "new!");
    });
}

#[gpui::test]
fn a_press_on_the_dots_makes_the_text_a_formula(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "on (12/25) it", cx);
    assert_eq!(text(&e, cx), "on (12/25) it");
    let at = e.read_with(cx, |e, _| {
        let m = e.math.as_ref().unwrap();
        let line = m.caret_bounds().unwrap();
        point(m.origin.x + px(50.), line.bottom() - px(1.))
    });
    cx.simulate_click(at, Default::default());
    assert_eq!(text(&e, cx), "on \\(\\frac{12}{25}\\) it");
}

#[gpui::test]
fn a_field_with_a_limit_keeps_it(cx: &mut TestAppContext) {
    let (e, cx) = cx.add_window_view(|w, cx| {
        let field = Field {
            max_chars: 10,
            enter: Enter::Save,
            ..chat_box()
        };
        NoteEditor::field("\\(x^2\\)", field, w, cx)
    });
    typed(&e, "abcdef", cx);
    assert_eq!(text(&e, cx).chars().count(), 10);
}

#[gpui::test]
fn words_beside_a_formula_stand_where_they_stood_without_it(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    cx.simulate_resize(size(px(300.), px(400.)));
    let words = "The first /path/to words of a rather long message, with 中文字 inside and  two spaces,\n\n  then more (of it) until it takes several rows of the box here ";
    e.update(cx, |e, _| e.fill(words.into()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let places = |e: &NoteEditor| -> Vec<Point<Pixels>> {
        let l = e.layout.as_ref().unwrap();
        let starts = words.char_indices().map(|(at, _)| at);
        starts.map(|at| l.point_of(at) - l.origin).collect()
    };
    let plain = e.read_with(cx, |e, _| places(e));
    assert!(
        plain.last().unwrap().y > plain[0].y + px(50.),
        "several rows"
    );
    e.update(cx, |e, _| e.fill(format!("{words}\n\\(x^2\\)")));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    e.read_with(cx, |e, _| {
        let m = e.math.as_ref().unwrap();
        for (n, was) in plain.iter().enumerate() {
            let at = clerse_math::cursor::Cursor::top(n);
            let now = m.drawn().unwrap().caret(&at).unwrap().origin;
            let away = now - *was;
            assert!(
                f32::from(away.x).abs() < 0.01 && f32::from(away.y).abs() < 0.01,
                "{n}: {was:?} {now:?}"
            );
        }
    });
}

#[gpui::test]
fn the_box_does_not_move_when_a_small_formula_begins(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "so x", cx);
    let before = cx.debug_bounds("note-editor").unwrap();
    typed(&e, "^2 + y_1", cx);
    assert!(is_in_math(&e, cx));
    assert_eq!(cx.debug_bounds("note-editor").unwrap(), before);
}
