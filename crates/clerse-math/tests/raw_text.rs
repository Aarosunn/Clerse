mod hand;

use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use hand::typed;

#[test]
fn words_in_a_bracket_keep_every_sign_as_it_was_typed() {
    for inner in [
        "(`foo` is the base)",
        "(`n` is the count)",
        "(n_sub_steps is the count)",
        "(t_max_ms is it)",
        "(a_b_c is it)",
        "(/tmp is full)",
        "(/home/foo is it)",
        "(x_total's value is 3)",
        "(1/2. Then more",
        "(1/2 of the area)",
        "(50% off, \"or\" 'so')",
        "(a <= b is it)",
        "(x_(-1) is the start)",
        "(sin and int are)",
    ] {
        assert_eq!(typed(inner).text(), inner);
        for before in ["x^2 = ", "x^2 - ", "x^2 + 1 = "] {
            let formula = format!("\\({}\\)", before.trim_end_matches(['-', '=', ' ']));
            let sign = &before[formula.len() - 4..];
            let saved = typed(&format!("{before}{inner}")).text();
            assert_eq!(saved, format!("{formula}{sign}{inner}"));
        }
    }
}

#[test]
fn a_backtick_ends_an_index_that_is_not_done() {
    let saved = "(\\(a_{a\\{}\\)` is it";
    assert_eq!(typed("(a_a{` is it").text(), saved);
    assert_eq!(typed("x^`").text(), "\\(x^{'}\\)");
}

#[test]
fn a_bracket_that_is_a_whole_power_stays_a_formula() {
    for (keys, saved) in [
        ("e^(ikx)", "\\(e^{ikx}\\)"),
        ("e^{ikx}", "\\(e^{ikx}\\)"),
        ("e^(ikx) + 1", "\\(e^{ikx} + 1\\)"),
        ("e^(ikx - iwt) + 1", "\\(e^{ikx - iwt} + 1\\)"),
        ("e^(ikx x t) + 1", "\\(e^{ikx x t} + 1\\)"),
        ("e^(dx dy) + 1", "\\(e^{dx dy} + 1\\)"),
        ("e^(2 pi ikx) + 1", "\\(e^{2 \\pi ikx} + 1\\)"),
        ("y^2 = x_{total}", "\\(y^2 = x_{total}\\)"),
        ("y^2 = E_{kin} + 1", "\\(y^2 = E_{kin} + 1\\)"),
        ("y^2 = E_(kin) + 1", "\\(y^2 = E_{kin} + 1\\)"),
        (
            "y^2 = e^(-E_{ground state}/k) + 1",
            "\\(y^2 = e^{-\\frac{E_{ground state}}{k}} + 1\\)",
        ),
        ("e^{number of items} + 1", "\\(e^{number of items} + 1\\)"),
        ("e^(number of items) + 1", "e^(number of items) + 1"),
        ("e^(is the start) + 1", "e^(is the start) + 1"),
    ] {
        assert_eq!(typed(keys).text(), saved, "{keys}");
    }
}

#[test]
fn a_word_corrected_with_backspace_is_the_corrected_word() {
    for (wrong, right) in [("arxx", "area"), ("poimnt", "point"), ("1/ax", "1/area")] {
        let shared = right.chars().zip(wrong.chars()).take_while(|(a, b)| a == b);
        let shared = shared.count();
        let mut editor = typed(&format!("y^2 = ({wrong}"));
        (shared..wrong.len()).for_each(|_| editor.backspace());
        editor.type_text(&format!("{} is it", &right[shared..]));
        assert_eq!(editor.text(), format!("\\(y^2\\) = ({right} is it"));
    }
}

