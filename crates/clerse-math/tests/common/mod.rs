use clerse_math::edit::{Editor, Go};
use proptest::prelude::*;

#[derive(Clone, Debug)]
pub(crate) enum Key {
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

const CHARS: &str = "xyab12 ^_/()[]+-*=<>!~.,$`{}\\%'|&# \n中éЯか\u{3099}";
const WORDS: [&str; 33] = [
    "phi",
    "Delta",
    "epsilon",
    "\\times ",
    "\\(a \\times \\nu b\\)",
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
    "(А-10)",
    "\n```\n",
    "\n",
    "か\u{3099}",
];
pub(crate) const TEXTS: [&str; 17] = [
    "",
    "so \\(y = 2x^2 + \\pi\\) is",
    "\\(\\frac{1}{2}\\)",
    "\\(\\overline{x} + 1\\) (1/2) x",
    "\\(\\sum_{i=1}^n \\sqrt{i}\\)\\(a\\)",
    "`\\(x\\)` and \\(\\left(\\frac{a}{b}\\right)^2\\)",
    "one\ntwo \\(x^{}\\)\n\nthree",
    "\\(x^2{}^3 {}_1 (a\\)",
    "\\(\\sin x \\to \\infty\\), 中文 👩‍👩‍👧",
    "\\({x+y}^2 \\le \\dfrac{1}{2}\\)",
    "```\nprint(\"```\") \\(\\dfrac{1}{2}\\)\n```\n\\(x^2\\)",
    "- one\n  - \\(x^2\\) two\n    ```\n    \\(y\\)\n    ```\n> \\((a]c)\\)",
    "か\u{3099}か\u{3099} \\(Я_1 + か\\) (А-10)",
    "so \\({}^{14}C +\nx~y\\) `a` \\({a \\over b} + {x+y}^2\\)",
    "\\({x + {a+b}^2}_1^{{c+d}^e}\\) \\({} \\) ``a`b`` \\(\\foo b\\)",
    "\\(a\\) \\(\\dfrac{1}{2}\\)\\(\\pi\\) `\\(x\\)",
    "\\(\\left(a]c\\right)\\) and \\(\\sqrt{\\left(\\frac{a+b}{c}\\right)} + (x+y)\\)",
];

pub(crate) fn keys() -> impl Strategy<Value = Vec<Key>> {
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
    let rare = prop_oneof![25 => key, 1 => Just(Key::SelectAll)];
    prop::collection::vec(rare, 0..40)
}

pub(crate) fn press(editor: &mut Editor, key: &Key) {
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
