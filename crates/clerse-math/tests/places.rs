mod look;

use clerse_math::cursor::Cursor;
use clerse_math::doc::Doc;
use clerse_math::edit::{Editor, Go};
use clerse_math::flow::{Look, Sizes, set};
use clerse_math::font::MathFont;
use clerse_math::math::{Ink, Placed};
use clerse_math::node::Slot;
use clerse_math::page::Page;
use look::{Even, LOOK, page};

fn glyphs(page: &Page) -> Vec<(char, f32, f32, f32)> {
    let glyph = |(_, p): &(usize, Placed)| match p.ink {
        Ink::Glyph { letter, size, .. } => Some((letter.unwrap_or('?'), p.x, p.y, size)),
        _ => None,
    };
    page.inks.iter().filter_map(glyph).collect()
}

fn rules(page: &Page) -> Vec<(f32, f32, f32)> {
    let rule = |(_, p): &(usize, Placed)| match p.ink {
        Ink::Rule { w, h } => Some((p.x, p.y + h / 2., w)),
        _ => None,
    };
    page.inks.iter().filter_map(rule).collect()
}

#[test]
fn typed_math_signs_have_the_room_of_their_kind() {
    let place = |sign: char| {
        let page = page(&Doc::load(&format!("\\(a{sign}b\\)")), &LOOK);
        glyphs(&page)[1].1
    };
    assert!(place('<') > place('+'));
    for (signs, like) in [("≤≥≠", '<'), ("×÷−", '+')] {
        assert!(signs.chars().all(|sign| place(sign) == place(like)));
    }
}

#[test]
fn a_power_is_smaller_and_higher() {
    let page = page(&Doc::load("so \\(x^2\\)"), &LOOK);
    let [x, two] = glyphs(&page)[..] else {
        panic!()
    };
    assert!(two.3 < 0.8 * x.3 && two.1 > x.1 && two.2 < x.2 - 4.);
}

#[test]
fn the_bar_is_at_the_height_of_a_minus() {
    let page = page(&Doc::load("\\(\\frac{a}{b} - 1\\)"), &LOOK);
    let (_, bar, w) = rules(&page)[0];
    let axis = MathFont::new()
        .unwrap()
        .constant(ttf_parser::math::Constants::axis_height)
        * 16.;
    assert!((bar + axis).abs() < 0.01 && w > 6.);
}

#[test]
fn a_line_grows_only_when_it_must() {
    let height = |text: &str| page(&Doc::load(text), &LOOK).height();
    assert_eq!(height("plain"), 22.);
    assert_eq!(height("so \\(x^2 + y_1\\)"), 22.);
    let small = height("so \\(\\frac{1}{2}\\)");
    assert!(small < 1.5 * 22., "{small}");
    assert!(height("\\(\\frac{1}{2}\\)") > height("so \\(\\frac{1}{2}\\)"));
}

#[test]
fn a_line_grows_in_steps_and_text_stays_at_its_place_in_it() {
    for text in [
        "so \\(\\frac{1}{2}\\)",
        "\\(\\frac{\\frac{1}{2}}{3}\\)",
        "a \\(x^{x^{x^x}}\\)",
    ] {
        let page = page(&Doc::load(text), &LOOK);
        let line = page.lines[0];
        for part in [line.text_top - line.top, line.bottom - line.text_top - 22.] {
            assert!(part >= 0. && part % 2.75 == 0., "{text}: {line:?}");
        }
        assert_eq!(line.base - line.text_top, 16.);
    }
}

#[test]
fn a_formula_keeps_its_size_until_one_leaves_its_line() {
    let mut editor = Editor::typed("");
    let mut sizes = Sizes::default();
    let mut height_after = |keys: &str| {
        for key in keys.chars() {
            editor.type_char(key);
            sizes.follow(editor.doc(), Some(editor.cursor()));
        }
        let font = MathFont::new().unwrap();
        set(editor.doc(), &font, &Even, &LOOK, &sizes).lines[0].bottom
    };
    let alone = height_after("(1/2)");
    assert_eq!(height_after(" is a half"), alone);
    assert!(height_after("\n") < alone);
}

#[test]
fn a_formula_alone_on_its_line_is_full_size() {
    let size = |text: &str| glyphs(&page(&Doc::load(text), &LOOK))[0].3;
    assert_eq!(size("\\(\\frac{1}{2}\\)"), 16.);
    assert!(size("a \\(\\frac{1}{2}\\)") < 12.);
    assert_eq!(size("a\n\\(\\frac{1}{2}\\) \nb"), 16.);
}

