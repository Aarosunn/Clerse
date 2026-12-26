mod hand;

use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use hand::typed;

fn all_typed_to(cases: &[(&str, &str)]) {
    for (keys, saved) in cases {
        assert_eq!(typed(keys).text(), *saved, "{keys}");
    }
}

#[test]
fn roots_names_and_products_in_a_bracket_are_no_words() {
    all_typed_to(&[
        ("x^2 = (-", "\\(x^2 = (-\\)"),
        ("x^2 = (sqrt(2) + 1)", "\\(x^2 = (\\sqrt{2} + 1)\\)"),
        ("x^2 = (2sqrt(x) + 1)", "\\(x^2 = (2\\sqrt{x} + 1)\\)"),
        ("y^2 = (x_total + 1)", "\\(y^2 = (x_{total} + 1)\\)"),
        ("y^2 = (2pir + 1)", "\\(y^2 = (2\\pi r + 1)\\)"),
        ("y^2 = (sinx + 1)", "\\(y^2 = (\\sin x + 1)\\)"),
        (
            "x_1 = (-b + sqrt(b^2 - 4ac))/2a",
            "\\(x_1 = \\frac{-b + \\sqrt{b^2 - 4ac}}{2a}\\)",
        ),
    ]);
    let mut editor = typed("x^2 = (");
    editor.paste("\\(\\overline{x}\\)");
    editor.type_text(" + 1)");
    assert_eq!(editor.text(), "\\(x^2 = (\\overline{x} + 1)\\)");
}

#[test]
fn words_are_found_wherever_they_stand_in_a_bracket() {
    all_typed_to(&[
        ("x^2 = (spin)", "\\(x^2\\) = (spin)"),
        ("x^2 = (into)", "\\(x^2\\) = (into)"),
        ("x^2 = (tox)", "\\(x^2\\) = (tox)"),
        ("x^2 = (more/less) ok", "\\(x^2\\) = (more/less) ok"),
        ("x^2 - (2 (the area)) ok", "\\(x^2\\) - (2 (the area)) ok"),
    ]);
}

#[test]
fn formulas_beside_words_in_a_bracket_stay_formulas() {
    all_typed_to(&[
        (
            "x^2 - (y^2 and z^2) ok",
            "\\(x^2\\) - (\\(y^2\\) and \\(z^2\\)) ok",
        ),
        (
            "x^2 - (2y^2 + 1 and sqrt(z)) ok",
            "\\(x^2\\) - (\\(2y^2 + 1\\) and \\(\\sqrt{z}\\)) ok",
        ),
        (
            "x^2 - (y^2 (see z^3 there) ok",
            "\\(x^2\\) - (\\(y^2\\) (see \\(z^3\\) there) ok",
        ),
    ]);
    let mut editor = Editor::load("\n\\(a^3\\)");
    let last = |editor: &Editor| editor.doc().cells.last().unwrap().math;
    let id = last(&editor);
    editor.place(Cursor::top(0), false);
    editor.type_text("x^2 - (y^2 and z^2) ok");
    assert_eq!(last(&editor), id);
    let mut editor = typed("x^2 - (y^2 and ");
    assert_eq!(editor.cursor(), &Cursor::top(editor.doc().cells.len()));
    let after = editor.state().clone();
    editor.undo();
    assert_eq!(editor.state(), typed("x^2 - (y^2 and").state());
    editor.redo();
    assert_eq!(editor.state(), &after);
}

#[test]
fn whatever_follows_typed_marks_is_text_as_when_it_is_read() {
    assert_eq!(typed("\\(x\\)\rb").text(), "\\(x\\)\nb");
    for text in [
        "grep '\\(ab\\)*c' f",
        "the \\(x\\)s are",
        "\\(x\\)2",
        "\\(x\\)+1",
        "\\(x\\) + 1",
        "(\\(x\\))",
        "\\(x\\)\\(y\\)",
        "\\(x\\)\nb",
        "`\\(x\\)`y",
    ] {
        assert_eq!(typed(text).text(), text);
        let mut read = Editor::load(text);
        read.go(Go::End, false);
        read.type_text(" ok");
        assert_eq!(typed(&format!("{text} ok")).text(), read.text());
    }
}

