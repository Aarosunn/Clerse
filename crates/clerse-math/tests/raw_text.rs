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
    ] {
        assert_eq!(typed(keys).text(), saved, "{keys}");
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
        ("x^2 = 5/logr", 2, "load of it", "\\(x^2\\) = 5/load of it"),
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
    ] {
        let mut editor = typed(wrong);
        (0..backs).for_each(|_| editor.backspace());
        editor.type_text(more);
        assert_eq!(editor.text(), saved, "{wrong}");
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
    let mut editor = typed("x^2 = (c");
    editor.go(Go::End, false);
    editor.type_text("1/2 words ");
    assert_eq!(editor.text(), "\\(x^2 = (\\frac{c1}{2} words \\)");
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
        typed("\\(x^2\\) = (area is it").text(),
        "\\(x^2\\) = (area is it"
    );
    for (before, formula, more) in [
        ("(2 + ", "\\(y^2\\)", " and more)"),
        ("(s", "\\(\\frac{1}{2}\\)", " some words "),
        ("5/", "\\(y\\)", "number of "),
    ] {
        let alone = pasted(before, formula, more);
        assert_eq!(alone, format!("{before}{formula}{more}"));
    }
    let mut editor = typed("a^2 + ");
    editor.paste("\\(\\frac{1}{2}\\)");
    editor.type_text(" is, x^2 (1/2 of the area)");
    assert_eq!(
        editor.text(),
        "\\(a^2 + \\frac{1}{2}\\) is, \\(x^2\\) (1/2 of the area)"
    );
}

