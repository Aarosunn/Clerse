mod hand;

use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use clerse_math::node::Slot;
use hand::typed;

fn at(text: &str, cursor: Cursor) -> Editor {
    let mut editor = Editor::load(text);
    editor.place(cursor, false);
    editor
}

#[test]
fn delete_with_unfinished_input_keeps_the_cursor_in_the_text() {
    let mut editor = at("\\(\\frac{1}{2}\\)", Cursor::top(0));
    editor.mark("abcdef", None);
    editor.delete();
    assert_eq!(editor.text(), "\\(1/2\\)");
    assert_eq!(editor.cursor(), &Cursor::top(0));
}

#[test]
fn delete_takes_what_is_behind_the_cursor() {
    for (keys, want) in [
        ("x^2", "\\(x^2\\)"),
        ("y^2 = 1/2", "\\(y^2 = \\frac{1}{2}\\)"),
        ("sqrt(x", "\\(\\sqrt{x}\\)"),
        ("x_1", "\\(x_1\\)"),
    ] {
        let mut editor = typed(keys);
        let cursor = editor.cursor().clone();
        editor.delete();
        assert_eq!((editor.text().as_str(), editor.cursor()), (want, &cursor));
    }
    let end_of_power = Cursor::top(1).enter(1, Slot::Sup, 1);
    let mut editor = at("\\(x^2+1\\)", end_of_power.clone());
    editor.delete();
    assert_eq!(editor.text(), "\\(x^21\\)");
    assert_eq!(editor.cursor(), &end_of_power);
    let mut editor = at("\\(x^2\\) is", end_of_power);
    editor.delete();
    assert_eq!(editor.text(), "\\(x^2\\)is");
    let mut editor = at("\\(ab\\)", Cursor::top(0));
    editor.delete();
    assert_eq!(editor.text(), "\\(b\\)");
}

#[test]
fn a_not_equal_sign_is_made_only_behind_its_first_half() {
    for (keys, want) in [
        ("x^n!", "\\(x^{=n!}\\)"),
        ("x^kn!", "\\(x^{k=n!}\\)"),
        ("x^k!n!", "\\(x^{k\\neq n!}\\)"),
    ] {
        let mut editor = typed(keys);
        editor.go(Go::Left, false);
        editor.go(Go::Left, false);
        editor.type_char('=');
        assert_eq!(editor.text(), want);
    }
    assert_eq!(typed("x^n!= 3").text(), "\\(x^n\\neq 3\\)");
}

#[test]
fn a_selection_ends_at_the_edge_of_a_formula() {
    let text = "so \\({}^{14}C\\) is";
    let mut editor = at(text, Cursor::top(0));
    editor.place(Cursor::top(3), true);
    editor.backspace();
    assert_eq!(editor.text(), "\\({}^{14}C\\) is");
    let mut editor = at(text, Cursor::top(3));
    editor.place(Cursor::top(5), true);
    assert_eq!(editor.copy().unwrap(), "\\({}^{14}C\\)");
    editor.backspace();
    assert_eq!(editor.text(), "so  is");
    let mut editor = at("\\(ax^2\\)", Cursor::top(1));
    editor.place(Cursor::top(2), true);
    assert_eq!(editor.copy().unwrap(), "\\(x^2\\)");
}

#[test]
fn formulas_side_by_side_stay_as_they_came() {
    let (a, half) = ("\\(a\\)", "\\(\\dfrac{1}{2}\\)");
    let mut editor = at(&format!("{a} {half}"), Cursor::top(2));
    editor.backspace();
    assert_eq!(editor.text(), format!("{a}{half}"));
    let mut editor = Editor::load(a);
    editor.paste(half);
    assert_eq!(editor.text(), format!("{a}{half}"));
    let mut editor = Editor::load("\\(a +\\)");
    editor.paste(half);
    assert_eq!(editor.text(), "\\(a +\\dfrac{1}{2}\\)");
    let mut editor = at(&format!("{a}{half}"), Cursor::top(1));
    editor.type_text(" + ");
    assert_eq!(editor.text(), "\\(a + \\dfrac{1}{2}\\)");
}

#[test]
fn words_in_brackets_after_a_formula_stay_words() {
    for text in [
        "(more on that later)",
        "(see below)",
        "(more on that later",
        "(the area)",
    ] {
        for before in ["x^2 - ", "x^2 = ", "x^2 "] {
            let editor = typed(&format!("{before}{text} ok"));
            let want = format!("\\(x^2\\){}{text} ok", &before[3..]);
            assert_eq!(editor.text(), want);
        }
    }
    assert_eq!(typed("x^2 - (y + 1)").text(), "\\(x^2 - (y + 1)\\)");
    assert_eq!(typed("x^2 = (a in B)").text(), "\\(x^2 = (a \\in B)\\)");
}

#[test]
fn a_click_on_the_dots_during_unfinished_input_is_safe() {
    let mut editor = typed("(12/25)");
    editor.go(Go::Start, false);
    editor.mark("ni", None);
    let unsure = editor.unsure();
    editor.toggle_at(unsure[0].clone());
    assert_eq!(editor.text(), "ni\\(\\frac{12}{25}\\)");
    let mut editor = typed("a (12/25)");
    editor.go(Go::Start, false);
    editor.mark("(", None);
    let unsure = editor.unsure();
    editor.toggle_at(unsure[0].clone());
    assert_eq!(editor.text(), "(a \\(\\frac{12}{25}\\)");
}

#[test]
fn a_dollar_in_an_empty_power_makes_it_text_again() {
    assert_eq!(typed("x^$ a").text(), "x^$ a");
    assert_eq!(typed("x^2_$ a").text(), "\\(x^2\\)_$ a");
    assert_eq!(typed("so y^2 = x^$ a").text(), "so \\(y^2\\) = x^$ a");
}

#[test]
fn a_name_with_numbers_in_it_is_a_name() {
    for name in ["t_1_start", "p_2_name", "a_1()", "c_12_chats() {", "x_1_2"] {
        assert_eq!(typed(name).text(), name);
        let sentence = format!("so {name} is");
        assert_eq!(typed(&sentence).text(), sentence);
    }
    assert_eq!(typed("f_1(x)").text(), "\\(f_1(x)\\)");
}

#[test]
fn an_equals_sign_makes_unequal_only_right_behind_the_sign() {
    for (lefts, saved) in [
        (0, "\\(x^2\\neq\\)"),
        (1, "\\(x^{2=!}\\)"),
        (2, "\\(x^{=2!}\\)"),
    ] {
        let mut editor = typed("x^2!");
        (0..lefts).for_each(|_| editor.go(Go::Left, false));
        editor.type_char('=');
        assert_eq!(editor.text(), saved);
    }
}
