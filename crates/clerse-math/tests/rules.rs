use clerse_math::edit::{Editor, Go};
use clerse_math::node::DEEPEST;

fn typed(keys: &str) -> Editor {
    let mut editor = Editor::default();
    press(&mut editor, keys);
    editor
}

fn press(editor: &mut Editor, keys: &str) {
    for key in keys.chars() {
        match key {
            '⌫' => editor.backspace(),
            '→' => editor.go(Go::Right, false),
            '←' => editor.go(Go::Left, false),
            '⇧' => editor.go(Go::Left, true),
            '⏼' => editor.toggle(),
            '↶' => drop(editor.undo()),
            '↷' => drop(editor.redo()),
            key => editor.type_char(key),
        }
    }
}

fn check(cases: &[(&str, &str)]) {
    let wrong: Vec<String> = (cases.iter())
        .map(|(keys, want)| (keys, want, typed(keys).text()))
        .filter(|(_, want, got)| *want != got)
        .map(|(keys, want, got)| format!("{keys}\n  want {want}\n  got  {got}"))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_first_examples() {
    check(&[
        ("x^2 costs $5", "\\(x^2\\) costs $5"),
        ("x^2 + 1/2", "\\(x^2 + \\frac{1}{2}\\)"),
        (
            "so y = 2x^2 + pi is the area",
            "so \\(y = 2x^2 + \\pi\\) is the area",
        ),
        ("(pi)", "\\(\\pi\\)"),
        ("(1/2)", "\\(\\frac{1}{2}\\)"),
        ("3(1/2)", "\\(3\\left(\\frac{1}{2}\\right)\\)"),
        ("y^2 = 2(x+1)", "\\(y^2 = 2(x+1)\\)"),
        ("x_1", "\\(x_1\\)"),
        ("user_id", "user_id"),
    ]);
}

#[test]
fn a_clear_sign_starts_a_formula() {
    check(&[
        ("x^2", "\\(x^2\\)"),
        ("E = mc^2", "\\(E = mc^2\\)"),
        ("sqrt(x)", "\\(\\sqrt{x}\\)"),
        ("so sqrt(x + 1) is", "so \\(\\sqrt{x + 1}\\) is"),
        ("y = 2sqrt(3) + 1", "\\(y = 2\\sqrt{3} + 1\\)"),
        ("the x_i are", "the \\(x_i\\) are"),
        ("x_1^2", "\\(x_1^2\\)"),
        ("x_12", "\\(x_{12}\\)"),
        ("y = 1/x^2", "\\(y = \\frac{1}{x^2}\\)"),
        ("pi^2", "\\(\\pi^2\\)"),
        ("-x^2", "\\(-x^2\\)"),
        ("(x^2 + 1)^2", "\\((x^2 + 1)^2\\)"),
        ("(x^2 + 1)/2", "\\(\\frac{x^2 + 1}{2}\\)"),
        ("f(x) = x^2", "\\(f(x) = x^2\\)"),
        ("x^10 and", "\\(x^{10}\\) and"),
        ("x^0.5 and", "\\(x^{0.5}\\) and"),
    ]);
}

#[test]
fn it_grows_until_a_normal_word() {
    check(&[
        ("if x^2 = 4 then", "if \\(x^2 = 4\\) then"),
        ("a x^2", "a \\(x^2\\)"),
        ("x^2 + y^3", "\\(x^2 + y^3\\)"),
        ("x^2 and y^3", "\\(x^2\\) and \\(y^3\\)"),
        ("x^2 + plus", "\\(x^2\\) + plus"),
        ("x^2 - nice", "\\(x^2\\) - nice"),
        ("the area x^2.", "the area \\(x^2\\)."),
        ("x^2, y_1", "\\(x^2\\), \\(y_1\\)"),
        ("x^2+1", "\\(x^2+1\\)"),
        ("x^2 in R", "\\(x^2 \\in R\\)"),
        ("x^2 in the box", "\\(x^2\\) in the box"),
        ("x^2 + (y + 1)", "\\(x^2 + (y + 1)\\)"),
        ("(the area x^2) is", "(the area \\(x^2\\)) is"),
        ("x^2 (see below)", "\\(x^2\\) (see below)"),
        ("- x^2", "- \\(x^2\\)"),
        ("x^2 sin(x)", "\\(x^2 \\sin(x)\\)"),
    ]);
}

#[test]
fn names_and_signs_change_inside_a_formula_only() {
    check(&[
        ("x^2 * 3", "\\(x^2 \\cdot 3\\)"),
        ("x^2 != 3", "\\(x^2 \\neq 3\\)"),
        ("x^2!=3", "\\(x^2\\neq3\\)"),
        ("x^2 <= 3", "\\(x^2 \\leq 3\\)"),
        ("x^2 >= 3", "\\(x^2 \\geq 3\\)"),
        ("x^2 ~= 3", "\\(x^2 \\approx 3\\)"),
        ("x^2 +- 3", "\\(x^2 \\pm 3\\)"),
        ("x^2 -> inf", "\\(x^2 \\to \\infty\\)"),
        ("x^2 + theta", "\\(x^2 + \\theta\\)"),
        ("e^(2pir)", "\\(e^{2\\pi r}\\)"),
        ("y = cos(x)^2", "\\(y = \\cos(x)^2\\)"),
        ("pi in sum lim int", "pi in sum lim int"),
        ("a * b and 3 / 4", "a * b and 3 / 4"),
        ("a -> b", "a -> b"),
        ("i != j", "i != j"),
    ]);
}

#[test]
fn every_name_becomes_its_sign() {
    for name in [
        "pi", "theta", "alpha", "beta", "lambda", "sigma", "delta", "mu", "epsilon", "omega",
        "sin", "cos", "tan", "log", "ln", "exp", "min", "max",
    ] {
        let want = format!("\\(x^2 + \\{name}\\)");
        assert_eq!(typed(&format!("x^2 + {name}")).text(), want);
        assert_eq!(
            typed(&format!("x^({name}")).text(),
            format!("\\(x^{{(\\{name}}}\\)")
        );
    }
}

#[test]
fn brackets_mark_math_when_all_of_it_is() {
    check(&[
        ("(x+1)", "\\(x+1\\)"),
        ("(a = b)", "\\(a = b\\)"),
        ("(x in A)", "\\(x \\in A\\)"),
        ("(3 * 4)", "\\(3 \\cdot 4\\)"),
        ("(+-5)", "\\(\\pm5\\)"),
        ("half (1/2) of", "half \\(\\frac{1}{2}\\) of"),
        ("(see below)", "(see below)"),
        ("(a)", "(a)"),
        ("(2024)", "(2024)"),
        ("(-1)", "(-1)"),
        ("(a, b)", "(a, b)"),
        ("(in)", "(in)"),
        ("(max 5)", "(max 5)"),
        ("(C++)", "(C++)"),
        ("(100%)", "(100%)"),
        ("(1 of 2)", "(1 of 2)"),
        ("foo(1/2)", "foo(1/2)"),
        ("(sum_(i=1)^n i)", "(\\(\\sum_{i=1}^n i\\))"),
    ]);
}

#[test]
fn brackets_come_back_when_the_meaning_needs_them() {
    check(&[
        ("(x+1)^2", "\\((x+1)^2\\)"),
        ("(x+1)/2", "\\(\\frac{x+1}{2}\\)"),
        ("(x+1) * 2", "\\((x+1) \\cdot 2\\)"),
        ("(x+1) is", "\\(x+1\\) is"),
        ("(1/2)^2", "\\(\\left(\\frac{1}{2}\\right)^2\\)"),
        ("(1/2) + x", "\\(\\frac{1}{2} + x\\)"),
        ("y = (x+1)", "\\(y = (x+1)\\)"),
        ("(pi) + 1", "\\(\\pi + 1\\)"),
        ("2x(a+b)", "\\(2x(a+b)\\)"),
    ]);
}

#[test]
fn when_unsure_it_stays_text() {
    let same = [
        "(12/25)",
        "24/7",
        "(24/7)",
        "and/or",
        "(and/or)",
        "(n/a)",
        "(km/h)",
        "(I/O)",
        "(9/10)",
        "(2024/25)",
        "(1-2)",
        "(a-z)",
        "(2024-12-25)",
        "(x1 + x2)",
        "src/main.rs",
        "/home/a_b/x^2",
        "~/x_1/y",
        "HEAD^",
        "HEAD^2",
        "foo^2",
        "my_var_1",
        "a.b_1",
        "np.sqrt(2)",
        "[^1]",
        "C# and #5",
        "`x^2`",
        "`(1/2)` and `sqrt(x)`",
        "```\nx^2 + (1/2)\n```",
        "$5 and $x and $$",
        "2 * 3 = 6",
        "**bold** _it_ *x*",
        "https://a.b/c_d?e=f",
        "t_1_start",
        "p_2_name",
        "a_1()",
        "c_12_chats() {",
    ];
    check(&same.map(|text| (text, text)));
    check(&[
        ("x_1", "\\(x_1\\)"),
        ("x_12", "\\(x_{12}\\)"),
        ("x_1^2", "\\(x_1^2\\)"),
    ]);
}

#[test]
fn a_dotted_line_marks_what_was_unsure() {
    let unsure = |keys: &str| {
        let editor = typed(keys);
        let text = |range: std::ops::Range<usize>| editor.doc().text_of(range);
        editor.unsure().into_iter().map(text).collect::<Vec<_>>()
    };
    assert_eq!(unsure("on (12/25) or (24/7)"), ["(12/25)", "(24/7)"]);
    assert_eq!(unsure("(see below) (a) (2024) (1/2) `(12/25)`"), [""; 0]);
    assert!(Editor::load("(12/25)").unsure().is_empty());
    let mut editor = typed("on (12/25) we");
    let range = editor.unsure()[0].clone();
    editor.toggle_at(range);
    assert_eq!(editor.text(), "on \\(\\frac{12}{25}\\) we");
    assert!(editor.unsure().is_empty());
}

#[test]
fn a_dollar_is_never_math() {
    check(&[
        ("$x$", "$x$"),
        ("$x^2$", "$\\(x^2\\)$"),
        ("costs $5 + x^2", "costs $5 + \\(x^2\\)"),
        ("$$ x^2 $$", "$$ \\(x^2\\) $$"),
        ("x^$ a", "x^$ a"),
    ]);
}

#[test]
fn powers_and_fractions_are_left_by_arrow_or_space() {
    check(&[
        ("x^2→y", "\\(x^2y\\)"),
        ("x^2 y", "\\(x^2\\) y"),
        ("y^2 = 1/2→ + 3", "\\(y^2 = \\frac{1}{2} + 3\\)"),
        ("y^2 = 1/x^2 + 3", "\\(y^2 = \\frac{1}{x^2} + 3\\)"),
        ("y^2 = 1/(x + 1) + 3", "\\(y^2 = \\frac{1}{x + 1} + 3\\)"),
        ("y^2 = 1/x+1", "\\(y^2 = \\frac{1}{x+1}\\)"),
        ("x^(n+1) = 0", "\\(x^{n+1} = 0\\)"),
        ("y^2 = 2x/3", "\\(y^2 = \\frac{2x}{3}\\)"),
        ("y^2 = a + b/c", "\\(y^2 = a + \\frac{b}{c}\\)"),
    ]);
}

#[test]
fn big_signs_take_limits() {
    check(&[
        ("sum_(i=1)^n i^2", "\\(\\sum_{i=1}^n i^2\\)"),
        ("int_0^1 x^2 dx", "\\(\\int_0^1 x^2 dx\\)"),
        (
            "lim_(x->0) sin(x)/x",
            "\\(\\lim_{x\\to0} \\frac{\\sin(x)}{x}\\)",
        ),
        ("y^2 = sum_i=1^n i", "\\(y^2 = \\sum_{i=1}^n i\\)"),
    ]);
}

#[test]
fn backspace_right_after_a_change_gives_the_text_back() {
    check(&[
        ("x^⌫", "x^"),
        ("x^⌫2 + 1", "x^2 + 1"),
        ("(1/2)⌫", "(1/2)"),
        ("(1/2)⌫ is", "(1/2) is"),
        ("(pi)⌫", "(pi)"),
        ("x_1⌫", "x_1"),
        ("x_1⌫ + 2", "x_1 + 2"),
        ("sqrt(⌫x)", "sqrt(x)"),
        ("x^2 + pi⌫", "\\(x^2 + pi\\)"),
        ("x^(pi⌫", "\\(x^{(pi}\\)"),
        ("x^(n+1)⌫", "\\(x^{(n+1)}\\)"),
        ("x^2 in R⌫", "\\(x^2\\) in R"),
        ("x^2⌫", "\\(x^{}\\)"),
        ("x^2⌫⌫", "x"),
        ("x^2⌫⌫⌫", ""),
    ]);
}

#[test]
fn backspace_takes_a_fraction_apart_first() {
    check(&[
        ("x^2 + 1/2→⌫", "\\(x^2 + 1/2\\)"),
        ("x^2 + 1/2→⌫⌫", "\\(x^2 + 1/\\)"),
        ("x^2 + 1/2→⌫⌫⌫", "\\(x^2 + 1\\)"),
        ("(1/2) ⌫⌫", "\\(1/2\\)"),
        ("(1/2) ⌫⌫⌫⌫", "1"),
        ("y^2 = 1/(x+1)⌫⌫", "\\(y^2 = \\frac{1}{(x+1}\\)"),
        ("y^2 = 1/(x+1) ⌫⌫", "\\(y^2 = 1/(x+1)\\)"),
        ("y^2 = 1/⌫", "\\(y^2 = 1/\\)"),
        ("sqrt(x)⌫", "\\(\\sqrt{}\\)"),
        ("y^2 = 2(x)⌫", "\\(y^2 = 2(x\\)"),
    ]);
}

#[test]
fn the_toggle_switches_a_phrase_and_the_choice_stays() {
    check(&[
        ("(12/25)⏼", "\\(\\frac{12}{25}\\)"),
        ("(12/25)⏼ is", "\\(\\frac{12}{25}\\) is"),
        ("(12/25) ⏼", "\\(\\frac{12}{25}\\) "),
        ("so y = 3⏼", "so \\(y = 3\\)"),
        ("so y = 3⏼ + pi", "so \\(y = 3 + \\pi\\)"),
        ("x^2⏼", "x^2"),
        ("x^2⏼ + 1", "x^2 + 1"),
        ("x^2⏼ + y^2", "x^2 + \\(y^2\\)"),
        ("so x^2 + 1/2⏼ is", "so x^2 + 1/2 is"),
        ("x^2 + 1/2⏼⏼", "\\(x^2 + \\frac{1}{2}\\)"),
        ("x^2 = 2(x+1)⏼⏼", "\\(x^2 = 2(x+1)\\)"),
        ("a = b⇧⇧⇧⇧⇧⏼", "\\(a = b\\)"),
        ("word⏼⏼", "word"),
        ("⏼", ""),
        ("`a b⏼`", "`a b`"),
    ]);
}

#[test]
fn loading_goes_by_the_marks_alone() {
    let same = [
        "so y = 2x^2 and (1/2) and x_1",
        "\\(pi\\) and \\(p i\\)",
        "\\(x^2\\) + y and \\(a\\)\\(b\\)",
        "`\\(x^2\\)` is code",
        "open \\(x^2",
        "\\( x \\)",
        "\\(\\) empty",
        "\\(\\overline{x} + \\begin{pmatrix} a \\\\ b \\end{pmatrix}\\)",
        "\\(\\unknown[3]{a}{b} c\\)",
        "\\(} \\frac{\\)",
        "\\\\(x^2\\)",
        "$\\(x\\)$",
    ];
    for text in same {
        assert_eq!(Editor::load(text).text(), text);
    }
}

#[test]
fn typing_beside_loaded_text_leaves_it_alone() {
    let mut editor = Editor::load("(1/2) \\(x^2\\) + y and");
    press(&mut editor, " so z^2");
    assert_eq!(editor.text(), "(1/2) \\(x^2\\) + y and so \\(z^2\\)");
    let mut editor = Editor::load("the x");
    press(&mut editor, "^2");
    assert_eq!(editor.text(), "the \\(x^2\\)");
}

#[test]
fn copy_gives_the_marks_and_paste_gives_the_formula() {
    let mut editor = typed("so x^2 + 1/2 is");
    editor.select_all();
    let copied = editor.copy().unwrap();
    assert_eq!(copied, "so \\(x^2 + \\frac{1}{2}\\) is");
    let mut other = typed("now: ");
    other.paste(&copied);
    assert_eq!(other.text(), format!("now: {copied}"));
    other.undo();
    assert_eq!(other.text(), "now: ");
    let mut inside = typed("x^(");
    inside.paste("\\(\\frac{1}{2}\\)");
    assert_eq!(inside.text(), "\\(x^{(\\frac{1}{2}}\\)");
}

#[test]
fn cut_takes_a_part_of_a_formula() {
    let mut editor = typed("y^2 = 1/(x + 1)");
    press(&mut editor, "←⇧⇧");
    let cut = editor.copy().unwrap();
    editor.backspace();
    assert_eq!(
        (cut.as_str(), editor.text().as_str()),
        ("\\( + 1\\)", "\\(y^2 = \\frac{1}{x}\\)")
    );
}

#[test]
fn undo_and_redo_walk_the_same_steps() {
    check(&[
        ("x^2↶", "\\(x^{}\\)"),
        ("x^2↶↶", "x"),
        ("x^2↶↶↷↷", "\\(x^2\\)"),
        ("hello↶", ""),
        ("hello world↶", "hello "),
        ("(1/2)↶", "(1/2"),
    ]);
}

#[test]
fn a_new_line_leaves_the_formula() {
    check(&[
        ("x^2\nis", "\\(x^2\\)\nis"),
        ("y = 1/x^2\n", "\\(y = \\frac{1}{x^2}\\)\n"),
    ]);
}

#[test]
fn a_backtick_turns_a_formula_into_code() {
    check(&[("`a` x^2", "`a` \\(x^2\\)"), ("x^2 ←←←←←`→→→→`", "`x^2` ")]);
}

#[test]
fn marks_typed_by_hand_become_the_formula_they_would_load_as() {
    check(&[
        ("so \\(x^2\\) is", "so \\(x^2\\) is"),
        ("`\\(a\\)`", "`\\(a\\)`"),
    ]);
    assert!(typed("\\(a\\)").doc().cells[0].math.is_some());
}

#[test]
fn a_selection_never_cuts_a_power_off_its_base() {
    let copied = |text: &str, keys: &str| {
        let mut editor = Editor::load(text);
        editor.go(Go::End, false);
        press(&mut editor, keys);
        editor.copy().expect("something is selected")
    };
    assert_eq!(copied("\\(x^2\\)", "⇧"), "\\(x^2\\)");
    assert_eq!(copied("\\(2x^2 + 1\\)", "←←←⇧⇧"), "\\(x^2\\)");
    assert_eq!(
        copied("\\(\\sum_{i=1}^n i\\)", "⇧⇧⇧"),
        "\\(\\sum_{i=1}^n i\\)"
    );
    assert_eq!(copied("\\(\\frac{1}{x^2}\\)", "←⇧"), "\\(x^2\\)");
}

#[test]
fn a_pasted_formula_joins_the_one_it_continues() {
    let pasted = |before: &str, keys: &str| {
        let mut editor = typed(before);
        press(&mut editor, keys);
        editor.paste("\\(\\frac{1}{2}\\)");
        editor.text()
    };
    assert_eq!(pasted("y^2 = ", ""), "\\(y^2 = \\frac{1}{2}\\)");
    assert_eq!(pasted("y^2 + 3", "←"), "\\(y^2 +\\frac{1}{2} 3\\)");
    assert_eq!(pasted("y^2 ", ""), "\\(y^2\\) \\(\\frac{1}{2}\\)");
    assert_eq!(pasted("so ", ""), "so \\(\\frac{1}{2}\\)");
}

#[test]
fn powers_as_deep_as_they_may_be_go_back_to_their_keys() {
    let mut editor = typed(&format!("x{}", "^".repeat(DEEPEST)));
    press(&mut editor, "⏼");
    let brackets = ["^(".repeat(DEEPEST), ")".repeat(DEEPEST)];
    assert_eq!(editor.text(), format!("x{}", brackets.concat()));
}

#[test]
fn names_in_code_stay_text() {
    for name in [
        "a_stop_behind_a_send",
        "a_crop",
        "F_SET",
        "s_C33",
        "a_b_c",
        "x_total = 3",
        "fn a_note_card()",
        "the a_token here",
    ] {
        assert_eq!(typed(name).text(), name);
    }
    check(&[
        ("x_ij", "\\(x_{ij}\\)"),
        ("x_max", "\\(x_{\\max}\\)"),
        ("x_2024", "\\(x_{2024}\\)"),
        ("x_in", "\\(x_{in}\\)"),
        ("E_k + 1", "\\(E_k + 1\\)"),
        ("y^2 = x_total", "\\(y^2 = x_{total}\\)"),
        ("E_kin⏼", "\\(E_{kin}\\)"),
    ]);
}

#[test]
fn dates_versions_and_labels_stay_text() {
    for text in ["(2.1.355, 2026-12-22)", "(v1, 1.2.3)", "(D-4)", "(C-10)"] {
        assert_eq!(typed(text).text(), text);
    }
    assert!(!typed("(D-4)").unsure().is_empty());
    assert_eq!(typed("(n-1)").text(), "\\(n-1\\)");
    assert_eq!(typed("(A - 1)").text(), "\\(A - 1\\)");
    assert!(typed("(2026-12-22)").unsure().is_empty());
    assert!(!typed("(12/25)").unsure().is_empty());
}

#[test]
fn rare_ways_in_still_load_as_they_were_saved() {
    let mut pasted = typed("x^2[");
    pasted.paste("`\\(x\\)` and \\(\\left(\\frac{a}{b}\\right)^2\\)");
    press(&mut pasted, "]");
    let mut toggled = typed("\\sqrt(xx");
    toggled.select_all();
    press(&mut toggled, "⏼");
    let open_tick = typed("`\\(x~\\)(");
    for editor in [pasted, toggled, open_tick] {
        let saved = editor.text();
        assert_eq!(Editor::load(&saved).text(), saved);
    }
}