#[test]
fn two_powers_side_by_side_stay_apart_in_latex() {
    let after = |text: &str, keys: &str| {
        let mut editor = Editor::load(text);
        editor.go(Go::End, false);
        editor.type_text(keys);
        editor.text()
    };
    assert_eq!(after("\\(x^2\\)", "^3"), "\\(x^2{}^3\\)");
    assert_eq!(
        after("\\(\\dfrac12x^{ 2 }\\)", "^3"),
        "\\(\\dfrac12x^{ 2 }{}^3\\)"
    );
    assert_eq!(after("\\(x_1^2\\)", "_3"), "\\(x_1^2{}_3\\)");
    let mut editor = Editor::load("\\(x^2\\)");
    editor.place(Cursor::top(1), false);
    editor.type_text("^3");
    assert_eq!(editor.text(), "\\(x^3{}^2\\)");
}

#[test]
fn a_bracket_with_words_is_judged_like_the_same_keys_in_text() {
    all_typed_to(&[
        ("y^2 = (row_count + 1)", "\\(y^2\\) = (row_count + 1)"),
        ("y^2 = (row_count)", "\\(y^2\\) = (row_count)"),
        ("x^2 = (foo^2 + 1)", "\\(x^2\\) = (foo^2 + 1)"),
        (
            "x^2 = 5/(number of items)",
            "\\(x^2\\) = 5/(number of items)",
        ),
        (
            "x^2 = y^2/(number of items)",
            "\\(x^2 = y^2\\)/(number of items)",
        ),
        (
            "x^2 = sqrt(number of items)",
            "\\(x^2\\) = sqrt(number of items)",
        ),
        (
            "y^2 = (C (2024) is the constant)",
            "\\(y^2\\) = (C (2024) is the constant)",
        ),
        (
            "x^2 = (v (m/s) is the speed)",
            "\\(x^2\\) = (v (m/s) is the speed)",
        ),
        (
            "x^2 = (see (a) and (y^2) there)",
            "\\(x^2\\) = (see (a) and (\\(y^2\\)) there)",
        ),
        (
            "x^2 - (y^2 + 5/(number ",
            "\\(x^2\\) - (\\(y^2\\) + 5/(number ",
        ),
    ]);
    for inner in [
        "C (2024) is",
        "v (m/s) is it",
        "row_count + 1",
        "foo^2 + 1",
        "see (a), (b) and (1/2) or sqrt(2)",
        "is 5/(number of items)",
        "y^2 + 5/(number of items",
    ] {
        let alone = typed(&format!("({inner} ok")).text();
        let behind = typed(&format!("x^2 - ({inner} ok")).text();
        assert_eq!(behind, format!("\\(x^2\\) - {alone}"));
    }
}

#[test]
fn what_was_pasted_beside_words_stays_as_it_was() {
    let mut editor = typed("x^2 = (");
    editor.paste("\\(\\overline{x}\\)");
    editor.type_text(" and more)");
    assert_eq!(editor.text(), "\\(x^2\\) = (\\(\\overline{x}\\) and more)");
}

#[test]
fn a_formula_typed_with_its_marks_is_the_one_that_is_pasted() {
    for text in [
        "\\(x^{2}\\)",
        "\\(e^{x}\\) is",
        "so \\(\\frac{x^2}{3}\\) is",
        "\\(\\frac{x_1}{\\sqrt{y^{2}}} + \\sum_{i=1}^n i\\)",
        "\\(\\left(\\frac{a}{b}\\right)^2\\)",
        "\\(f(x)^{2} + (1/2)\\)",
    ] {
        assert_eq!(typed(text).text(), text);
        assert_eq!(typed(text).doc().runs(), Editor::load(text).doc().runs());
    }
}

#[test]
fn a_mark_that_is_none_ends_at_its_bracket() {
    all_typed_to(&[
        ("C:\\(x86) and x^2", "C:\\(x86) and \\(x^2\\)"),
        ("\\(a\nx^2", "\\(a\n\\(x^2\\)"),
        ("\\(a +\nx^2\\)", "\\(a +\nx^2\\)"),
        ("\\(\\) and x^2", "\\(\\) and \\(x^2\\)"),
        ("\\(a\\) and x^2", "\\(a\\) and \\(x^2\\)"),
    ]);
}

