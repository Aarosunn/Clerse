use std::cell::RefCell;

use super::math::MathField;
use super::*;
use gpui::{TestAppContext, VisualTestContext};

pub(super) type Told = Rc<RefCell<Vec<String>>>;

pub(super) fn chat(cx: &mut TestAppContext) -> (Entity<NoteEditor>, Told, &mut VisualTestContext) {
    let (e, cx) = cx.add_window_view(|w, cx| {
        let e = NoteEditor::composer("Message", chat_box(), w, cx);
        w.focus(&e.focus, cx);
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

pub(super) fn math_of(e: &NoteEditor) -> Option<&MathField> {
    let field: &dyn std::any::Any = &**e.math.as_ref()?;
    Some(field.downcast_ref().expect("typed math"))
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
fn a_formula_between_dollars_is_sent_as_it_was_typed(cx: &mut TestAppContext) {
    let (e, told, cx) = chat(cx);
    let all = [
        "solve $x^2 + 1 = 0$ for me",
        "$$x^2$$",
        "$x^{n+1}$ costs $5",
    ];
    for keys in all {
        typed(&e, keys, cx);
        assert_eq!(text(&e, cx), keys);
        e.update_in(cx, |e, w, cx| e.enter(&Submit, w, cx));
    }
    assert_eq!(*told.borrow(), all);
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
        let m = math_of(e).unwrap();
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
        let m = math_of(e).unwrap();
        for (n, was) in plain.iter().enumerate() {
            let at = clerse_math::cursor::Cursor::top(n);
            let now = m.drawn().unwrap().caret(&at, None).unwrap().origin;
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

fn at(e: &Entity<NoteEditor>, text: &str, caret: usize, cx: &mut VisualTestContext) {
    e.update_in(cx, |e, _, cx| {
        e.fill_at(text.into(), caret);
        cx.notify();
    });
    cx.run_until_parked();
}

fn marked(e: &NoteEditor) -> Option<Range<usize>> {
    e.marked().map(|r| e.utf16(r.start)..e.utf16(r.end))
}

#[gpui::test]
fn a_cancelled_or_finished_composition_touches_nothing_else(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    let text = "\\(x^2\\) hello";
    let edited = Rc::new(RefCell::new(0));
    let count = edited.clone();
    let _told = cx.update(|_, cx| {
        cx.subscribe(&e, move |_, event, _| {
            *count.borrow_mut() += usize::from(matches!(event, NoteEvent::Edited));
        })
    });
    for inside in [false, true] {
        at(&e, text, 8, cx);
        e.update_in(cx, |e, w, cx| {
            if inside {
                e.left(&Left, w, cx);
                e.left(&Left, w, cx);
            }
            e.replace_and_mark_text_in_range(None, "ni", Some(1..1), w, cx);
            e.replace_and_mark_text_in_range(None, "nih", None, w, cx);
            let marked = marked(e);
            assert!(marked.is_some());
            e.replace_text_in_range(marked, "", w, cx);
            assert_eq!(e.text(), text);
            assert_eq!(e.marked(), None);
        });
        assert_eq!(*edited.borrow(), 0);
    }
    e.update_in(cx, |e, w, cx| {
        assert_eq!(math_of(e).unwrap().editor.cursor().path.len(), 1);
        e.replace_and_mark_text_in_range(None, "3", None, w, cx);
        e.replace_text_in_range(marked(e), "4", w, cx);
        assert_eq!(e.text(), "\\(x^{24}\\) hello");
    });
    assert_eq!(*edited.borrow(), 1);
    at(&e, text, 8, cx);
    e.update_in(cx, |e, w, cx| {
        e.select_text_end(&SelectTextEnd, w, cx);
        e.replace_and_mark_text_in_range(None, "ka", Some(0..1), w, cx);
        assert_eq!((e.text(), e.selection()), ("\\(x^2\\) ka", 8..9));
        e.replace_and_mark_text_in_range(marked(e), "", None, w, cx);
        assert_eq!(marked(e), None);
        e.undo(&Undo, w, cx);
        assert_eq!(e.text(), text);
    });
}

#[gpui::test]
fn a_dead_key_that_comes_with_its_place_starts_a_power(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "x", cx);
    e.update_in(cx, |e, w, cx| {
        e.replace_and_mark_text_in_range(None, "^", None, w, cx);
        e.replace_text_in_range(marked(e), "^", w, cx);
        e.replace_text_in_range(None, "2", w, cx);
        assert_eq!(e.text(), "\\(x^2\\)");
    });
}

#[gpui::test]
fn up_finishes_a_composition_and_the_text_follows(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    at(&e, "one\n\\(x^2\\) y", 13, cx);
    e.update_in(cx, |e, w, cx| {
        e.replace_and_mark_text_in_range(None, "^", None, w, cx);
        e.up(&Up, w, cx);
        assert_eq!(e.text(), math_of(e).unwrap().editor.text());
        assert_eq!((e.text(), e.caret()), ("one\n\\(x^2\\) \\(y^{}\\)", 3));
    });
}

#[gpui::test]
fn the_selection_is_told_in_whole_formulas(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    for text in [
        "é \\(\\dfrac12x + é\\) 中",
        "\\(\\frac12x\\)",
        "\\(x^2 + 中\\)é",
        "\\(\\dfrac12 + 1\\)",
        "\\(x^2 + é\\)",
    ] {
        at(&e, text, 0, cx);
        e.update_in(cx, |e, w, cx| {
            let formula = text.find("\\(").unwrap()..text.find("\\)").unwrap() + 2;
            for _ in 0..12 {
                e.select_right(&SelectRight, w, cx);
                let selection = e.selection();
                assert!(text.get(selection.clone()).is_some(), "{selection:?}");
                let is_cut = |at: usize| formula.start < at && at < formula.end;
                assert!(!is_cut(selection.start) && !is_cut(selection.end));
                let told = e.selected_text_range(false, w, cx).unwrap();
                assert!(told.range.end <= text.encode_utf16().count());
            }
            assert_eq!(e.selection(), 0..text.len());
        });
    }
}

#[gpui::test]
fn a_formula_forgets_what_was_undone_before_it(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "x", cx);
    e.update_in(cx, |e, w, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(" wrong".into()));
        e.paste(&Paste, w, cx);
        e.undo(&Undo, w, cx);
    });
    typed(&e, "^2", cx);
    let mut seen = vec![];
    e.update_in(cx, |e, w, cx| {
        while !e.text().is_empty() {
            e.undo(&Undo, w, cx);
        }
        for _ in 0..4 {
            e.redo(&Redo, w, cx);
            seen.push(e.text().to_string());
        }
    });
    let all = ["x", "\\(x^{}\\)", "\\(x^2\\)", "\\(x^2\\)"];
    assert_eq!(seen, all);
}

#[gpui::test]
fn words_in_front_leave_the_caret_in_the_power(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "x^2", cx);
    e.update_in(cx, |e, _, cx| e.put_in_front("held \\(y\\)\n\n", cx));
    typed(&e, "3", cx);
    assert_eq!(text(&e, cx), "held \\(y\\)\n\n\\(x^{23}\\)");
    e.update_in(cx, |e, _, cx| {
        e.fill_at("ab".into(), 1);
        e.put_in_front("\\(y\\) ", cx);
        assert_eq!((e.text(), e.caret()), ("\\(y\\) ab", 7));
    });
}

#[gpui::test]
fn only_words_typed_by_hand_get_dots(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    let unsure = |e: &NoteEditor| math_of(e).unwrap().editor.unsure().len();
    e.update_in(cx, |e, w, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("step (12/25) done ".into()));
        e.paste(&Paste, w, cx);
    });
    typed(&e, "x^2", cx);
    assert_eq!(e.read_with(cx, |e, _| unsure(e)), 0);
    at(&e, "old (12/25) ", 12, cx);
    typed(&e, "(24/7)", cx);
    assert_eq!(e.read_with(cx, |e, _| unsure(e)), 1);
}

