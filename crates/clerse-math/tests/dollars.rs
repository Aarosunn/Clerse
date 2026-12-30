mod hand;

use clerse_math::cursor::Cursor;
use clerse_math::doc::{Doc, FORMULA};
use clerse_math::edit::{Editor, Go, can_be_math};
use hand::typed;
use proptest::prelude::*;

fn formulas(editor: &Editor) -> usize {
    editor.doc().runs().len()
}

fn assert_plain(editor: &Editor, want: &str) {
    assert_eq!(editor.text(), want);
    assert_eq!(formulas(editor), 0, "{want}");
}

fn between_dollars(mut editor: Editor) -> Editor {
    editor.go(Go::Start, false);
    editor.type_char('$');
    editor.go(Go::End, false);
    editor.type_char('$');
    editor
}

#[test]
fn text_between_dollars_is_sent_and_shown_as_typed() {
    for keys in [
        "solve $x^2 + 1 = 0$ for me",
        "$$x^2$$",
        "$$ x^2 $$",
        "$$\nx^2\n$$",
        "$$ a = $5 + x^2 $$",
        "$ x^2$",
        "$x^{n+1}$ and $x^(n+1)$",
        "$e^{-x^2}$",
        "$x^{a}_{b}$",
        "$x^2 -> y$",
        "$\\sum_{i=1}^{n} x_i^{2}$",
        "$2x^2 + 1 = 3$",
        "$x^2$$y^2$",
        "$x^2$5",
        "take 2 $x^2$ now",
        "$x$`y^2`$z$",
        "$a `b` x^2$",
        "$y^2 = sqrt(x$",
        "$\\(x^2\\)$",
    ] {
        assert_plain(&typed(keys), keys);
    }
}

#[test]
fn loaded_formulas_between_dollars_are_plain_until_the_pair_opens() {
    for (text, formula) in [
        (r"$5 and \(x^2\) or $6", r"\(x^2\)"),
        ("$x\n\\(y^2\\) is z$", r"\(y^2\)"),
    ] {
        let editor = Editor::load(text);
        assert_eq!(editor.text(), text);
        let runs = editor.doc().runs();
        assert_eq!(runs.len(), 1, "{text}");
        assert_eq!(editor.doc().text_of(runs[0].clone()), formula);
    }

    for text in [
        r"$\(x^2\)$",
        r"$$\(x^2\)$$",
        r"$b\(\frac{1}{2}\)$",
        r"$é\(x^2\) and \(y^2\)$",
    ] {
        assert_plain(&Editor::load(text), text);
    }

    let mut editor = Editor::load(r"$\(x^2\)$");
    editor.backspace();
    assert_eq!(formulas(&editor), 1);
    assert_eq!(editor.text(), r"$\(x^2\)");

    let mut editor = Editor::load(r"\(y\)");
    editor.go(Go::Start, false);
    editor.paste(r"$\(x\)$");
    assert_eq!(editor.text(), r"$\(x\)$\(y\)");
    assert_eq!(formulas(&editor), 1);
    editor.backspace();
    assert_eq!(editor.text(), r"$\(x\)\(y\)");
    assert_eq!(formulas(&editor), 2);
}

#[test]
fn a_formula_with_a_line_break_is_loaded_past_single_dollars() {
    for (text, expected) in [
        ("$\\(x +\ny\\)$", ["\\(x +\ny\\)"].as_slice()),
        (
            "a $\\(\\dfrac{1}{2} +\n{b}\\) c$ d",
            ["\\(\\dfrac{1}{2} +\n{b}\\)"].as_slice(),
        ),
        (
            "$\\(x\\) \\(a +\nb\\)$",
            [r"\(x\)", "\\(a +\nb\\)"].as_slice(),
        ),
    ] {
        let doc = Doc::load(text);
        assert_eq!(doc.text(), text);
        let runs: Vec<_> = doc.runs().into_iter().map(|run| doc.text_of(run)).collect();
        assert_eq!(runs, expected, "{text:?}");
    }
}

fn assert_keys_go_behind(text: &str, keys: &str) {
    let mut editor = Editor::load(text);
    let had = formulas(&editor);
    editor.type_text(keys);
    assert_eq!(editor.text(), format!("{text}{keys}"));
    assert_eq!(formulas(&editor), had, "{text:?} {keys:?}");
}