#[test]
fn brackets_grow_with_what_they_hold() {
    let brackets = |text: &str| glyphs(&page(&Doc::load(text), &LOOK));
    assert_eq!(brackets("a \\((x)\\)")[0].0, '(');
    assert_eq!(brackets("\\((\\frac{a}{b})\\)")[0].0, '?');
    let tall = "\\(\\left(\\frac{\\frac{\\frac{a}{b}}{\\frac{a}{b}}}{\\frac{\\frac{a}{b}}{\\frac{a}{b}}}\\right)\\)";
    assert!(!brackets(tall).is_empty());
}

#[test]
fn long_text_and_long_formulas_break_into_lines() {
    let look = Look {
        width: 100.,
        ..LOOK
    };
    let words = page(&Doc::load("one two three four five six"), &look);
    assert_eq!(words.lines.len(), 3);
    let formula = page(&Doc::load("\\(x^2 + x^2 + x^2 + x^2 + x^2 = 0\\)"), &look);
    assert!(formula.lines.len() >= 2);
    assert!(formula.inks.iter().all(|(_, i)| i.x < 100.));
    let word = page(&Doc::load("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), &look);
    assert_eq!(word.lines.len(), 4);
}

#[test]
fn every_stop_has_a_place_and_a_click_there_finds_it() {
    let text = "so \\(\\frac{x^2 + 1}{\\sqrt{y}} = \\sum_{i=1}^n i\\) is\n\\(\\left(\\frac{a}{b}\\right)^2\\)\n\nend";
    let editor = Editor::load(text);
    let page = page(editor.doc(), &LOOK);
    let stops = editor.stops();
    for stop in &stops {
        let (_, spot) = page.spot(stop).unwrap();
        let found = page.hit(&stops, spot.x, spot.y - spot.size * 0.25).unwrap();
        let there = page.spot_at(&found).unwrap();
        assert!((there.x - spot.x).abs() < 0.1, "{stop:?} {found:?}");
        let is_same_place = there.y == spot.y && there.size == spot.size;
        assert!(found.cursor == *stop || is_same_place, "{stop:?} {found:?}");
    }
}

#[test]
fn a_click_behind_a_script_goes_on_behind_it() {
    for (keys, saved) in [
        ("x^2", "\\(x^2 + 1\\)"),
        ("x_1", "\\(x_1 + 1\\)"),
        ("x^2 + y^2", "\\(x^2 + y^2 + 1\\)"),
    ] {
        let mut editor = Editor::typed("");
        editor.type_text(keys);
        let written = editor.text();
        for right in [0., 1., 5., 300.] {
            let mut editor = Editor::load(&written);
            let page = page(editor.doc(), &LOOK);
            let stops = editor.stops();
            let (_, end) = page.spot(stops.last().unwrap()).unwrap();
            let hit = page.hit(&stops, end.x + right, end.y - 5.).unwrap();
            editor.place(hit.cursor, false);
            editor.type_text(" + 1");
            assert_eq!(editor.text(), saved, "{right}");
        }
        let page = page(editor.doc(), &LOOK);
        let x = |editor: &Editor| page.spot(editor.cursor()).unwrap().1.x;
        editor.go(Go::End, false);
        while editor.cursor() != &Cursor::top(0) {
            let before = x(&editor);
            editor.go(Go::Left, false);
            assert!(x(&editor) <= before + 0.1, "{keys}: {:?}", editor.cursor());
        }
    }
}

#[test]
fn up_and_down_move_between_the_parts_of_a_fraction() {
    let mut editor = Editor::load("a\nso \\(\\frac{x}{y}\\)\nb");
    editor.go(Go::Start, false);
    let page = page(editor.doc(), &LOOK);
    let stops = editor.stops();
    let num = Cursor::top(5).enter(5, Slot::Num, 1);
    let den = Cursor::top(5).enter(5, Slot::Den, 1);
    let go = |from: &Cursor, by| {
        let from = page.stand(from, None).unwrap();
        page.above_or_below(editor.doc(), &stops, &from, by, 0.)
            .unwrap()
            .cursor
    };
    assert_eq!(go(&num, 1), den);
    assert_eq!(go(&den, -1), num);
    assert!(go(&num, -1).top_index() < 2);
    assert_eq!(go(&den, 1).top_index(), 7);
}

#[test]
fn an_open_brace_is_drawn_like_the_brace_it_is_saved_as() {
    let mut editor = Editor::typed("");
    editor.type_text("x^{sqrt(1/2)");
    let saved = Doc::load(&editor.text());
    let (now, then) = (page(editor.doc(), &LOOK), page(&saved, &LOOK));
    assert_eq!(glyphs(&now), glyphs(&then));
}