#[gpui::test]
fn a_full_field_takes_what_replaces_its_selection(cx: &mut TestAppContext) {
    let field = Field {
        max_chars: 12,
        enter: Enter::Save,
        ..chat_box()
    };
    let start = "\\(x^2\\) hello";
    let (e, cx) = cx.add_window_view(|w, cx| NoteEditor::field(&start[..12], field, w, cx));
    e.update_in(cx, |e, w, cx| {
        w.focus(&e.focus, cx);
        e.select_all(&SelectAll, w, cx);
        cx.write_to_clipboard(ClipboardItem::new_string("abcdefghijklmn".into()));
        e.paste(&Paste, w, cx);
        assert_eq!(e.text(), "abcdefghijkl");
        e.undo(&Undo, w, cx);
        assert_eq!(e.text(), &start[..12]);
        e.select_all(&SelectAll, w, cx);
        e.replace_text_in_range(None, "y", w, cx);
        assert_eq!(e.text(), "y");
    });
    typed(&e, " x^2/", cx);
    assert!(text(&e, cx).chars().count() <= 12, "{}", text(&e, cx));
}

#[gpui::test]
fn a_click_at_the_start_of_a_wrapped_row_puts_the_caret_there(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    cx.simulate_resize(size(px(300.), px(400.)));
    let words = "several words that take more than one row of this narrow box and then some";
    at(&e, &format!("{words} \\(x^2\\)"), 0, cx);
    e.update_in(cx, |e, w, cx| {
        let corner = math_of(e).unwrap().origin;
        let caret = |e: &NoteEditor| {
            let field = math_of(e).unwrap();
            field.caret_bounds().unwrap().origin - corner
        };
        for row in [1., 2., 1.] {
            let place = corner + point(px(1.), px(21. * row + 10.));
            assert!(e.press_math(place, false, w, cx));
            assert_eq!(caret(e), point(px(0.), px(21. * row)));
        }
        e.down(&Down, w, cx);
        assert_eq!(caret(e), point(px(0.), px(42.)));
        e.right(&Right, w, cx);
        e.left(&Left, w, cx);
        assert_eq!(caret(e).y, px(21.));
    });
}

