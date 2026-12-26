mod hand;

use clerse_math::cursor::Cursor;
use clerse_math::doc::Doc;
use clerse_math::edit::Editor;
use clerse_math::latex::{parse_latex, to_latex};
use clerse_math::node::{Node, Slot};
use hand::typed;

fn with_one_more(code: &str) -> String {
    let mut editor = Editor::load(&format!("\\({code}\\)"));
    editor.type_text(" + 1");
    editor.text()
}

#[test]
fn a_group_under_a_power_can_be_edited() {
    let mut editor = Editor::load("\\({x+y}^2\\)");
    let end_of_group = Cursor::top(0).enter(0, Slot::Group, 3);
    assert!(editor.stops().contains(&end_of_group));
    editor.place(end_of_group, false);
    editor.backspace();
    editor.type_char('z');
    assert_eq!(editor.text(), "\\({x+z}^2\\)");
    editor.backspace();
    editor.backspace();
    editor.backspace();
    editor.type_char('w');
    assert_eq!(editor.text(), "\\(w^2\\)");
}

#[test]
fn a_group_without_its_power_is_no_group() {
    let mut editor = Editor::load("\\({x+y}^2 + 1\\)");
    editor.place(Cursor::top(1).enter(1, Slot::Sup, 1), false);
    editor.backspace();
    editor.backspace();
    assert_eq!(editor.text(), "\\(x+y + 1\\)");
}

#[test]
fn a_line_break_inside_the_marks_is_a_space() {
    let text = "so \\(a +\nb\\) is";
    let mut editor = Editor::load(text);
    assert_eq!(editor.doc().runs().len(), 1);
    assert_eq!(editor.text(), text);
    editor.place(Cursor::top(7), false);
    editor.type_char('2');
    assert_eq!(editor.text(), "so \\(a + 2b\\) is");
    assert_eq!(typed("\\(a +\nb\\)").doc().runs().len(), 1);
    assert_eq!(typed("\\(a +\nb\\)").text(), "\\(a +\nb\\)");
    assert!(!Doc::load("\\(a +\n\nb\\)").has_math());
    assert!(!typed("\\(a +\n\nb\\)").doc().has_math());
}

#[test]
fn a_tie_is_a_space_and_stays_one() {
    let mut editor = Editor::load("\\(5~\\text{km}\\)");
    editor.type_text(" + x");
    assert_eq!(editor.text(), "\\(5~\\text{km} + x\\)");
    let read = parse_latex("a~b\\sim c").unwrap();
    assert_eq!(read[1], Node::Char('\u{a0}'));
    assert_eq!(read[3], Node::Char('~'));
    assert_eq!(to_latex(&read), "a~b\\sim c");
}

#[test]
fn braces_that_limit_a_command_stay() {
    for code in ["{a \\over b} + c", "x + {\\color{red} y} z", "{\\bf a}"] {
        let row = parse_latex(code).unwrap();
        assert_eq!(to_latex(&row), code);
        assert_eq!(with_one_more(code), format!("\\({code} + 1\\)"));
    }
}

#[test]
fn a_blank_formula_nobody_touched_stays() {
    let mut editor = Editor::load("a \\({} \\) b");
    editor.type_char('c');
    assert_eq!(editor.text(), "a \\({} \\) bc");
}

#[test]
fn brackets_that_do_not_match_are_not_read() {
    for code in [
        "\\left(a}foo)",
        "{\\^{a}",
        "\\left(a",
        "\\frac{\\left(a}{b}",
    ] {
        assert_eq!(parse_latex(code), None, "{code}");
    }
}

#[test]
fn an_accent_is_no_power_sign() {
    let read = parse_latex("\\frac{\\^{a}}{b}").unwrap();
    assert_eq!(to_latex(&read), "\\frac{\\^{a}}{b}");
    assert_eq!(parse_latex("\\^{}"), Some(vec![Node::Char('^')]));
}

#[test]
fn a_space_is_written_only_after_a_command() {
    let row = parse_latex("\\\\ab").unwrap();
    assert_eq!(to_latex(&row), "\\\\ab");
    let row = parse_latex("\\foo a").unwrap();
    assert_eq!(row, [Node::Raw("\\foo".into()), Node::Char('a')]);
    assert_eq!(to_latex(&row), "\\foo a");
}

#[test]
fn a_formula_is_never_saved_as_what_cannot_be_read() {
    for code in ["\\foo{a\\)b}", "\\foo{\\(}", "a ` b", "\\foo{a`b}"] {
        let mut whole = Editor::typed(code);
        whole.select_all();
        whole.toggle();
        let mut inside = typed("x^");
        inside.paste(code);
        for editor in [whole, inside] {
            let text = editor.text();
            let runs = editor.doc().runs().len();
            assert_eq!(Doc::load(&text).runs().len(), runs, "{text}");
        }
    }
}

#[test]
fn what_is_added_to_a_formula_leaves_the_spelling_of_the_rest() {
    let code = "\\dfrac{1}{2} \\le a";
    assert_eq!(with_one_more(code), format!("\\({code} + 1\\)"));
    let mut editor = Editor::load("\\({x+y}\\)");
    editor.type_text("^2");
    assert_eq!(editor.text(), "\\(x+y^2\\)");
}

#[test]
fn a_very_long_formula_is_written_and_read() {
    let code = "a".repeat(200_000);
    assert_eq!(with_one_more(&code), format!("\\({code} + 1\\)"));
}

#[test]
fn a_group_behind_an_unknown_command_is_not_taken_into_it() {
    for (raw, next) in [
        ("\\foo", "{a+b}^2"),
        ("\\overline{x}", "{a+b}^2"),
        ("\\foo", "[a]"),
    ] {
        let [first, second] = [raw, next].map(|code| parse_latex(code).unwrap());
        let row = [first, second].concat();
        assert_eq!(
            parse_latex(&to_latex(&row)).unwrap(),
            [&row[..1], &[Node::Char(' ')], &row[1..]].concat()
        );
    }
}
