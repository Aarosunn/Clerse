mod common;
mod look;

use clerse_math::cursor::places;
use clerse_math::doc::Doc;
use clerse_math::edit::{Editor, Go};
use clerse_math::flow::Look;
use clerse_math::math::{Ink, Placed};
use common::{Key, TEXTS, keys, press};
use look::{LOOK, page};
use proptest::prelude::*;

fn sign_and_lengths(placed: &Placed) -> (Ink, Vec<f32>) {
    let mut sign = placed.ink.clone();
    let lengths = match &mut sign {
        Ink::Glyph { size, .. } | Ink::Other { size, .. } => vec![size],
        Ink::Rule { w, h } | Ink::Empty { w, h } => vec![w, h],
        Ink::Code {
            size, w, up, down, ..
        } => vec![size, w, up, down],
    };
    let mut lengths: Vec<f32> = lengths.into_iter().map(std::mem::take).collect();
    lengths.extend([placed.x, placed.y]);
    (sign, lengths)
}

fn is_same((l, a): &(usize, Placed), (m, b): &(usize, Placed)) -> bool {
    let ((sign, a), (other, b)) = (sign_and_lengths(a), sign_and_lengths(b));
    l == m && sign == other && a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 0.01)
}

#[test]
fn an_open_brace_is_drawn_as_it_is_read() {
    let mut editor = Editor::typed("");
    editor.type_text("x^{sum");
    let (now, then) = (
        page(editor.doc(), &LOOK),
        page(&Doc::load(&editor.text()), &LOOK),
    );
    assert!(now.inks.len() > 2 && now.inks.len() == then.inks.len());
    assert!(now.inks.iter().zip(&then.inks).all(|(a, b)| is_same(a, b)));
}

fn typed(keys: &[Key]) -> Editor {
    let mut editor = Editor::typed("");
    keys.iter().for_each(|key| press(&mut editor, key));
    editor
}

fn assert_drawn_as_read_back(editor: &Editor, width: f32) {
    let look = Look { width, ..LOOK };
    let saved = editor.text();
    let (now, then) = (page(editor.doc(), &look), page(&Doc::load(&saved), &look));
    assert_eq!(now.lines.len(), then.lines.len(), "{saved}");
    assert_eq!(now.inks.len(), then.inks.len(), "{saved}");
    for (a, b) in now.inks.iter().zip(&then.inks) {
        assert!(is_same(a, b), "{saved}\n{a:?}\n{b:?}");
    }
}

#[test]
fn a_pasted_formula_between_dollars_is_drawn_as_it_is_read_back() {
    let editor = typed(&[
        Key::Char('$'),
        Key::Paste(r"b\(\frac{1}{2}\)"),
        Key::Char('$'),
    ]);
    assert_eq!(editor.text(), r"$b\(\frac{1}{2}\)$");
    for width in [20., 60., 700.] {
        assert_drawn_as_read_back(&editor, width);
    }
}

#[test]
fn a_formula_with_a_line_break_is_drawn_as_it_is_read_back() {
    let editor = typed(&[Key::Char('$'), Key::Paste("\\(x +\ny\\)"), Key::Char('$')]);
    assert_eq!(editor.text(), "$\\(x +\ny\\)$");
    for width in [20., 60., 300.] {
        assert_drawn_as_read_back(&editor, width);
    }
}

#[test]
fn a_brace_that_ends_in_a_bracket_holds_no_empty_box() {
    for close in [')', ']'] {
        for behind in ["", "b"] {
            let keys = [
                Key::Word("x^{"),
                Key::Char(close),
                Key::Backspace,
                Key::Word(behind),
            ];
            let editor = typed(&keys);
            assert_eq!(editor.text(), format!("\\(x^{{\\{{{close}{behind}}}\\)"));
            let page = page(editor.doc(), &LOOK);
            let is_box = |(_, placed): &(usize, Placed)| matches!(placed.ink, Ink::Empty { .. });
            assert!(!page.inks.iter().any(is_box), "{}", editor.text());
            assert_drawn_as_read_back(&editor, LOOK.width);
        }
    }
}

#[test]
fn a_bracket_that_ends_a_brace_does_not_grow() {
    let keys = [
        Key::Word("x^{"),
        Key::Word("👩‍👩‍👧"),
        Key::Char(']'),
        Key::Backspace,
        Key::Char('b'),
    ];
    let editor = typed(&keys);
    assert_eq!(editor.text(), "\\(x^{\\{👩‍👩‍👧]b}\\)");
    assert_drawn_as_read_back(&editor, LOOK.width);
}

#[test]
fn a_sign_behind_the_power_of_a_brace_has_the_room_of_a_read_one() {
    let editor = typed(&[Key::Word("x^{^"), Key::Word(" sum")]);
    assert_eq!(editor.text(), "\\(x^{\\{^{} \\sum}\\)");
    assert_drawn_as_read_back(&editor, LOOK.width);
}

#[test]
fn a_power_stands_at_the_bracket_that_ends_a_brace() {
    let editor = typed(&[Key::Word("x^{1]"), Key::Backspace, Key::Char('^')]);
    assert_eq!(editor.text(), "\\(x^{\\{1]^{}}\\)");
    assert_drawn_as_read_back(&editor, LOOK.width);
}

