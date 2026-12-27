mod hand;

use std::ops::Range;

use clerse_math::cursor::Cursor;
use clerse_math::doc::{Doc, code_spans};
use clerse_math::edit::{Editor, Go};
use hand::typed;
use proptest::prelude::*;

fn pasted(text: &str, at: Cursor, paste: &str) -> String {
    let mut editor = Editor::load(text);
    editor.place(at, false);
    editor.paste(paste);
    editor.text()
}

#[test]
fn a_power_keeps_the_group_it_is_of() {
    for text in ["\\({x+y}^2\\)", "\\({x^2}^3\\)", "\\({a b} _1\\)"] {
        assert_eq!(Doc::load(text).text(), text);
        let mut editor = Editor::load(text);
        editor.type_text(" + 1");
        let changed = text.replace("\\)", " + 1\\)");
        assert_eq!(editor.text(), changed);
    }
}

#[test]
fn a_formula_one_does_not_touch_is_saved_as_it_came() {
    let text = "\\(\\dfrac{1}{2}\\) and \\( a \\le {b} \\)\n\\((a]c)\\)\nend";
    let mut editor = Editor::load(text);
    assert_eq!(editor.text(), text);
    editor.type_text(" x^2");
    assert_eq!(editor.text(), format!("{text} \\(x^2\\)"));
    editor.select_all();
    assert_eq!(editor.copy(), Some(editor.text()));
    let mut other = typed("so ");
    other.paste(text);
    assert_eq!(other.text(), format!("so {text}"));
}

#[test]
fn brackets_typed_inside_the_marks_stay() {
    assert_eq!(typed("\\((x+1)\\)").text(), "\\((x+1)\\)");
    assert_eq!(typed("\\((1/2)\\)").text(), "\\((1/2)\\)");
}

#[test]
fn what_is_pasted_into_a_formula_is_one_line() {
    let exponent = Cursor::top(1).enter(1, clerse_math::node::Slot::Sup, 0);
    for paste in ["sqrt(a\nb)", "\\foo{a\nb}", "(a\tb`c`)", "a\r\nb"] {
        let text = pasted("\\(x^{}\\)", exponent.clone(), paste);
        assert_eq!(Doc::load(&text).runs().len(), 1, "{text}");
    }
}

#[test]
fn code_is_not_changed_by_what_is_pasted_into_it() {
    let half = "\\(\\frac{1}{2}\\)";
    let inline = pasted("`ab`", Cursor::top(2), half);
    assert_eq!(inline, format!("`a{half}b`"));
    let mut editor = typed("see `");
    editor.paste(half);
    editor.type_char('`');
    assert_eq!(editor.text(), format!("see `{half}`"));
}

#[test]
fn a_block_of_code_ends_only_with_a_line_of_ticks() {
    let formula = "\\(\\dfrac{1}{2}\\)";
    for (open, close) in [
        ("```", "```"),
        ("````py", "````"),
        ("  ```", "  ````  "),
        ("> ```", "> ```"),
        ("~~~", "~~~"),
    ] {
        let block = format!("{open}\nprint(\"```\")\n{formula}\n``` no\n{close}\n");
        let doc = Doc::load(&format!("{block}{formula}"));
        assert_eq!(doc.runs().len(), 1, "{block}");
        assert_eq!(doc.text(), format!("{block}{formula}"));
    }
    let chars: Vec<char> = "```a``` b".chars().collect();
    assert_eq!(code_spans(&chars), vec![Range { start: 0, end: 7 }]);
}

#[test]
fn a_label_in_any_alphabet_is_text() {
    for label in ["(A-10)", "(А-10)", "(Ω-3)"] {
        let editor = typed(label);
        assert_eq!(editor.text(), label);
    }
}

const DEEP: usize = 20_000;

