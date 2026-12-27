use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go, Kind};
use proptest::prelude::*;

fn typed(keys: &str) -> Editor {
    let mut editor = Editor::typed("");
    editor.type_text(keys);
    editor
}

fn select(editor: &mut Editor, from: usize, to: usize) {
    editor.place(Cursor::top(from), false);
    editor.place(Cursor::top(to), true);
}

#[test]
fn a_second_press_gives_back_what_was_there() {
    for text in [
        "\\(x \\to 0\\)",
        "\\( a \\le \\dfrac12 \\)",
        "\\(x^2\\) and \\(y^2\\) are",
        "y = \\(x^2\\) is",
        "5/(a) is",
    ] {
        let mut editor = Editor::load(text);
        editor.select_all();
        editor.toggle();
        let switched = editor.text();
        assert_ne!(switched, text);
        for _ in 0..2 {
            editor.toggle();
            assert_eq!(editor.text(), text);
            editor.toggle();
            assert_eq!(editor.text(), switched);
        }
    }
}

#[test]
fn the_text_of_a_formula_gives_the_formula_when_it_is_selected_again() {
    for keys in [
        "x^2 = (number of items)",
        "x^2 = 5/(number of items)",
        "x^2 = (this / that)",
        "x^2 - (y^2 and z_1)",
        "x^2 = 1/2(see it)",
        "x^2 = 1/(2 + a) + b",
        "x^2 = (a b)/2(see it) + 1",
        "y = x_1^2 + 10^(-(pH))",
        "x^(2(number of items))",
        "x^(n(mod p))",
    ] {
        let mut editor = typed(keys);
        let formula = editor.text();
        for want in [keys, &formula, keys] {
            editor.select_all();
            editor.toggle();
            assert_eq!(editor.text(), want);
        }
    }
}

#[test]
fn a_formula_that_was_read_keeps_the_brackets_of_its_exponent() {
    for (text, want) in [
        ("\\(e^{-E(kin)}\\)", "e^(-E(kin))"),
        ("\\(x^{2(see it)}\\)", "x^(2(see it))"),
        ("\\(x_{n(mod p)}\\)", "x_(n(mod p))"),
        ("\\(x^2(see it)\\)", "x^2(see it)"),
    ] {
        let mut editor = Editor::load(text);
        for want in [want, text] {
            editor.select_all();
            editor.toggle();
            assert_eq!(editor.text(), want);
        }
    }
}

#[test]
fn after_the_switch_the_caret_stands_behind_it_and_nothing_is_selected() {
    for (text, from, to) in [("so a/b is", 3, 6), ("so \\(x^2\\) is", 3, 5)] {
        for (from, to) in [(from, to), (to, from)] {
            let mut editor = Editor::load(text);
            select(&mut editor, from, to);
            editor.toggle();
            assert_eq!(editor.selection(), None);
            editor.type_char('!');
            assert!(editor.text().ends_with("! is"), "{}", editor.text());
        }
    }
}

#[test]
fn a_switch_that_can_do_nothing_keeps_the_selection_and_the_history() {
    let mut editor = Editor::load("`a/b` \\(x\\)");
    editor.type_text(" y");
    editor.undo();
    select(&mut editor, 1, 4);
    editor.toggle();
    assert_eq!(editor.selection(), Some((vec![], 1..4)));
    assert!(editor.redo());
}

#[test]
fn a_composition_is_left_alone() {
    let mut editor = Editor::load("\\(x\\) word");
    editor.mark("ni", Some(0..2));
    assert_eq!(editor.selection_turns_into(), None);
    editor.toggle();
    assert_eq!(editor.text(), "\\(x\\) wordni");
    assert!(editor.is_composing());
}

#[test]
fn only_an_exponent_gets_brackets_around_what_ends_in_words() {
    for (keys, want) in [
        ("x^2(see it)", "x^(2(see it))"),
        ("x^2(see it) + 1", "x^(2(see it)) + 1"),
        ("x^2 = 1/2(see it)", "x^2 = 1/2(see it)"),
        ("x^(2(a+1))", "x^(2(a+1))"),
        ("x^2 = 1/(2 + a(b))", "x^2 = 1/(2 + a(b))"),
        ("x^(2 (a+1))", "x^(2 (a+1))"),
    ] {
        let mut editor = typed(keys);
        let formula = editor.text();
        for want in [want, &formula] {
            editor.select_all();
            editor.toggle();
            assert_eq!(editor.text(), want);
        }
    }
}

const PARTS: [&str; 22] = [
    "a/b",
    "x^2",
    "x^2(see it)",
    "5/(a)",
    "sqrt(x)",
    "sqrt(",
    "(12/25)",
    "the area",
    " ",
    " ",
    "\n",
    "`",
    "`a/b`",
    "->",
    "\\(x \\to 0\\)",
    "\\(\\dfrac12\\)",
    "\\(x^2 + y\\)",
    "\\alpha",
    "\\(",
    "é中",
    "$5",
    ", ",
];

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(400) })]

    #[test]
    fn any_selection_does_what_the_button_says_and_comes_back(
        parts in prop::collection::vec(prop::sample::select(PARTS.to_vec()), 1..8),
        is_typed in any::<bool>(),
        ends in (any::<prop::sample::Index>(), any::<prop::sample::Index>()),
    ) {
        let text = parts.concat();
        let mut editor = if is_typed { typed(&text) } else { Editor::load(&text) };
        let stops = editor.stops();
        editor.place(ends.0.get(&stops).clone(), false);
        editor.place(ends.1.get(&stops).clone(), true);
        let before = editor.text();
        let maths = |e: &Editor| e.doc().cells.iter().filter(|c| c.math.is_some()).count();
        let had = maths(&editor);
        let told = editor.selection_turns_into();
        let is_selected = editor.selection().is_some();
        editor.toggle();
        let after = editor.text();
        match told {
            Some(Kind::Math) => prop_assert!(maths(&editor) > had, "{before:?} {after:?}"),
            Some(Kind::Text) => prop_assert_ne!(&after, &before),
            None if is_selected => prop_assert_eq!(&after, &before),
            None => {}
        }
        if told.is_some() {
            prop_assert_eq!(editor.selection(), None);
            prop_assert!(editor.undo());
            prop_assert_eq!(editor.text(), &*before);
            prop_assert!(editor.redo());
            prop_assert_eq!(editor.text(), &*after);
            editor.toggle();
            prop_assert_eq!(editor.text(), before);
            prop_assert!(editor.undo());
            prop_assert_eq!(editor.text(), after);
        }
        editor.go(Go::End, false);
    }
}