#[test]
fn a_brace_with_a_bracket_on_a_narrow_page_is_drawn_as_it_is_read() {
    let mut keys = vec![Key::Word("phi"), Key::Char('x'), Key::Backspace];
    keys.extend(['^', '{', ')'].map(Key::Char));
    keys.push(Key::Backspace);
    keys.extend(['x'; 3].map(Key::Char));
    assert_drawn_as_read_back(&typed(&keys), 20.);
}

#[test]
fn a_brace_around_a_tall_part_is_drawn_as_it_is_read_back() {
    for (tall, saved) in [
        ("1/2", "\\frac{1}{2}"),
        ("sum", "\\sum"),
        ("int", "\\int"),
        ("sqrt(1/2)", "\\sqrt{\\frac{1}{2}}"),
    ] {
        for close in [')', ']'] {
            let keys = [
                Key::Word("x^{"),
                Key::Word(tall),
                Key::Char(close),
                Key::Backspace,
            ];
            let editor = typed(&keys);
            assert_eq!(editor.text(), format!("\\(x^{{\\{{{saved}{close}}}\\)"));
            assert_drawn_as_read_back(&editor, LOOK.width);
        }
    }
}

#[test]
fn a_bracket_opened_again_in_a_tall_brace_takes_the_end_of_the_brace() {
    let editor = typed(&[
        Key::Word("x^{(sum))"),
        Key::Backspace,
        Key::Go(Go::Left, false),
        Key::Backspace,
    ]);
    assert_eq!(editor.text(), "\\(x^{\\{\\left(\\sum\\right)}\\)");
    assert_drawn_as_read_back(&editor, LOOK.width);
}

#[test]
fn a_bracket_put_before_a_brace_takes_the_end_typed_behind_it() {
    for close in [')', ']'] {
        let mut editor = typed(&[
            Key::Word("x^{"),
            Key::Go(Go::Left, false),
            Key::Char('('),
            Key::Go(Go::Right, false),
            Key::Word("1/2"),
            Key::Char(close),
        ]);
        let bracket = format!("\\left(\\{{\\frac{{1}}{{2}}\\right{close}");
        assert_eq!(editor.text(), format!("\\(x^{{{bracket}}}\\)"));
        assert_drawn_as_read_back(&editor, LOOK.width);
        editor.type_char('b');
        assert_eq!(editor.text(), format!("\\(x^{{{bracket}b}}\\)"));
    }
    let mut low = typed(&[Key::Word("x^{"), Key::Go(Go::Left, false), Key::Char('(')]);
    low.go(Go::Right, false);
    low.type_text("a)b");
    assert_eq!(low.text(), "\\(x^{(\\{a)b}\\)");
    assert_drawn_as_read_back(&low, LOOK.width);
}

#[test]
fn a_shrunk_formula_is_drawn_as_it_is_read() {
    let mut keys = vec![Key::Word("x^2")];
    keys.extend(['/', '{', 'a', '(', '.', 'x'].map(Key::Char));
    keys.push(Key::Backspace);
    keys.extend(['{', 'b'].map(Key::Char));
    keys.push(Key::Go(Go::Left, false));
    assert_drawn_as_read_back(&typed(&keys), 20.);
}

#[test]
fn the_cursor_stands_in_a_brace_where_it_stands_in_the_letters_read_back() {
    for behind in ["", "a+f", "^2"] {
        let keys = [Key::Word("x^{a)"), Key::Backspace, Key::Word(behind)];
        let editor = typed(&keys);
        let xs = |editor: &Editor| -> Vec<f32> {
            let page = page(editor.doc(), &LOOK);
            let stops = editor.stops();
            stops.iter().map(|s| page.spot(s).unwrap().1.x).collect()
        };
        let (now, then) = (xs(&editor), xs(&Editor::load(&editor.text())));
        assert!(now.is_sorted() && now.len() > 5, "{now:?}");
        assert_eq!(now, then, "{}", editor.text());
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn outside_code_what_is_read_back_is_drawn_as_it_was(
        text in prop::sample::select(TEXTS.to_vec()),
        keys in keys(),
        width in 20_f32..500.,
    ) {
        let mut editor = Editor::load(text);
        keys.iter().for_each(|key| press(&mut editor, key));
        if !editor.text().contains('`') {
            assert_drawn_as_read_back(&editor, width);
        }
    }

    #[test]
    fn a_click_or_an_arrow_lands_at_a_place(
        text in prop::sample::select(TEXTS.to_vec()),
        keys in keys(),
        width in 30_f32..400.,
        clicks in prop::collection::vec((-20_f32..450., -20_f32..300.), 1..8),
    ) {
        let mut editor = Editor::load(text);
        keys.iter().for_each(|key| press(&mut editor, key));
        let page = page(editor.doc(), &Look { width, ..LOOK });
        let stops = editor.stops();
        prop_assert!(page.spot(editor.cursor()).is_some(), "{:?}", editor.cursor());
        for stop in &stops {
            prop_assert!(page.spot(stop).is_some(), "{stop:?} of {}", editor.text());
        }
        for (x, y) in clicks {
            let hit = page.hit(&stops, x, y).unwrap();
            let step = |by| page.above_or_below(editor.doc(), &stops, &hit, by, x);
            for to in [Some(hit.clone()), step(1), step(-1)].into_iter().flatten() {
                prop_assert!(places(editor.doc()).iter().any(|p| p.cursor == to.cursor), "{to:?}");
            }
        }
    }
}