#[test]
fn a_backspace_that_takes_a_whole_sign_or_only_undoes_it_leaves_words() {
    for (wrong, backs, more, saved) in [
        (
            "\\(y\\)-",
            1,
            " = (number of items)",
            "\\(y\\) = (number of items)",
        ),
        ("\\(y\\),", 1, " = 3", "\\(y\\) = 3"),
        ("x^2 = (pi", 1, "e of items)", "\\(x^2\\) = (pie of items)"),
        (
            "x^2 = (1/2",
            4,
            " is the area)",
            "\\(x^2\\) = ( is the area)",
        ),
        ("x^2 = (a/{b}", 1, " and more", "\\(x^2\\) = (a/{b and more"),
        ("x^2 = (/{}", 1, " some words", "\\(x^2\\) = (/{ some words"),
        (
            "x^2 = (cosr",
            2,
            "cost of items)",
            "\\(x^2\\) = (cost of items)",
        ),
        (
            "x^2 = (log",
            2,
            "ad of items)",
            "\\(x^2\\) = (load of items)",
        ),
        ("x^2 = (log", 1, " of items)", "\\(x^2\\) = (log of items)"),
        ("x^2 = (pir", 2, "int of it)", "\\(x^2\\) = (int of it)"),
        ("x^2 = 5/logr", 2, "load of it", "\\(x^2\\) = 5/load of it"),
        ("x^2 = (cosr", 3, "[the items]", "\\(x^2\\) = [the items]"),
        (
            "x^2 = (a + b)",
            1,
            " for all of it)",
            "\\(x^2\\) = (a + b for all of it)",
        ),
        (
            "\\(y\\),",
            1,
            " = (number of items)",
            "\\(y\\) = (number of items)",
        ),
        (
            "\\(y\\) ",
            1,
            " = 5/number of items",
            "\\(y\\) = 5/number of items",
        ),
        (
            "x^2 = (\\(y\\),",
            1,
            " = 5 and more)",
            "\\(x^2\\) = (\\(y\\) = 5 and more)",
        ),
    ] {
        let mut editor = typed(wrong);
        (0..backs).for_each(|_| editor.backspace());
        editor.type_text(more);
        assert_eq!(editor.text(), saved, "{wrong}");
    }
    for (first, more, saved) in [
        ("", "3 = (number of items)", "\\(a^3\\) = (number of items)"),
        (" ", " = (number of items)", "\\(a^2\\) = (number of items)"),
    ] {
        let mut editor = Editor::load("\\(a^2\\)");
        editor.type_text(first);
        editor.backspace();
        editor.type_text(more);
        assert_eq!(editor.text(), saved);
    }
}

#[test]
fn a_bracket_one_goes_back_into_stays_a_formula_and_loses_no_sign() {
    for (keys, more, saved) in [
        ("y^2 = (pont", "i", "point where"),
        ("y^2 = (usng", "i", "using where"),
    ] {
        let mut editor = typed(keys);
        (0..2).for_each(|_| editor.go(Go::Left, false));
        editor.type_text(more);
        (0..2).for_each(|_| editor.go(Go::Right, false));
        editor.type_text(" where");
        assert_eq!(editor.text(), format!("\\(y^2 = ({saved}\\)"));
    }
    let mut editor = typed("y^2 = (poinrt");
    editor.go(Go::Left, false);
    editor.backspace();
    editor.go(Go::Right, false);
    editor.type_char(' ');
    assert_eq!(editor.text(), "\\(y^2 = (point \\)");
    let mut editor = typed("y^2 = (x + 1)");
    editor.backspace();
    editor.type_text(" for all x)");
    assert_eq!(editor.text(), "\\(y^2\\) = (x + 1 for all x)");
    let mut editor = typed("x^2 = (c");
    editor.go(Go::End, false);
    editor.type_text("1/2 words ");
    assert_eq!(editor.text(), "\\(x^2 = (\\frac{c1}{2} words \\)");
    let mut editor = typed("x^2 = (y^2");
    editor.go(Go::Right, false);
    editor.backspace();
    editor.type_text("3 words ");
    assert_eq!(editor.text(), "\\(x^2\\) = (\\(y^3\\) words ");
    let mut editor = Editor::load("\\(x^2 = y + 1\\)");
    editor.place(Cursor::top(5), false);
    editor.type_char('(');
    editor.go(Go::Right, false);
    editor.type_text(" of the area ");
    assert_eq!(editor.text(), "\\(x^2 = (y of the area  + 1\\)");
    let mut editor = Editor::load("\\(x^2 = (y)\\)");
    editor.place(Cursor::top(5), false);
    editor.type_text("(area is ");
    assert_eq!(editor.text(), "\\(x^2 = (area is (y)\\)");
    let mut editor = typed("x^2 - (c/3");
    editor.go(Go::Right, false);
    editor.type_text("y^2 words ");
    assert_eq!(editor.text(), "\\(x^2 - (\\frac{c}{3}y^2 words \\)");
}