#[test]
fn a_loaded_formula_with_a_line_break_keeps_its_marks() {
    for text in [
        "$\\(+\n\\)$\n\nend",
        "$\\(x +\ny\\)$ so",
        "$\\(\\dfrac{1}{2} +\ny\\)$ so",
        "$\\(x\\) \\(a +\nb\\)$ so",
        "$\\(a +\nb\\) \\(x\\)$ so",
        "$5 \\(x\\) and \\(a +\nb\\)$ so",
    ] {
        for keys in [" ", "a", "z b"] {
            assert_keys_go_behind(text, keys);
        }
    }
}

#[test]
fn without_a_closing_dollar_a_formula_is_a_formula() {
    for (keys, want) in [
        ("solve x^2 + 1 = 0 for me", "solve \\(x^2 + 1 = 0\\) for me"),
        ("$x^2 + 1", "$\\(x^2 + 1\\)"),
        ("$x^2 $", "$\\(x^2\\) $"),
        ("$HOME and x^2", "$HOME and \\(x^2\\)"),
        ("$x\ny^2 is z$", "$x\n\\(y^2\\) is z$"),
        ("$$x\n\ny^2 $$", "$$x\n\n\\(y^2\\) $$"),
        ("$x$ and y^2", "$x$ and \\(y^2\\)"),
        ("$x$ and y^2 and $z$", "$x$ and \\(y^2\\) and $z$"),
        ("$a `b` c$ x^2", "$a `b` c$ \\(x^2\\)"),
        ("`$` x^2 is y$", "`$` \\(x^2\\) is y$"),
    ] {
        assert_eq!(typed(keys).text(), want);
    }
}

#[test]
fn a_price_changes_nothing_for_a_formula_after_it() {
    for (keys, want) in [
        (
            "it costs $5 and x^2 is right",
            "it costs $5 and \\(x^2\\) is right",
        ),
        ("costs $5, x^2 and $6", "costs $5, \\(x^2\\) and $6"),
        ("US$5, x^2 or US$6", "US$5, \\(x^2\\) or US$6"),
        ("5$ and x^2 costs 6$", "5$ and \\(x^2\\) costs 6$"),
        ("5 $, x^2 costs 6$", "5 $, \\(x^2\\) costs 6$"),
        (
            "y^2 = 5$ and x^2 costs 6$",
            "\\(y^2\\) = 5$ and \\(x^2\\) costs 6$",
        ),
        ("$5 and x^2 and $y$", "$5 and \\(x^2\\) and $y$"),
    ] {
        assert_eq!(typed(keys).text(), want);
    }
}

#[test]
fn a_formula_comes_back_when_its_closing_dollar_goes() {
    let mut editor = typed("$x^{n+1}$");
    editor.backspace();
    assert_eq!(editor.text(), "$\\(x^{n+1}\\)");
    editor.type_char('$');
    assert_plain(&editor, "$x^{n+1}$");
    editor.undo();
    assert_eq!(editor.text(), "$\\(x^{n+1}\\)");
    editor.redo();
    assert_plain(&editor, "$x^{n+1}$");
}

#[test]
fn letters_that_were_corrected_are_the_ones_that_count() {
    let mut editor = typed("$x^{n+2");
    editor.backspace();
    editor.type_text("1} + y^{mk");
    editor.backspace();
    editor.type_text("}$");
    assert_plain(&editor, "$x^{n+1} + y^{m}$");

    let mut editor = typed("$x^{n}");
    editor.undo();
    editor.type_text("+1}$");
    assert_plain(&editor, "$x^{n+1}$");

    let mut editor = typed("$x^2 + 12");
    editor.go(Go::Left, true);
    editor.type_text("3$");
    assert_plain(&editor, "$x^2 + 13$");

    let mut editor = typed("$x^{n+1}");
    editor.go(Go::Left, false);
    editor.backspace();
    editor.type_char('2');
    editor.go(Go::End, false);
    editor.type_char('$');
    assert_plain(&editor, "$x^{n+2}$");
}

