mod hand;

use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use clerse_math::node::Node;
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
fn a_space_behind_typed_marks_ends_the_formula_for_brackets_and_powers() {
    for text in [
        "\\(\\to\\) (maps to) is",
        "\\(\\sum\\) (the sum)",
        "\\(\\in\\) (element of)",
        "\\(\\sin\\)  (sine)",
        "\\(\\in\\) [0, 1]",
        "\\(a +\\) (b) + 1",
        "\\(\\sum_{i=1}\\) ^n",
        "\\(\\sum^n\\) _i",
    ] {
        assert_eq!(typed(text).text(), text);
    }
    assert_eq!(typed("x^2 = (a) + 1").text(), "\\(x^2 = (a) + 1\\)");
    assert_eq!(typed("sum_(i=1) ^n").text(), "\\(\\sum_{i=1}^n\\) ");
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
        ("\\(a\nx^2", "\\(a\nx^2"),
        ("\\(a\n\nx^2", "\\(a\n\n\\(x^2\\)"),
        ("\\(a\n \nx^2", "\\(a\n \n\\(x^2\\)"),
        ("\\(a) or\nx^2", "\\(a) or\n\\(x^2\\)"),
        ("a\n\\(b ` c\nx^2", "a\n\\(b ` c\n\\(x^2\\)"),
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
        ("(note\nthat y = x^2) ok", "(note\nthat \\(y = x^2\\)) ok"),
        ("(a\nx_1) ok", "(a\n\\(x_1\\)) ok"),
        ("(a\nx^2 = 1/2) ok", "(a\n\\(x^2 = \\frac{1}{2}\\)) ok"),
        ("(a\n\nx^2) ok", "(a\n\n\\(x^2\\)) ok"),
        (
            "(for all\nn with x^2). Then",
            "(for all\nn with \\(x^2\\)). Then",
        ),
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
    assert_eq!(after("y^2 = (a/b", 2), "\\(y^2 = (\\frac{area}{b} \\)");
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

#[test]
fn a_closed_bracket_keeps_its_end_when_words_are_typed_in_it() {
    let after = |keys: &str, lefts: usize, more: &str| {
        let mut editor = typed(keys);
        (0..lefts).for_each(|_| editor.go(Go::Left, false));
        editor.type_text(more);
        editor.type_char('!');
        editor.text()
    };
    for (keys, lefts, more, saved) in [
        (
            "y^2 = (x + 1)",
            1,
            " for all x",
            "\\(y^2 = (x + 1 for all x!)\\)",
        ),
        ("x^2 + (a)", 1, "rea ", "\\(x^2 + (area !)\\)"),
        ("y^2 = (a) + b", 3, "rea ", "\\(y^2 = (area !) + b\\)"),
        ("y^2 = [a]", 1, "rea ", "\\(y^2 = [area !]\\)"),
        ("y^2 = ([a])", 2, "rea ", "\\(y^2 = ([area !])\\)"),
        ("y^2 = ((a))", 2, "rea ", "\\(y^2 = ((area !))\\)"),
        ("y^2 = sqrt(a)", 1, "rea ", "\\(y^2 = \\sqrt{area !}\\)"),
        ("y^2 = sqrt((a))", 2, "rea ", "\\(y^2 = \\sqrt{(area !)}\\)"),
        (
            "y^2 = sqrt(a)",
            1,
            " + e^sqrt(1) area ",
            "\\(y^2 = \\sqrt{a + e^{\\sqrt{1}} area !}\\)",
        ),
    ] {
        assert_eq!(after(keys, lefts, more), saved, "{keys}");
    }
}

#[test]
fn a_bracket_beside_the_words_keeps_its_end_too() {
    let mut editor = typed("x^2 = (a + y_1(b))");
    let end = editor.cursor().clone();
    let is_behind = |editor: &Editor, letter: char| {
        let Cursor { path, at } = editor.cursor();
        *at > 0 && editor.doc().node_at(path, at - 1) == Some(&Node::Char(letter))
    };
    while !is_behind(&editor, 'a') {
        editor.go(Go::Left, false);
    }
    editor.type_text("rea");
    editor.place(end, false);
    while !is_behind(&editor, 'b') {
        editor.go(Go::Left, false);
    }
    editor.type_text(" +");
    assert_eq!(editor.text(), "\\(x^2 = (area + y_1(b +))\\)");
}

#[test]
fn a_root_one_has_left_is_whole() {
    let mut editor = typed("y^2 = sqrt(a");
    editor.go(Go::End, false);
    editor.go(Go::Left, false);
    editor.type_text("rea ");
    assert_eq!(editor.text(), "\\(y^2 = \\sqrt{area }\\)");
}

#[test]
fn a_power_of_a_fraction_goes_back_to_brackets() {
    let mut editor = Editor::load("\\(\\frac{a}{b}^2\\)");
    editor.select_all();
    editor.toggle();
    assert_eq!(editor.text(), "(a/b)^2");
}

#[test]
fn signs_of_prose_end_a_power_as_when_the_text_is_turned() {
    all_typed_to(&[
        ("x^2's graph", "\\(x^2\\)'s graph"),
        ("x_1's value", "\\(x_1\\)'s value"),
        ("x^2\u{2014}which is", "\\(x^2\\)\u{2014}which is"),
        ("x^2\u{2013}y", "\\(x^2\\)\u{2013}y"),
        ("x^2\u{2026} ok", "\\(x^2\\)\u{2026} ok"),
        ("x^2 & y", "\\(x^2\\) & y"),
        ("x^2&y", "\\(x^2\\)&y"),
        ("x^2#y", "\\(x^2\\)#y"),
        ("x^2\u{ff0c}y", "\\(x^2\\)\u{ff0c}y"),
        ("x^2 = 1/2\u{ff0c}y", "\\(x^2 = \\frac{1}{2}\\)\u{ff0c}y"),
        ("x^2 = 1/b' + c", "\\(x^2 = \\frac{1}{b'} + c\\)"),
        ("x^2` is", "\\(x^2\\)` is"),
        ("x^2\u{b5}", "\\(x^{2\u{b5}}\\)"),
        ("x^か\u{3099}", "\\(x^{か\u{3099}}\\)"),
    ]);
    for sign in "'\u{2014}\u{2026}&#\u{ff0c},;?\"".chars() {
        for (text, saved) in [("x^2", "x^2"), ("1/2.5", "\\frac{1}{2.5}"), ("a_1", "a_1")] {
            let mut editor = Editor::typed(&format!("{text}{sign}"));
            editor.select_all();
            editor.toggle();
            let text = editor.text();
            let is_apart = text.starts_with(&format!("\\({saved}"));
            assert!(
                is_apart || (saved.contains("frac") && sign == '\''),
                "{text}"
            );
        }
    }
}

#[test]
fn words_below_a_line_make_it_text_with_or_without_a_bracket() {
    all_typed_to(&[
        ("x^2 = 5/number of items", "\\(x^2\\) = 5/number of items"),
        (
            "x^2 = y^2/number of items",
            "\\(x^2 = y^2\\)/number of items",
        ),
        ("x^2 = (a+b)/number of", "\\(x^2 = (a+b)\\)/number of"),
        ("x^2 = 5/pi r", "\\(x^2 = \\frac{5}{\\pi}\\) r"),
        ("x^2 = dy/dx + 1", "\\(x^2 = \\frac{dy}{dx} + 1\\)"),
    ]);
}

#[test]
fn latex_typed_over_lines_is_the_one_that_is_pasted() {
    for text in ["\\(y =\n2^{\\frac{1}{2}}\\)", "\\(\ny^{2}\n\\) and"] {
        assert_eq!(typed(text).text(), text);
        assert_eq!(typed(text).doc().runs(), Editor::load(text).doc().runs());
    }
}

#[test]
fn words_in_an_open_bracket_belong_to_the_formula() {
    all_typed_to(&[
        (
            "x^2 = (number of items) ok",
            "\\(x^2 = (number of items)\\) ok",
        ),
        (
            "x^2 = (a (or b) there) ok",
            "\\(x^2 = (a (or b) there)\\) ok",
        ),
        ("x^2 = sqrt(the area) ok", "\\(x^2 = \\sqrt{the area}\\) ok"),
        ("e^(number of items) ok", "\\(e^{number of items}\\) ok"),
        (
            "x^2 = 5/(number of items) ok",
            "\\(x^2 = \\frac{5}{number of items}\\) ok",
        ),
        ("x^2 = (in the box) ok", "\\(x^2 = (in the box)\\) ok"),
        ("x^2 (see below) ok", "\\(x^2\\) (see below) ok"),
        ("(number of items) x^2", "(number of items) \\(x^2\\)"),
    ]);
}

#[test]
fn a_new_line_a_backtick_and_a_dollar_end_an_open_bracket() {
    all_typed_to(&[
        ("x^2 = (more\nthan it)", "\\(x^2 = (more\\)\nthan it)"),
        ("x^2 = (`n` is it) ok", "\\(x^2 = (\\)`n` is it) ok"),
        ("x^2 = (a, `n`) ok", "\\(x^2 = (a, \\)`n`) ok"),
        ("x^2 = ($5 + $3) ok", "\\(x^2 = (\\)$5 + $3) ok"),
        ("y^2 = sqrt($5) ok", "\\(y^2 = \\sqrt{}\\)$5) ok"),
        ("x^2 = 1/2` is", "\\(x^2 = \\frac{1}{2}\\)` is"),
    ]);
    let pasted = |before: &str, text: &str| {
        let mut editor = typed(before);
        editor.paste(text);
        editor.text()
    };
    for text in ["one\ntwo", "the `n` one", "for $5", "so\n\\(y^2\\) is"] {
        assert_eq!(pasted("x^2 = (", text), format!("\\(x^2 = (\\){text}"));
        assert_eq!(pasted("x^2", text), format!("\\(x^2\\){text}"));
    }
    assert_eq!(pasted("x^2 = (", "a + b"), "\\(x^2 = (a + b\\)");
}

#[test]
fn the_switch_is_the_way_out_of_a_bracket() {
    for keys in [
        "x^2 = (number of items)",
        "x^2 = (number of",
        "x^2 = 5/(number of",
        "e^(number of",
        "x^2 = (in the box)",
        "x^2 = (in",
        "x^2 = (this / that)",
        "x^2 = (/tmp is full)",
        "x^2 = (spin, costs, a maximum)",
        "x^2 - (y^2 and z_1)",
    ] {
        let mut editor = typed(keys);
        let formula = editor.text();
        editor.toggle();
        assert_eq!(editor.text(), keys);
        editor.type_text(" and so on");
        assert_eq!(editor.text(), format!("{keys} and so on"));
        let mut editor = typed(keys);
        editor.toggle();
        editor.toggle();
        assert_eq!(editor.text(), formula, "{keys}");
    }
}

#[test]
fn a_slash_with_nothing_before_it_is_a_sign() {
    all_typed_to(&[
        ("x^2 = (a / b)", "\\(x^2 = (a / b)\\)"),
        ("x^2 = (/tmp is full)", "\\(x^2 = (/tmp is full)\\)"),
        ("x^2 = (a/b)", "\\(x^2 = \\left(\\frac{a}{b}\\right)\\)"),
    ]);
}
