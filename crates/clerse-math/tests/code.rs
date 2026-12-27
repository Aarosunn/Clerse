mod hand;

use clerse_math::cursor::Cursor;
use clerse_math::doc::Doc;
use clerse_math::edit::{Editor, Go};
use hand::typed;

const HALF: &str = "\\(\\dfrac{1}{2}\\)";

fn at_start(text: &str) -> Editor {
    let mut editor = Editor::load(text);
    editor.go(Go::Start, false);
    editor
}

#[test]
fn a_formula_comes_back_when_the_code_around_it_ends() {
    let text = format!("{HALF} and `b`");
    let mut editor = at_start(&text);
    editor.type_char('`');
    assert_eq!(editor.text(), format!("`{HALF} and `b`"));
    editor.backspace();
    assert_eq!(editor.text(), text);

    let mut editor = at_start(&format!("\n{HALF} is\n\\(x^2\\)"));
    editor.type_text("```\nlet a = 1;\n```");
    assert_eq!(
        editor.text(),
        format!("```\nlet a = 1;\n```\n{HALF} is\n\\(x^2\\)")
    );
    assert_eq!(editor.cursor(), &Cursor::top(18));

    let mut editor = at_start("\\(x^2\\) is `code`");
    editor.type_text("`a` ");
    assert_eq!(editor.text(), "`a` \\(x^2\\) is `code`");
}

#[test]
fn a_formula_changed_as_code_stays_as_it_was_changed() {
    let mut editor = at_start(&format!("{HALF}`"));
    editor.type_char('`');
    editor.place(Cursor::top(HALF.len() - 3), false);
    editor.type_char('5');
    editor.go(Go::End, false);
    editor.backspace();
    assert_eq!(editor.text(), "`\\(\\dfrac{1}{52}\\)");
}

#[test]
fn a_formula_that_was_read_keeps_its_code_between_ticks() {
    for text in ["sed 's/\\(foo\\)/\\1/' a.txt", HALF] {
        let mut editor = typed("");
        editor.paste(text);
        for go in [Go::Start, Go::End] {
            editor.go(go, false);
            editor.type_char('`');
        }
        assert_eq!(editor.text(), format!("`{text}`"));
    }
}

#[test]
fn undo_gives_back_a_formula_that_code_covered() {
    let text = format!("{HALF} and `b`");
    let mut editor = at_start(&text);
    editor.type_char('`');
    editor.undo();
    assert_eq!(editor.text(), text);
    editor.redo();
    assert_eq!(editor.text(), format!("`{HALF} and `b`"));
    editor.backspace();
    assert_eq!(editor.text(), text);
}

#[test]
fn what_is_pasted_after_two_ticks_is_code() {
    let mut editor = typed("see ``");
    editor.paste(HALF);
    assert_eq!(editor.text(), format!("see ``{HALF}"));
    editor.type_text("``");
    assert_eq!(editor.text(), format!("see ``{HALF}``"));
}

#[test]
fn after_code_that_holds_ticks_one_can_type_a_formula() {
    for (keys, want) in [
        ("``a`b`` x^2", "``a`b`` \\(x^2\\)"),
        ("``a`b`` \\(x\\)", "``a`b`` \\(x\\)"),
        ("`a\nb` x^2", "`a\nb` \\(x^2\\)"),
        ("`a\nb` \\(x\\)", "`a\nb` \\(x\\)"),
        ("\\(a \\\\) b\\)", "\\(a \\\\) b\\)"),
    ] {
        let editor = typed(keys);
        assert_eq!(editor.text(), want);
        assert_eq!(editor.doc().runs().len(), 1, "{keys}");
        assert_eq!(Doc::load(want).runs().len(), 1, "{keys}");
    }
}

#[test]
fn marks_around_a_formula_that_holds_more_signs_than_it_has_cells() {
    let mut editor = at_start("\\({abcdef}^2\\)");
    editor.type_text("\\(");
    editor.place(Cursor::top(3), false);
    editor.paste("\\)");
    assert_eq!(editor.text(), "\\({abcdef}\\)\\(^2\\)");
}

#[test]
fn marks_that_were_typed_end_the_formula() {
    for keys in [
        "sed 's/\\(foo\\)/\\1/' a.txt",
        "grep '\\(a\\)_b'",
        "grep '\\(a\\)(b)'",
        "grep '\\(foo\\|bar\\)/baz' f",
        "\\(a\\)(b)",
        "\\(a\\)^2 b",
    ] {
        assert_eq!(typed(keys).text(), keys);
    }
    let mut again = Editor::load("\\(a\\)");
    again.type_text("^2");
    assert_eq!(again.text(), "\\(a^2\\)");
}

#[test]
fn marks_that_become_visible_elsewhere_end_nothing_here() {
    let mut editor = at_start("`\\(x\\)` and");
    editor.type_text("y^2");
    editor.delete();
    editor.type_text("(1/2)");
    assert_eq!(
        editor.text(),
        "\\(y^{2\\left(\\frac{1}{2}\\right)}\\)\\(x\\)` and"
    );
}