#[test]
fn dollars_can_come_after_the_formula() {
    for keys in ["x^{n+1} y", "(1/2)"] {
        assert_plain(&between_dollars(typed(keys)), &format!("${keys}$"));
    }

    let mut editor = typed("x^{n+1}$");
    editor.go(Go::Start, false);
    editor.type_char('$');
    assert_plain(&editor, "$x^{n+1}$");
    assert_eq!(editor.cursor(), &Cursor::top(1));
}

#[test]
fn words_in_front_leave_the_cursor_between_the_dollars() {
    let mut editor = typed("$x^2$");
    editor.place(Cursor::top(2), false);
    editor.put_in_front("so ");
    assert_plain(&editor, "so $x^2$");
    assert_eq!(editor.cursor(), &Cursor::top(5));
}

#[test]
fn a_formula_changed_in_the_middle_is_written_as_it_is_now() {
    for (keys, at, key, want) in [
        ("x^{2}+y", 3, '3', "$x^2+3y$"),
        ("y + x^{2}", 1, 'z', "$yz + x^2$"),
    ] {
        let mut editor = typed(keys);
        editor.place(Cursor::top(at), false);
        editor.type_char(key);
        assert_plain(&between_dollars(editor), want);
    }
    let mut editor = typed("x^{n+1}");
    editor.go(Go::Left, false);
    editor.go(Go::Left, false);
    editor.type_char('2');
    assert_plain(&between_dollars(editor), "$x^{n+21}$");
}

#[test]
fn letters_before_a_formula_are_kept_with_it() {
    let mut editor = typed("$ = x^{2}");
    editor.go(Go::Start, false);
    editor.go(Go::Right, false);
    editor.type_text("2y");
    editor.go(Go::End, false);
    editor.type_char('$');
    assert_plain(&editor, "$2y = x^{2}$");
}

#[test]
fn nothing_begins_between_dollars_that_are_there() {
    for loaded in ["$ = 1$", "$$ = 1$$"] {
        let mut editor = Editor::load(loaded);
        editor.place(Cursor::top(loaded.find(' ').unwrap()), false);
        editor.type_text("x^2/sqrt(3) + \\(y\\)");
        editor.paste("\\(z\\)");
        let want = loaded.replace(" =", "x^2/sqrt(3) + \\(y\\)\\(z\\) =");
        assert_plain(&editor, &want);
    }
}

#[test]
fn a_draft_from_before_a_restart_is_closed_like_a_new_one() {
    let mut editor = Editor::load("$\\(x^{n}\\)");
    editor.type_char('$');
    assert_plain(&editor, "$x^{n}$");
    let mut editor = Editor::load("$\\(x^{n}\\)");
    editor.type_text(" = 1$");
    assert_plain(&editor, "$x^{n} = 1$");
    let mut editor = Editor::load("$");
    editor.type_text("x^{n}");
    editor.paste("$ is");
    assert_plain(&editor, "$x^{n}$ is");
}

#[test]
fn a_text_that_was_put_in_keeps_its_marks_between_dollars() {
    let text = "$\\(x^2\\)$ is $5";
    let mut editor = Editor::load(text);
    editor.type_text(" and y^2");
    assert_eq!(editor.text(), format!("{text} and \\(y^2\\)"));
    let mut editor = typed("$");
    editor.paste("a \\(\\dfrac12\\) b");
    editor.type_char('$');
    assert_plain(&editor, "$a \\(\\dfrac12\\) b$");
}

#[test]
fn no_button_and_no_dots_offer_a_formula_between_dollars() {
    let chars: Vec<char> = "$a `b` c = d$ `e` f = g".chars().collect();
    assert!(!can_be_math(&chars, &(7..12)));
    assert!(can_be_math(&chars, &(18..23)));
    let editor = typed("(12/25) $(12/25)$ (24/7)");
    let dotted = editor.unsure().into_iter();
    let dotted: Vec<String> = dotted.map(|range| editor.doc().text_of(range)).collect();
    assert_eq!(dotted, ["(12/25)", "(24/7)"]);
}

