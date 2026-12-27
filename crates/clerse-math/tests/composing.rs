use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use clerse_math::node::Slot;

fn at(text: &str, at: usize) -> Editor {
    let mut editor = Editor::load(text);
    editor.place(Cursor::top(at), false);
    editor
}

#[test]
fn a_composition_replaces_the_selection_and_a_cancelled_one_leaves_it_gone() {
    let mut editor = at("\\(x^2\\) hello you", 3);
    editor.place(Cursor::top(8), true);
    editor.mark("ni", None);
    assert_eq!(editor.text(), "\\(x^2\\) ni you");
    assert_eq!(editor.marked(), Some((vec![], 3..5)));
    editor.mark("nih", Some(1..2));
    assert_eq!(editor.text(), "\\(x^2\\) nih you");
    assert_eq!(editor.cursor(), &Cursor::top(5));
    assert_eq!(editor.selection(), Some((vec![], 4..5)));
    editor.commit("你");
    assert_eq!(editor.text(), "\\(x^2\\) 你 you");
    editor.undo();
    assert_eq!(editor.text(), "\\(x^2\\) hello you");
    editor.place(Cursor::top(3), false);
    editor.place(Cursor::top(8), true);
    editor.mark("ni", None);
    editor.commit("");
    assert_eq!(editor.text(), "\\(x^2\\)  you");
}

#[test]
fn a_cancelled_composition_leaves_the_text_and_the_cursor() {
    let mut editor = at("\\(x^2\\) hello", 3);
    let before = editor.state().clone();
    editor.mark("ni", None);
    editor.mark("", None);
    assert_eq!(editor.marked(), None);
    assert!(editor.is_composing());
    editor.commit("");
    assert_eq!(editor.state(), &before);
    assert!(!editor.is_composing() && !editor.undo());

    let end_of_power = Cursor::top(1).enter(1, Slot::Sup, 1);
    editor.place(end_of_power.clone(), false);
    editor.mark("ni", None);
    let step = end_of_power.path[0];
    assert_eq!(editor.marked(), Some((vec![step], 1..3)));
    editor.commit("");
    assert_eq!(editor.cursor(), &end_of_power);
    editor.mark("ni", None);
    editor.commit("3");
    assert_eq!(editor.text(), "\\(x^{23}\\) hello");
}

#[test]
fn a_text_with_a_limit_never_gets_longer_than_it() {
    let mut editor = Editor::load("\\(x^2\\)");
    editor.limit(12);
    editor.type_text(" ab");
    assert_eq!(editor.text(), "\\(x^2\\) ab");
    editor.type_text("cde");
    assert_eq!(editor.text(), "\\(x^2\\) abcd");
    editor.undo();
    assert_eq!(editor.text(), "\\(x^2\\) ");
    editor.paste("\\(\\frac{1}{2}\\)");
    assert_eq!(editor.text(), "\\(x^2\\) ");
    editor.place(Cursor::top(2), false);
    editor.type_char('/');
    assert_eq!(editor.text(), "\\(x^2\\) ");
    let mut long = Editor::load("one two three \\(x\\)");
    long.limit(5);
    long.backspace();
    long.type_char('y');
    assert_eq!(long.text(), "one two three ");
}

#[test]
fn words_put_in_front_leave_the_cursor_in_its_formula() {
    let mut editor = Editor::typed("");
    editor.type_text("x^2");
    editor.put_in_front("first \\(y\\)\n");
    editor.type_char('3');
    assert_eq!(editor.text(), "first \\(y\\)\n\\(x^{23}\\)");
}

#[test]
fn only_what_was_typed_by_hand_gets_dots() {
    let text = "step (12/25) or (24/7";
    let mut editor = Editor::typed_in(text, 16..21);
    editor.type_char(')');
    let unsure = editor.unsure();
    assert_eq!((unsure.len(), unsure[0].clone()), (1, 16..22));
    editor.go(Go::End, false);
    editor.type_text(" x^2");
    assert!(editor.doc().has_math());
}