#[test]
fn a_pasted_formula_stays_one_piece_beside_words() {
    let pasted = |before: &str, formula: &str, more: &str| {
        let mut editor = typed(before);
        editor.paste(formula);
        editor.type_text(more);
        editor.text()
    };
    assert_eq!(
        pasted("x^2 = (", "\\(y^2\\)", ", z^2 and more)"),
        "\\(x^2\\) = (\\(y^2\\), \\(z^2\\) and more)"
    );
    assert_eq!(
        typed("\\(x^2\\) = (area is it").text(),
        "\\(x^2\\) = (area is it"
    );
    assert_eq!(
        pasted("x^2 = (a^3, ", "\\(y^2\\)", " and more)"),
        "\\(x^2\\) = (\\(a^3\\), \\(y^2\\) and more)"
    );
    for (before, formula, more) in [
        ("(2 + ", "\\(y^2\\)", " and more)"),
        ("(s", "\\(\\frac{1}{2}\\)", " some words "),
        ("5/", "\\(y\\)", "number of "),
    ] {
        let alone = pasted(before, formula, more);
        assert_eq!(alone, format!("{before}{formula}{more}"));
        let behind = pasted(&format!("x^2 = {before}"), formula, more);
        assert_eq!(behind, format!("\\(x^2\\) = {alone}"));
    }
    let mut editor = typed("a^2 + ");
    editor.paste("\\(\\frac{1}{2}\\)");
    editor.type_text(" is, x^2 = (1/2 of the area)");
    assert_eq!(
        editor.text(),
        "\\(a^2 + \\frac{1}{2}\\) is, \\(x^2\\) = (1/2 of the area)"
    );
}

#[test]
fn words_in_a_bracket_are_found_whatever_stands_below() {
    for (below, saved) in [
        ("\nf \\(g(x)\\)", "\nf \\(g(x)\\)"),
        ("\nso \\(\\frac{1}{2}\\)", "\nso \\(\\frac{1}{2}\\)"),
        ("\n\\(a b (c)\\)", "\n\\(a b (c)\\)"),
    ] {
        for inner in ["(number of items)", "5/number of items", "sqrt(the area)"] {
            let mut editor = Editor::load(below);
            editor.place(Cursor::top(0), false);
            editor.type_text(&format!("x^2 = {inner}"));
            assert_eq!(editor.text(), format!("\\(x^2\\) = {inner}{saved}"));
        }
    }
}

#[test]
fn a_formula_typed_with_marks_in_a_bracket_takes_no_sign_in() {
    for inner in [
        "(\\(x\\)y plane is it)",
        "(\\(y\\)s are the",
        "(\\(y^2\\)2 words ",
        "(2 + \\(y^2\\) and more)",
        "(s\\(y^2\\) and more)",
    ] {
        let alone = typed(inner).text();
        assert_eq!(
            typed(&format!("x^2 = {inner}")).text(),
            format!("\\(x^2\\) = {alone}")
        );
        assert_eq!(alone, inner);
    }
}

#[test]
fn a_power_ends_at_every_sign_that_is_no_letter() {
    let signs = "\u{3000}\u{a0}\u{2009}\u{2192}😀🇫%\u{2014}\u{2026}&\u{ff0c}";
    for sign in signs.chars() {
        for (text, saved) in [("x^2", "\\(x^2\\)"), ("a_1", "\\(a_1\\)")] {
            let keys = format!("{text}{sign}y");
            assert_eq!(typed(&keys).text(), format!("{saved}{sign}y"));
            let mut turned = Editor::typed(&keys);
            turned.select_all();
            turned.toggle();
            assert!(
                turned.text().starts_with(&saved[..saved.len() - 2]),
                "{keys}"
            );
        }
    }
}

#[test]
fn typed_math_signs_do_what_the_sign_for_less_does() {
    let toggled = |text: &str| {
        let mut editor = Editor::typed(text);
        editor.select_all();
        editor.toggle();
        editor.text()
    };
    for text in [
        "x^2<3",
        "x^2 < 3",
        "x^<1",
        "a_1<y",
        "x^2 = 1/2<3",
        "a<b",
        "(1/2)<3",
    ] {
        for sign in "\u{2264}\u{2265}\u{2260}\u{d7}\u{f7}\u{2212}".chars() {
            let with = |text: &str| text.replace('<', &sign.to_string());
            assert_eq!(typed(&with(text)).text(), with(&typed(text).text()));
            assert_eq!(toggled(&with(text)), with(&toggled(text)));
        }
    }
    for text in ["x^か\u{3099}", "x^e\u{301}a + 1"] {
        assert_eq!(toggled(text), typed(text).text());
    }
    assert_eq!(typed("x^2\u{2264}3").text(), "\\(x^2\u{2264}3\\)");
}