#[gpui::test]
fn down_reaches_every_wrapped_row_and_then_the_end(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    cx.simulate_resize(size(px(300.), px(400.)));
    let words = "several words that take more than one row of this narrow box and ";
    let text = format!("\\(x^2\\) {}", words.repeat(3));
    for select in [false, true] {
        at(&e, &text, 0, cx);
        e.update_in(cx, |e, w, cx| {
            let field = math_of(e).unwrap();
            let (corner, rows) = (field.origin, field.drawn().unwrap().page.lines.len());
            assert!(rows >= 5, "{rows}");
            for row in 1..=rows {
                match select {
                    true => e.select_down(&SelectDown, w, cx),
                    false => e.down(&Down, w, cx),
                }
                let caret = math_of(e).unwrap().caret_bounds().unwrap().origin - corner;
                assert_eq!(caret.y, px(21. * row.min(rows - 1) as f32), "{row}");
                assert_eq!(caret.x > px(0.), row == rows);
            }
            let from = if select { 0 } else { text.len() };
            assert_eq!(e.selection(), from..text.len());
        });
    }
}

#[gpui::test]
fn a_formula_starts_after_words_were_composed_over_longer_ones(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "hello world", cx);
    e.update_in(cx, |e, w, cx| {
        e.select_all(&SelectAll, w, cx);
        e.replace_and_mark_text_in_range(None, "k", None, w, cx);
        e.replace_text_in_range(marked(e), "k", w, cx);
        e.replace_text_in_range(None, "^", w, cx);
        assert_eq!(e.text(), "\\(k^{}\\)");
        e.fill_at("hello world".into(), 11);
        e.select_all(&SelectAll, w, cx);
        e.replace_and_mark_text_in_range(None, "k", None, w, cx);
        e.replace_text_in_range(None, "y", w, cx);
        e.replace_text_in_range(None, "^", w, cx);
        assert!(e.math.is_some(), "{}", e.text());
    });
}

#[gpui::test]
fn a_frame_without_a_change_lays_nothing_out_again(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    cx.simulate_resize(size(px(300.), px(400.)));
    let words = "several words that take more than one row of this narrow box and then some";
    at(&e, &format!("{words} \\(x^2\\)"), 0, cx);
    let page = |cx: &mut VisualTestContext| {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        e.read_with(cx, |e, _| {
            std::ptr::from_ref(math_of(e).unwrap().drawn().unwrap())
        })
    };
    let first = page(cx);
    assert_eq!(page(cx), first);
    assert_eq!(page(cx), first);
    typed(&e, "a", cx);
    assert_ne!(page(cx), first);
}

#[gpui::test]
fn a_press_before_the_next_frame_lands_in_the_text_of_now(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "x^2 (24/7", cx);
    e.update_in(cx, |e, w, cx| {
        let line = math_of(e).unwrap().caret_bounds().unwrap();
        e.replace_text_in_range(None, ") and more", w, cx);
        assert!(e.press_math(line.center() + point(px(900.), px(0.)), false, w, cx));
        assert_eq!(e.caret(), e.text().len());
    });
    typed(&e, " (12/25", cx);
    e.update_in(cx, |e, w, cx| {
        let line = math_of(e).unwrap().caret_bounds().unwrap();
        e.replace_text_in_range(None, ")", w, cx);
        let dots = point(line.left() - px(10.), line.bottom() - px(1.));
        assert!(e.press_dots(dots, w, cx));
        assert!(e.text().ends_with(" \\(\\frac{12}{25}\\)"), "{}", e.text());
    });
}