#[test]
fn deep_nesting_is_text_and_ends_nothing() {
    let deep = |open: &str, close: &str| format!("{}x{}", open.repeat(DEEP), close.repeat(DEEP));
    let all = [
        deep("(", ")"),
        deep("{", "}"),
        deep("\\sqrt{", "}"),
        deep("x^{", "}"),
        deep("\\left(", "\\right)"),
        deep("\\frac{1}{", "}"),
        "(".repeat(DEEP),
    ];
    for code in all {
        let text = format!("\\({code}\\)");
        assert_eq!(Doc::load(&text).text(), text);
        let mut editor = Editor::typed(&code);
        editor.type_char(')');
        editor.select_all();
        editor.toggle();
        let mut inside = typed("x^");
        inside.paste(&code);
        inside.type_char('2');
        assert_eq!(Doc::load(&inside.text()).text(), inside.text());
    }
}

#[test]
fn nesting_by_keys_ends_before_it_is_too_deep_to_read() {
    for key in ["(", "^", "/", "2/", "sqrt("] {
        let mut editor = typed("x^");
        for _ in 0..300 {
            editor.type_text(key);
        }
        let text = editor.text();
        assert_eq!(
            Doc::load(&text).runs().len(),
            editor.doc().runs().len(),
            "{key}: {text}"
        );
    }
}

#[test]
fn unfinished_input_goes_when_the_text_is_replaced() {
    let mut editor = Editor::load("old");
    editor.mark("é", None);
    editor.select_all();
    editor.paste("new");
    editor.type_char('!');
    assert_eq!(editor.text(), "new!");
}

#[test]
fn backspace_after_select_all_empties_the_text() {
    let mut editor = typed("(1/2)");
    editor.select_all();
    editor.backspace();
    assert_eq!(editor.text(), "");
}

#[test]
fn a_click_on_the_dots_turns_the_text_above_them() {
    let mut editor = typed("(12/25)");
    editor.paste("\\(x\\)");
    let unsure = editor.unsure();
    editor.toggle_at(unsure[0].clone());
    assert_eq!(editor.text(), "\\(\\frac{12}{25}\\)\\(x\\)");
}

#[test]
fn a_bracket_pasted_into_a_closed_one_is_read_back_the_same() {
    let text = "\\(\\left(a]c\\right)\\)";
    let mut editor = Editor::load(text);
    editor.go(Go::Start, false);
    while editor.cursor().at != 2 || editor.cursor().path.len() != 1 {
        editor.go(Go::Right, false);
    }
    editor.paste("[");
    let doc = Doc::load(&editor.text());
    let nodes = |d: &Doc| d.nodes(0..d.cells.len());
    assert_eq!(nodes(editor.doc()), nodes(&doc), "{}", editor.text());
}

#[test]
fn a_long_text_with_much_code_opens_at_once() {
    let text = "say `x` and \\(x\\) or \\(\\) ".repeat(20_000);
    let mut editor = Editor::load(&text);
    editor.type_char('a');
    assert_eq!(editor.text(), format!("{text}a"));
}

#[test]
fn a_text_can_be_shown_as_it_was_typed() {
    let shown = |text| clerse_math::doc::as_typed(text).into_owned();
    assert_eq!(shown("so \\(x^2\\) is \\(\\frac{1}{2}\\)"), "so x^2 is 1/2");
    assert_eq!(shown("`\\(x\\)` costs $5"), "`\\(x\\)` costs $5");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_text_is_saved_as_it_came(
        text in "([a-c1-3 $`~>(){}\\[\\]^_\\\\\\n+/éЯか\u{3099}]|\\\\\\(|\\\\\\)|```|\\\\frac|\\\\left\\(|\\\\right\\)|\\\\dfrac12|\\\\foo){0,24}",
        keys in "[a-z ]{0,3}",
    ) {
        prop_assert_eq!(&Doc::load(&text).text(), &text);
        let mut editor = Editor::load(&format!("{text}\n\nend"));
        editor.type_text(&keys);
        prop_assert_eq!(editor.text(), format!("{text}\n\nend{keys}"));
    }
}

#[test]
fn a_formula_over_two_lines_keeps_its_code_when_more_is_added() {
    let mut editor = Editor::load("\\(\\dfrac{1}{2} +\nb\\)");
    editor.go(Go::End, false);
    editor.type_text(" + 1");
    assert_eq!(editor.text(), "\\(\\dfrac{1}{2} +\nb + 1\\)");
}