#[test]
fn braces_group_a_power_and_are_not_drawn() {
    all_typed_to(&[
        ("x^{2} is", "\\(x^2\\) is"),
        ("x^{a+b} + 1", "\\(x^{a+b} + 1\\)"),
        ("2^{n}x", "\\(2^nx\\)"),
        ("x^{a", "\\(x^{\\{a}\\)"),
        ("x^{(a+b)c}", "\\(x^{(a+b)c}\\)"),
        ("x_1^{ij}", "\\(x_1^{ij}\\)"),
        ("x^2 = 1/{2a} + 1", "\\(x^2 = \\frac{1}{2a} + 1\\)"),
    ]);
    for text in ["x^{2}", "x^{a+b}", "x_1^{-1}"] {
        let mut editor = Editor::typed(text);
        editor.select_all();
        editor.toggle();
        assert_eq!(editor.text(), typed(text).text(), "{text}");
    }
}

#[test]
fn a_bracket_around_powers_closes_beside_them() {
    all_typed_to(&[
        ("{x_1, x_2}", "{\\(x_1\\), \\(x_2\\)}"),
        ("{x^2}", "{\\(x^2\\)}"),
        ("|x^2|", "|\\(x^2\\)|"),
        ("|x_1|", "|\\(x_1\\)|"),
        ("e^|x| + 1", "\\(e^{|x|} + 1\\)"),
        ("x^2 = 1/|y| + 1", "\\(x^2 = \\frac{1}{|y|} + 1\\)"),
        ("E_1(X)", "\\(E_1(X)\\)"),
        ("E_1[X]", "\\(E_1[X]\\)"),
        ("x_1[0]", "\\(x_1[0]\\)"),
    ]);
}

#[test]
fn an_address_stays_as_it_was_typed() {
    for text in [
        "a_1@x.com",
        "j_d@umich.edu",
        "write to a_b.c@x.com or a_b-c@x.com",
        "a_1#b",
    ] {
        assert_eq!(typed(text).text(), text);
    }
    all_typed_to(&[("x_1 @ y_2", "\\(x_1\\) @ \\(y_2\\)")]);
}

#[test]
fn a_power_goes_back_to_the_keys_it_was_typed_with() {
    for text in [
        "x^0.5", "x^-1", "x^-0.5", "x^2n", "x^*", "x_ij^-1", "x^(1.5a)",
    ] {
        let mut editor = typed(text);
        assert!(editor.doc().has_math(), "{text}");
        editor.select_all();
        editor.toggle();
        assert_eq!(editor.text(), text);
        editor.select_all();
        editor.toggle();
        assert_eq!(editor.text(), typed(text).text());
        let mut editor = typed(text);
        editor.go(Go::Start, false);
        editor.type_char('`');
        editor.go(Go::End, false);
        editor.type_char('`');
        assert_eq!(editor.text(), format!("`{text}`"));
    }
}

#[test]
fn a_brace_that_closed_a_group_is_taken_back_first() {
    let mut editor = typed("x^{2}");
    editor.backspace();
    assert_eq!(editor.text(), typed("x^{2").text());
    editor.type_text("3} + 1");
    assert_eq!(editor.text(), "\\(x^{23} + 1\\)");
}

#[test]
fn words_typed_ahead_of_other_signs_take_nothing_away() {
    let after = |keys: &str, lefts: usize| {
        let mut editor = typed(keys);
        (0..lefts).for_each(|_| editor.go(Go::Left, false));
        editor.type_text("rea ");
        editor.text()
    };
    assert_eq!(after("y^2 = (a/b", 2), "\\(y^2\\) = (area/b ");
    assert_eq!(after("y^2 = ((a) + b", 3), "\\(y^2 = ((area ) + b\\)");
}

#[test]
fn a_letter_in_brackets_that_is_made_math_keeps_its_brackets() {
    for (text, saved) in [
        ("(n)", "\\((n)\\)"),
        ("(a]", "\\((a]\\)"),
        ("()", "\\(()\\)"),
        ("(pi)", "\\(\\pi\\)"),
    ] {
        let mut editor = Editor::load(text);
        editor.select_all();
        editor.toggle();
        assert_eq!(editor.text(), saved);
        editor.undo();
        assert_eq!(editor.text(), text);
    }
}
