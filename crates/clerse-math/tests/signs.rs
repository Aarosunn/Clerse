mod look;

use clerse_math::edit::{Editor, Go};
use clerse_math::font::MathFont;
use clerse_math::math::Ink;
use clerse_math::node::SYMS;
use look::{LOOK, page};

fn typed(keys: &str) -> String {
    let mut editor = Editor::typed("");
    editor.type_text(keys);
    editor.text()
}

#[test]
fn every_sign_is_read_drawn_and_written_as_it_came() {
    let font = MathFont::new().unwrap();
    for sym in &SYMS {
        let drawn = sym.drawn.chars();
        assert!(
            drawn.clone().all(|c| font.glyph(c).is_some()),
            "{}",
            sym.latex
        );
        let mut editor = Editor::load(&format!("\\(a {} b\\)", sym.latex));
        let page = page(editor.doc(), &LOOK);
        let is_code = |ink: &Ink| matches!(ink, Ink::Code { .. });
        assert!(
            !page.inks.iter().any(|(_, p)| is_code(&p.ink)),
            "{}",
            sym.latex
        );
        editor.go(Go::End, false);
        editor.type_text(" + 1");
        assert_eq!(editor.text(), format!("\\(a {} b + 1\\)", sym.latex));
    }
}

#[test]
fn greek_letters_are_typed_by_their_names() {
    for (keys, saved) in [
        ("gamma^2", "\\(\\gamma^2\\)"),
        ("x^2 = phi + 2rho", "\\(x^2 = \\phi + 2\\rho\\)"),
        ("x^2 = 2Delta", "\\(x^2 = 2\\Delta\\)"),
        ("x^2 = upsilon", "\\(x^2 = \\upsilon\\)"),
        ("x^2 = 3Omega", "\\(x^2 = 3\\Omega\\)"),
        ("(phi)", "\\(\\phi\\)"),
        ("(zeta/2)", "\\(\\frac{\\zeta}{2}\\)"),
    ] {
        assert_eq!(typed(keys), saved, "{keys}");
    }
}

#[test]
fn names_of_letters_in_a_sentence_stay_words() {
    for text in [
        "(Delta)",
        "(xi) and (nu)",
        "by (Sigma) ok",
        "phi and rho",
        "the times",
    ] {
        assert_eq!(typed(text), text);
    }
}

#[test]
fn a_sign_that_is_only_a_command_goes_as_one() {
    let mut editor = Editor::load("\\(a \\times b\\)");
    editor.go(Go::End, false);
    editor.backspace();
    assert_eq!(editor.text(), "\\(a \\times\\)");
    editor.type_text("c");
    assert_eq!(editor.text(), "\\(a \\times c\\)");
    editor.backspace();
    editor.backspace();
    assert_eq!(editor.text(), "\\(a \\)");
}

#[test]
fn every_name_is_typed_letter_by_letter_and_turned_back() {
    for sym in SYMS.iter().filter(|s| s.is_word() && s.typed.len() > 2) {
        let mut editor = Editor::load("\\(x^2 +\\)");
        editor.go(Go::End, false);
        editor.type_text(&format!(" 2{}", sym.typed));
        assert!(editor.text().contains(sym.latex), "{}", editor.text());
        editor.select_all();
        editor.toggle();
        assert_eq!(editor.text(), format!("x^2 + 2{}", sym.typed));
        editor.select_all();
        editor.toggle();
        assert!(editor.text().contains(sym.latex), "{}", editor.text());
    }
}
