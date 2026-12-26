use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};

fn typed(keys: &str) -> Editor {
    let mut editor = Editor::typed("");
    editor.type_text(keys);
    editor
}

fn all_typed_to(cases: &[(&str, &str)]) {
    for (keys, saved) in cases {
        assert_eq!(typed(keys).text(), *saved, "{keys}");
    }
}

#[test]
fn roots_names_and_products_in_a_bracket_are_no_words() {
    all_typed_to(&[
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