fn assert_no_math_offered(mut editor: Editor, from: usize, to: usize) {
    editor.place(Cursor::top(from), false);
    editor.place(Cursor::top(to), true);
    let (text, had) = (editor.text(), formulas(&editor));
    assert_eq!(editor.selection_turns_into(), None, "{text} {from}..{to}");
    editor.toggle();
    assert_eq!(editor.text(), text, "{from}..{to}");
    assert_eq!(formulas(&editor), had, "{text} {from}..{to}");
    assert_eq!(editor.selection(), Some((vec![], from..to)), "{text}");
}

#[test]
fn no_formula_is_offered_where_it_would_make_two_prices_a_pair() {
    let text = "$5(12/25)a/b$5";
    let chars: Vec<char> = text.chars().collect();
    for to in 2..=12 {
        assert!(!can_be_math(&chars, &(1..to)), "1..{to}");
        for editor in [typed(text), Editor::load(text)] {
            assert_eq!(editor.text(), text);
            assert_no_math_offered(editor, 1, to);
        }
    }

    let editor = typed("$5, sqrt($5");
    assert_eq!(editor.text(), "$5, \\(\\sqrt{}\\)$5");
    assert_eq!(formulas(&editor), 1);
    let end = editor.doc().cells.len();
    let chars: Vec<char> = format!("$5, {FORMULA}$5").chars().collect();
    assert!(!can_be_math(&chars, &(end - 1..end)));
    assert_no_math_offered(editor, end - 1, end);
}

#[test]
fn a_bracket_that_only_closes_is_no_step_to_undo() {
    let mut editor = typed("y^2 = sqrt(x");
    let before = editor.text();
    editor.type_char(')');
    assert_eq!(editor.text(), before);
    editor.undo();
    assert_ne!(editor.text(), before);
    editor.redo();
    assert_plain(&between_dollars(editor), "$y^2 = sqrt(x)$");
}

#[test]
fn code_around_a_typed_formula_holds_the_letters_that_were_typed() {
    let mut editor = typed("x^{n+1}`");
    editor.go(Go::Start, false);
    editor.type_char('`');
    assert_plain(&editor, "`x^{n+1}`");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_text_between_dollars_is_kept(
        inner in "([xyn12 +=/(){}^_|,é*'!-]|\\^\\{|sqrt\\(|\\\\frac|\\\\alpha|pi|->|and ){1,14}[x2)}]",
    ) {
        for keys in [format!("so ${inner}$ ok"), format!("$$ {inner} $$")] {
            let editor = typed(&keys);
            prop_assert_eq!(formulas(&editor), 0);
            prop_assert_eq!(editor.text(), keys);
        }
    }

    #[test]
    fn any_loaded_text_with_line_breaks_in_formulas_is_kept(
        parts in proptest::collection::vec(
            prop::sample::select(vec![
                "$", "$$", "\\(x +\ny\\)", "\\(+\n\\)", "\\(x^2\\)", "\n", " ", "a", "5", "`",
            ]),
            2..=9,
        ),
        keys in prop::sample::select(vec![" ", "a", "z b"]),
    ) {
        assert_keys_go_behind(&format!("{}\n\nend", parts.concat()), keys);
    }

    #[test]
    fn dollars_around_any_line_change_none_of_its_letters_and_digits(
        keys in "([xy12 +=^_{}$]|\\^\\{|[←→⇧⌫↶]){1,24}",
    ) {
        let mut editor = Editor::typed("");
        for key in keys.chars() {
            match key {
                '←' => editor.go(Go::Left, false),
                '→' => editor.go(Go::Right, false),
                '⇧' => editor.go(Go::Left, true),
                '⌫' => editor.backspace(),
                '↶' => drop(editor.undo()),
                key => editor.type_char(key),
            }
        }
        let signs = |editor: &Editor| {
            let text = editor.text();
            let mut signs: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
            signs.sort_unstable();
            signs
        };
        let before = signs(&editor);
        prop_assert_eq!(signs(&between_dollars(editor)), before);
    }

    #[test]
    fn a_price_before_any_text_changes_nothing(
        text in "([xyn12 +=/(){}^_]|sqrt\\(|and ){1,14}",
    ) {
        let without = typed(&format!("it costs 5 and {text}")).text();
        let with = typed(&format!("it costs $5 and {text}")).text();
        prop_assert_eq!(with, without.replacen("costs 5", "costs $5", 1));
    }
}
