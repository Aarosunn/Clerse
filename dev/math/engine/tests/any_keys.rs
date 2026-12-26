use clerse_math::cursor::{Cursor, places};
use clerse_math::doc::Doc;
use clerse_math::edit::{Editor, Go};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Key {
    Char(char),
    Word(&'static str),
    Go(Go, bool),
    Backspace,
    Delete,
    Toggle,
    SelectAll,
    CopyPaste,
    Paste(&'static str),
    Undo,
    Redo,
}

const CHARS: &str = "xyab12 ^_/()[]+-*=<>!~.,$`{}\\%'|&# \n中é";
const WORDS: [&str; 24] = [
    "pi",
    "in",
    "sum",
    "int",
    "lim",
    "sqrt(",
    "is",
    "the ",
    "x^2",
    "x_1",
    "(1/2)",
    "(x+1)",
    " + ",
    "(12/25)",
    "->",
    "+-",
    "inf",
    "sin",
    "theta",
    "\\(",
    "\\)",
    "```",
    "e\u{301}",
    "👩‍👩‍👧",
];
const TEXTS: [&str; 9] = [
    "",
    "so \\(y = 2x^2 + \\pi\\) is",
    "\\(\\frac{1}{2}\\)",
    "\\(\\overline{x} + 1\\) (1/2) x",
    "\\(\\sum_{i=1}^n \\sqrt{i}\\)\\(a\\)",
    "`\\(x\\)` and \\(\\left(\\frac{a}{b}\\right)^2\\)",
    "one\ntwo \\(x^{}\\)\n\nthree",
    "\\(x^2{}^3 {}_1 (a\\)",
    "\\(\\sin x \\to \\infty\\), 中文 👩‍👩‍👧",
];

fn keys() -> impl Strategy<Value = Vec<Key>> {
    let chars: Vec<char> = CHARS.chars().collect();
    let go = prop::sample::select(vec![
        Go::Left,
        Go::Left,
        Go::Right,
        Go::Right,
        Go::LineStart,
        Go::LineEnd,
        Go::Start,
        Go::End,
    ]);
    let key = prop_oneof![
        12 => prop::sample::select(chars).prop_map(Key::Char),
        6 => prop::sample::select(WORDS.to_vec()).prop_map(Key::Word),
        5 => (go, prop::bool::weighted(0.3)).prop_map(|(go, select)| Key::Go(go, select)),
        4 => Just(Key::Backspace),
        1 => Just(Key::Delete),
        1 => Just(Key::Toggle),
        1 => Just(Key::CopyPaste),
        1 => prop::sample::select(TEXTS.to_vec()).prop_map(Key::Paste),
        1 => Just(Key::Undo),
        1 => Just(Key::Redo),
    ];
    let rare = prop_oneof![40 => key, 1 => Just(Key::SelectAll)];
    prop::collection::vec(rare, 0..40)
}

fn press(editor: &mut Editor, key: &Key) {
    match key {
        Key::Char(c) => editor.type_char(*c),
        Key::Word(word) => editor.type_text(word),
        Key::Go(go, select) => editor.go(*go, *select),
        Key::Backspace => editor.backspace(),
        Key::Delete => editor.delete(),
        Key::Toggle => editor.toggle(),
        Key::SelectAll => editor.select_all(),
        Key::CopyPaste => {
            if let Some(copied) = editor.copy() {
                editor.paste(&copied);
            }
        }
        Key::Paste(text) => editor.paste(text),
        Key::Undo => drop(editor.undo()),
        Key::Redo => drop(editor.redo()),
    }
}

fn walk(editor: &mut Editor, go: Go) -> Vec<Cursor> {
    let mut seen = vec![editor.cursor().clone()];
    loop {
        editor.go(go, false);
        if editor.cursor() == seen.last().unwrap() {
            return seen;
        }
        seen.push(editor.cursor().clone());
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn the_cursor_is_always_at_a_place(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        for key in &keys {
            press(&mut editor, key);
            let is_there = places(editor.doc()).iter().any(|p| p.cursor == *editor.cursor());
            prop_assert!(is_there, "{key:?} left {:?} in {:?}", editor.cursor(), editor.doc());
            editor.unsure();
        }
    }

    #[test]
    fn arrows_pass_every_place_and_leave(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        keys.iter().for_each(|key| press(&mut editor, key));
        editor.place(editor.cursor().clone(), false);
        walk(&mut editor, Go::Right);
        prop_assert_eq!(editor.cursor(), &Cursor::top(editor.doc().cells.len()));
        let mut back = walk(&mut editor, Go::Left);
        prop_assert_eq!(editor.cursor(), &Cursor::top(0));
        let forth = walk(&mut editor, Go::Right);
        back.reverse();
        prop_assert_eq!(&back, &forth);
        prop_assert_eq!(forth, editor.stops());
    }

    #[test]
    fn undo_gives_back_what_was_there(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        let first = editor.doc().clone();
        let mut steps = vec![];
        for key in keys.iter().filter(|k| !matches!(k, Key::Undo | Key::Redo)) {
            let before = editor.doc().clone();
            press(&mut editor, key);
            if *editor.doc() != before {
                steps.push(before);
            }
        }
        let last = editor.doc().clone();
        let mut undone = 0;
        while editor.undo() {
            undone += 1;
        }
        prop_assert_eq!(editor.doc(), &first);
        prop_assert!(steps.is_empty() || undone > 0);
        while editor.redo() {}
        prop_assert_eq!(editor.doc(), &last);
    }

    #[test]
    fn saved_text_loads_to_the_same_text(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        for key in &keys {
            press(&mut editor, key);
            let saved = editor.text();
            let loaded = Doc::load(&saved);
            prop_assert_eq!(loaded.text(), saved);
        }
    }

    #[test]
    fn any_text_survives_loading(text in "[a-c1-3 $`(){}\\[\\]^_\\\\\n+/]{0,30}") {
        let once = Doc::load(&text).text();
        prop_assert_eq!(&Doc::load(&once).text(), &once);
        if !text.contains("\\(") {
            prop_assert_eq!(once, text);
        }
    }

    #[test]
    fn any_formula_survives_loading(code in "(x|2| |\\+|\\^|_|\\{|\\}|\\(|\\)|\\\\pi|\\\\frac|\\\\sqrt|\\\\left\\(|\\\\right\\)|\\\\foo|\\\\,|\\\\|\\$){1,14}") {
        let text = format!("a \\({code}\\) b");
        let once = Doc::load(&text).text();
        prop_assert_eq!(&Doc::load(&once).text(), &once);
    }

    #[test]
    fn typing_is_seen_in_the_text(keys in "[a-z0-9 ,.]{0,30}") {
        let mut editor = Editor::default();
        editor.type_text(&keys);
        prop_assert_eq!(editor.text(), keys);
    }
}