#[gpui::test]
fn a_full_field_stays_full_whatever_is_composed_or_drawn(cx: &mut TestAppContext) {
    let field = Field {
        max_chars: 12,
        enter: Enter::Save,
        ..chat_box()
    };
    let (e, cx) = cx.add_window_view(|w, cx| NoteEditor::field("", field, w, cx));
    typed(&e, "x^2", cx);
    e.update_in(cx, |e, w, cx| e.right(&Right, w, cx));
    typed(&e, " abc", cx);
    assert_eq!(text(&e, cx), "\\(x^2\\) abc");
    e.update_in(cx, |e, w, cx| {
        for composed in ["k", "ke", "kem"] {
            e.replace_and_mark_text_in_range(None, composed, None, w, cx);
            assert_eq!(e.text(), "\\(x^2\\) abck");
        }
        e.replace_text_in_range(None, "ü", w, cx);
        assert_eq!(e.text(), "\\(x^2\\) abcü");
        e.fill(String::new());
    });
    typed(&e, "x^2/", cx);
    assert_eq!(text(&e, cx), "\\(x^2\\)");
}

#[gpui::test]
fn what_was_typed_is_forgotten_with_its_text(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "hello world", cx);
    e.update_in(cx, |e, w, cx| {
        e.undo(&Undo, w, cx);
        assert_eq!(e.text(), "");
    });
    typed(&e, "x^2", cx);
    assert_eq!(text(&e, cx), "\\(x^2\\)");
    at(&e, "", 0, cx);
    typed(&e, "hello world", cx);
    e.update_in(cx, |e, w, cx| {
        e.select_all(&SelectAll, w, cx);
        e.replace_and_mark_text_in_range(None, "x", None, w, cx);
        e.end(&End, w, cx);
    });
    typed(&e, "^2", cx);
    assert_eq!(text(&e, cx), "\\(x^2\\)");
}

#[gpui::test]
fn a_kept_composition_is_an_edit_that_ends_the_redo_line(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    type Keep = fn(&mut NoteEditor, &mut Window, &mut Context<NoteEditor>);
    let ways: [Keep; 2] = [
        |e, w, cx| e.left(&Left, w, cx),
        |e, w, cx| e.unmark_text(w, cx),
    ];
    for keep in ways {
        at(&e, "", 0, cx);
        typed(&e, "x^2", cx);
        e.update_in(cx, |e, w, cx| {
            while !e.text().is_empty() {
                e.undo(&Undo, w, cx);
            }
            e.replace_and_mark_text_in_range(None, "ni", None, w, cx);
            keep(e, w, cx);
            e.redo(&Redo, w, cx);
            assert_eq!(e.text(), "ni");
        });
    }
}

#[gpui::test]
fn commands_and_names_are_sent_as_they_were_typed(cx: &mut TestAppContext) {
    let (e, told, cx) = chat(cx);
    let all = [
        r"sed 's/\(foo\)/\1/' a.txt",
        r"grep '\(a\)(b)'",
        r"grep '\(foo\|bar\)/baz' f",
        "t_1_start",
        "p_2_name",
        "a_1()",
        "c_12_chats() {",
    ];
    for keys in all {
        typed(&e, keys, cx);
        e.update_in(cx, |e, w, cx| e.enter(&Submit, w, cx));
    }
    assert_eq!(*told.borrow(), all);
}

#[gpui::test]
fn a_cancelled_composition_leaves_the_words_behind_a_typed_formula(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "so x^2 abc", cx);
    e.update_in(cx, |e, w, cx| {
        for _ in 0..3 {
            e.left(&Left, w, cx);
        }
        e.replace_and_mark_text_in_range(None, "ni", None, w, cx);
        e.replace_text_in_range(marked(e), "", w, cx);
        let text = "so \\(x^2\\) abc";
        assert_eq!((e.text(), e.caret()), (text, text.len() - 3));
    });
}

#[gpui::test]
fn a_point_is_answered_before_the_new_text_is_drawn(cx: &mut TestAppContext) {
    let (e, _, cx) = chat(cx);
    typed(&e, "several wörds", cx);
    e.update_in(cx, |e, w, cx| {
        let end = e.layout.as_ref().unwrap().point_of(e.text().len());
        e.fill("wö".into());
        assert_eq!(e.character_index_for_point(end, w, cx), Some(2));
    });
}
