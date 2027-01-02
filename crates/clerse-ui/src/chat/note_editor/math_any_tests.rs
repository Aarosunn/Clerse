use super::math_tests::math_of;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

const MOST: usize = 24;

#[derive(Clone, Debug)]
enum Op {
    Type(&'static str),
    Mark(&'static str, bool),
    Commit(&'static str, bool),
    Keep,
    Go(Go, bool),
    Row(bool, bool),
    Click(f32, f32, bool),
    Backspace,
    Delete,
    Paste(&'static str),
    Undo,
    Redo,
    SelectAll,
    Draw,
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    let typed = [
        "x", "2", "^", "_", "/", "(", ")", " ", "+", "é", "中", "😀", "\n", "`", "\\", "pi", "x^2",
        "(1/2)", " is ", "sqrt(", "$",
    ];
    let marked = ["ni", "^", "é", "中文", "😀", "", "pi", "`"];
    let pasted = [
        "\\(\\dfrac12 + 1\\)",
        "so \\(x^2 + é\\) 中",
        "plain é words of some length to fill a row",
        "`\\(x\\)`",
        "a\nb",
    ];
    let go = [
        Go::Left,
        Go::Right,
        Go::LineStart,
        Go::LineEnd,
        Go::Start,
        Go::End,
    ];
    let op = prop_oneof![
        12 => prop::sample::select(typed.to_vec()).prop_map(Op::Type),
        3 => (prop::sample::select(marked.to_vec()), any::<bool>()).prop_map(|(t, s)| Op::Mark(t, s)),
        2 => (prop::sample::select(marked.to_vec()), any::<bool>()).prop_map(|(t, s)| Op::Commit(t, s)),
        1 => Just(Op::Keep),
        4 => (prop::sample::select(go.to_vec()), any::<bool>()).prop_map(|(g, s)| Op::Go(g, s)),
        2 => (any::<bool>(), any::<bool>()).prop_map(|(d, s)| Op::Row(d, s)),
        2 => (0f32..200., 0f32..120., any::<bool>()).prop_map(|(x, y, s)| Op::Click(x, y, s)),
        2 => Just(Op::Backspace),
        1 => Just(Op::Delete),
        1 => prop::sample::select(pasted.to_vec()).prop_map(Op::Paste),
        3 => Just(Op::Undo),
        2 => Just(Op::Redo),
        1 => Just(Op::SelectAll),
        2 => Just(Op::Draw),
    ];
    prop::collection::vec(op, 1..30)
}

impl NoteEditor {
    fn is_composing(&self) -> bool {
        match math_of(self) {
            Some(m) => m.editor.is_composing(),
            None => self.buf.is_composing(),
        }
    }
}

fn told(e: &NoteEditor) -> Option<Range<usize>> {
    e.marked().map(|r| e.utf16(r.start)..e.utf16(r.end))
}

fn run(e: &mut NoteEditor, op: &Op, w: &mut Window, cx: &mut Context<NoteEditor>) {
    match *op {
        Op::Type(text) => {
            for c in text.chars() {
                e.replace_text_in_range(None, &c.to_string(), w, cx);
            }
        }
        Op::Mark(text, inside) => {
            let selected = inside.then(|| 0..text.encode_utf16().count().min(1));
            e.replace_and_mark_text_in_range(None, text, selected, w, cx);
        }
        Op::Commit(text, says_where) => {
            let range = told(e).filter(|_| says_where);
            e.replace_text_in_range(range, text, w, cx);
        }
        Op::Keep => e.unmark_text(w, cx),
        Op::Go(go, select) => e.go(go, select, cx),
        Op::Row(down, select) => e.step_row(down, select, w, cx),
        Op::Click(x, y, select) => {
            let corner = match (math_of(e), &e.layout) {
                (Some(m), _) => m.origin,
                (None, Some(l)) => l.origin,
                _ => return,
            };
            e.mouse_to(corner + point(px(x), px(y)), select, w, cx);
        }
        Op::Backspace => e.backspace(&Backspace, w, cx),
        Op::Delete => e.delete(&Delete, w, cx),
        Op::Paste(text) => {
            cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
            e.paste(&Paste, w, cx);
        }
        Op::Undo => e.undo(&Undo, w, cx),
        Op::Redo => e.redo(&Redo, w, cx),
        Op::SelectAll => e.select_all(&SelectAll, w, cx),
        Op::Draw => {}
    }
}

fn is_whole(e: &mut NoteEditor, w: &mut Window, cx: &mut Context<NoteEditor>) {
    let text = e.text().to_string();
    if let Some(m) = math_of(e) {
        assert_eq!(text, m.editor.text());
    }
    for range in [Some(e.selection()), e.marked(), Some(e.caret()..e.caret())] {
        assert!(range.is_none_or(|r| text.get(r).is_some()));
    }
    let told = e.selected_text_range(false, w, cx).unwrap().range;
    let mut there = None;
    let held = e.text_for_range(told.clone(), &mut there, w, cx).unwrap();
    assert_eq!((there, &*held), (Some(told), &text[e.selection()]));
    e.character_index_for_point(point(px(50.), px(20.)), w, cx);
}

#[gpui::test]
fn any_steps_leave_a_whole_text_and_its_history(cx: &mut TestAppContext) {
    let config = Config {
        failure_persistence: None,
        ..Config::with_cases(150)
    };
    let shared = std::cell::RefCell::new(cx);
    let outcome = TestRunner::new(config).run(&(ops(), any::<bool>()), |(ops, is_limited)| {
        let cx = &mut *shared.borrow_mut();
        let (e, cx) = cx.add_window_view(|w, cx| {
            let max_chars = if is_limited { MOST } else { usize::MAX };
            let field = Field {
                max_chars,
                ..chat_box()
            };
            let e = NoteEditor::field("", field, w, cx);
            w.focus(&e.focus, cx);
            e
        });
        cx.simulate_resize(size(px(200.), px(400.)));
        let mut settled = String::new();
        for op in &ops {
            e.update_in(cx, |e, w, cx| {
                if matches!(op, Op::Mark(..)) && e.marked().is_none() && e.selection().is_empty() {
                    let before = (e.text().to_string(), e.caret());
                    run(e, op, w, cx);
                    let marked = told(e);
                    e.replace_text_in_range(marked, "", w, cx);
                    assert_eq!((e.text(), e.caret()), (&*before.0, before.1));
                }
                run(e, op, w, cx);
                is_whole(e, w, cx);
                if e.is_composing() {
                    return;
                }
                assert!(!is_limited || e.text().chars().count() <= MOST);
                let now = e.text().to_string();
                if !matches!(op, Op::Undo | Op::Redo) && now != settled {
                    e.redo(&Redo, w, cx);
                    assert_eq!(e.text(), now, "a redo after {op:?}");
                }
                settled = now;
            });
            if matches!(op, Op::Draw) {
                cx.run_until_parked();
            }
        }
        e.update_in(cx, |e, w, cx| {
            e.unmark_text(w, cx);
            for _ in 0..200 {
                e.redo(&Redo, w, cx);
            }
            let last = e.text().to_string();
            for _ in 0..200 {
                e.undo(&Undo, w, cx);
            }
            assert_eq!(e.text(), "");
            for _ in 0..200 {
                e.redo(&Redo, w, cx);
            }
            assert_eq!(e.text(), last);
        });
        Ok(())
    });
    if let Err(e) = outcome {
        panic!("{e}");
    }
}

#[gpui::test]
fn down_and_up_pass_every_row_of_any_text(cx: &mut TestAppContext) {
    let part = prop::sample::select(vec![
        "some words of a row that is full ",
        "é中 ",
        "\n",
        "\\(x^2\\) ",
        "\\(\\frac{a + b}{c}\\) ",
        "\\(\\sqrt{x_1^2} + \\sum_{i=1}^n i\\)",
        "\\(a = b + c + d + e + f + g + h + i + j + k + l + m + n + o + p\\)",
        "wordwithoutanyspaceinitthatislongerthanonerow",
    ]);
    let texts = (
        prop::collection::vec(part, 1..9),
        120f32..320.,
        any::<bool>(),
    );
    let (e, cx) = cx.add_window_view(|w, cx| {
        let e = NoteEditor::composer("Message", chat_box(), w, cx);
        w.focus(&e.focus, cx);
        e
    });
    let shared = std::cell::RefCell::new(cx);
    let config = Config {
        failure_persistence: None,
        ..Config::with_cases(100)
    };
    let outcome = TestRunner::new(config).run(&texts, |(parts, width, select)| {
        let cx: &mut VisualTestContext = &mut shared.borrow_mut();
        cx.simulate_resize(size(px(width), px(400.)));
        let text = format!("{}\\(y\\)", parts.concat());
        e.update(cx, |e, cx| {
            e.fill_at(text.clone(), 0);
            cx.notify();
        });
        cx.run_until_parked();
        e.update_in(cx, |e, w, cx| {
            for down in [true, false] {
                let mut seen = vec![];
                let end = if down { text.len() } else { 0 };
                for _ in 0..200 {
                    let field = math_of(e).unwrap();
                    let caret = field.caret_bounds().unwrap().center().y - field.origin.y;
                    let mut lines = field.drawn().unwrap().page.lines.iter();
                    seen.push(lines.position(|l| f32::from(caret) < l.bottom).unwrap());
                    if field.caret_byte() == end && field.editor.cursor().path.is_empty() {
                        break;
                    }
                    e.step_row(down, select, w, cx);
                }
                if !down {
                    seen.reverse();
                }
                assert!(seen.is_sorted(), "{down} {seen:?}");
                seen.dedup();
                let rows = math_of(e).unwrap().drawn().unwrap().page.lines.len();
                assert_eq!(seen, (0..rows).collect::<Vec<_>>(), "{down}");
            }
        });
        Ok(())
    });
    if let Err(e) = outcome {
        panic!("{e}");
    }
}