#[test]
fn words_below_a_line_are_found_whatever_stands_below() {
    for (below, saved) in [
        ("\nf \\(g(x)\\)", "\nf \\(g(x)\\)"),
        ("\nso \\(\\frac{1}{2}\\)", "\nso \\(\\frac{1}{2}\\)"),
        ("\n\\(a b (c)\\)", "\n\\(a b (c)\\)"),
    ] {
        let mut editor = Editor::load(below);
        editor.place(Cursor::top(0), false);
        editor.type_text("x^2 = 5/number of items");
        assert_eq!(
            editor.text(),
            format!("\\(x^2\\) = 5/number of items{saved}")
        );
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
        assert_eq!(typed(inner).text(), inner);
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

#[test]
fn a_word_below_a_line_corrected_with_backspace_is_the_corrected_word() {
    for (wrong, backs, more, saved) in [
        (
            "5/nuxx",
            2,
            "mber of items",
            "\\(x^2\\) = 5/number of items",
        ),
        ("5/1/2", 4, "load of it", "\\(x^2\\) = 5/load of it"),
        ("5/x^2", 3, "number of", "\\(x^2\\) = 5/number of"),
        ("5/pi", 1, "ne of", "\\(x^2\\) = 5/pine of"),
        ("(a+b)/nx", 1, "umber of", "\\(x^2 = (a+b)\\)/number of"),
        (
            "5/2*nx",
            1,
            "umber of",
            "\\(x^2 = \\frac{5}{2}\\)*number of",
        ),
    ] {
        let mut editor = typed(&format!("x^2 = {wrong}"));
        (0..backs).for_each(|_| editor.backspace());
        editor.type_text(more);
        assert_eq!(editor.text(), saved, "{wrong}");
    }
}

#[test]
fn a_decimal_behind_typed_marks_stays_out_of_the_formula() {
    for text in ["\\(a^2\\).1", "\\(x_1\\).5 is", "\\(a^2\\).1/2"] {
        assert_eq!(typed(text).text(), text);
    }
    assert_eq!(typed("x^2.5").text(), "\\(x^{2.5}\\)");
}

#[test]
fn words_below_a_line_can_be_undone() {
    let mut editor = typed("x^2 = 5/number ");
    let after = editor.state().clone();
    editor.undo();
    assert_eq!(editor.state(), typed("x^2 = 5/number").state());
    editor.redo();
    assert_eq!(editor.state(), &after);
}

#[test]
fn words_pasted_behind_a_power_stay_out_of_it() {
    let pasted = |keys: &str, text: &str| {
        let mut editor = typed(keys);
        editor.paste(text);
        editor.text()
    };
    for (keys, text, saved) in [
        ("x^2", " is the area", "\\(x^2\\) is the area"),
        ("x^2", "3 is the area", "\\(x^{23}\\) is the area"),
        ("x^2", "+1", "\\(x^2\\)+1"),
        ("x^2", "'s graph", "\\(x^2\\)'s graph"),
        ("x^2", ", where", "\\(x^2\\), where"),
        ("x^2", "\u{2014}which", "\\(x^2\\)\u{2014}which"),
        ("x^2", "\u{2264} 3", "\\(x^2\\)\u{2264} 3"),
        ("x^2", "é is", "\\(x^{2é}\\) is"),
        ("x_1", " is the first", "\\(x_1\\) is the first"),
        ("x_1", "(t) is", "\\(x_1\\)(t) is"),
        ("x^2", "(a + b) is", "\\(x^{2(a + b)}\\) is"),
        ("x^2", ".5 is", "\\(x^{2.5}\\) is"),
        ("x^2", ". Then", "\\(x^2\\). Then"),
        ("y = 1/x^2", "+1", "\\(y = \\frac{1}{x^2+1}\\)"),
        ("y = 1/x^2", " is", "\\(y = \\frac{1}{x^2}\\) is"),
        ("y^2 = sum_i", "=1, ok", "\\(y^2 = \\sum_{i=1}\\), ok"),
        ("x^2", "!= 3", "\\(x^2\\)!= 3"),
        ("x^2", "3!= 4", "\\(x^{23}\\)!= 4"),
        ("x^2!", "= 3", "\\(x^2\\)!= 3"),
        ("x^2", "a/b is", "\\(x^{2\\frac{a}{b}}\\) is"),
        ("x^2", "a/b+1", "\\(x^{2\\frac{a}{b}+1}\\)"),
        ("x^2", "|a| is", "\\(x^2\\)|a| is"),
        ("x^|a", "| is", "\\(x^{|a|}\\) is"),
        ("x^2", "| is", "\\(x^2\\)| is"),
        ("x^2", "^-1 is", "\\(x^{2^{-1}}\\) is"),
        ("x^2", "a^{b + c} is", "\\(x^{2a^{b + c}}\\) is"),
        ("x^2", "a_1(x) is", "\\(x^{2a_1(x)}\\) is"),
        ("x^2", "\\(\\frac{1}{2}\\) is", "\\(x^{2\\frac{1}{2}}\\) is"),
        ("x^2", "\\(\\frac{1}{2}\\)", "\\(x^{2\\frac{1}{2}}\\)"),
        ("x^", " is the area", "\\(x^{ is the area}\\)"),
        ("x^", "\\(\\frac{1}{2}\\)", "\\(x^{\\frac{1}{2}}\\)"),
    ] {
        assert_eq!(pasted(keys, text), saved, "{keys} + {text:?}");
    }
    let mut inner = Editor::load("\\(x^2 + 1\\)");
    inner.place(
        clerse_math::cursor::Cursor::top(1).enter(1, clerse_math::node::Slot::Sup, 1),
        false,
    );
    inner.paste(" is");
    assert_eq!(inner.text(), "\\(x^2\\) is\\( + 1\\)");
    let mut middle = typed("x^23");
    middle.go(Go::Left, false);
    middle.paste(" is ");
    assert_eq!(middle.text(), "\\(x^{2 is 3}\\)");
    let mut start = typed("x^2");
    start.go(Go::Left, false);
    start.paste(" is ");
    assert_eq!(start.text(), "\\(x^{ is 2}\\)");
    let mut undone = typed("x^2");
    undone.paste(" is the area");
    undone.undo();
    assert_eq!(undone.text(), "\\(x^2\\)");
    undone.redo();
    assert_eq!(undone.text(), "\\(x^2\\) is the area");
}

#[test]
fn a_pasted_bracket_closes_the_one_opened_before_the_power() {
    for (keys, text, saved) in [
        ("(the area x^2", ") is big", "(the area \\(x^2\\)) is big"),
        ("(the area x^2", "), which", "(the area \\(x^2\\)), which"),
        ("(the area x^2", ")", "(the area \\(x^2\\))"),
        ("[the area x^2", "] is", "[the area \\(x^2\\)] is"),
        ("(the area x^2", "3) is", "(the area \\(x^{23}\\)) is"),
        ("(the area x^2", "(a)) is", "(the area \\(x^{2(a)}\\)) is"),
        (
            "(the area x^2",
            "sqrt(4)) is",
            "(the area \\(x^{2\\sqrt{4}}\\)) is",
        ),
        ("(the area x^2", "a^3) is", "(the area \\(x^{2a^3}\\)) is"),
        (
            "(the area 1/x^2",
            ") is",
            "(the area \\(\\frac{1}{x^2}\\)) is",
        ),
        ("x^2 = (y^2", ") is it", "\\(x^2 = (y^2)\\) is it"),
        ("x^2 = (y^2", "), so", "\\(x^2 = (y^2)\\), so"),
        ("x^2 = (y^2", " + 1) is it", "\\(x^2 = (y^2 + 1)\\) is it"),
        ("x^2 = ((y^2", ")) is it", "\\(x^2 = ((y^2))\\) is it"),
        ("e^(x^2", ") is", "\\(e^{x^2}\\) is"),
        ("e^(2(x^2", ")) is", "\\(e^{2(x^2)}\\) is"),
        ("e^(2(x^2", ") + 1) is", "\\(e^{2(x^2) + 1}\\) is"),
        ("y = sqrt(x^2", ") is", "\\(y = \\sqrt{x^2}\\) is"),
        ("y = sqrt(2(x^2", ")) is", "\\(y = \\sqrt{2(x^2)}\\) is"),
        ("x^2", ") is", "\\(x^{2)}\\) is"),
        ("(a) x^2", ") is", "(a) \\(x^{2)}\\) is"),
    ] {
        let mut editor = typed(keys);
        editor.paste(text);
        assert_eq!(editor.text(), saved, "{keys} + {text:?}");
        let by_hand = typed(&format!("{keys}{text}"));
        assert_eq!(by_hand.text(), saved, "{keys}{text} typed by hand");
    }
    let mut closed = Editor::load("\\((x^2)\\)");
    closed.place(
        clerse_math::cursor::Cursor::top(0)
            .enter(0, clerse_math::node::Slot::Fence, 1)
            .enter(1, clerse_math::node::Slot::Sup, 1),
        false,
    );
    closed.paste(" + 1) is");
    assert_eq!(closed.text(), "\\((x^2 + 1) is)\\)");
    let mut index = typed("e^x_1");
    index.paste("(t) is");
    assert_eq!(index.text(), typed("e^x_1(t) is").text());
    let mut back = typed("e^(x^2");
    back.paste(") is");
    back.backspace();
    assert_eq!(back.text(), "\\(e^{x^2}\\) i");
}

#[test]
fn a_paste_behind_a_power_follows_typing_in_small_cases() {
    for (keys, text, saved) in [
        ("x_1", "^2 is", "\\(x_1^2\\) is"),
        ("e^{x^2", "} is", "\\(e^{x^2}\\) is"),
        ("x^n", ".5", "\\(x^n\\).5"),
        ("x^2", "/(n+1)+1", "\\(x^{2/(n+1)}\\)+1"),
    ] {
        let mut editor = typed(keys);
        editor.paste(text);
        assert_eq!(editor.text(), saved, "{keys} + {text:?}");
    }
}

#[test]
fn a_word_pasted_behind_an_index_stays_whole() {
    for (keys, text, saved) in [
        ("x_i", "th element", "x_ith element"),
        ("n_t", "otal is", "n_total is"),
        ("x_1", "max is", "x_1max is"),
        ("x_a", "lphabet is", "x_alphabet is"),
        ("x_i", "th", "x_ith"),
        ("x_i", "j is", "\\(x_{ij}\\) is"),
        ("x_1", "23 is", "\\(x_{123}\\) is"),
        ("x_i", "_max is", "x_i_max is"),
        ("x_i", ",j is", "\\(x_i\\),j is"),
        ("x_1", ".5 is", "x_1.5 is"),
        ("x_ä", "öü is", "x_äöü is"),
    ] {
        let mut editor = typed(keys);
        let before = editor.text();
        editor.paste(text);
        assert_eq!(editor.text(), saved, "{keys} + {text:?}");
        let by_hand = typed(&format!("{keys}{text}"));
        assert_eq!(by_hand.text(), saved, "{keys}{text} typed by hand");
        editor.undo();
        assert_eq!(editor.text(), before, "{keys} + {text:?} taken back");
    }
}
