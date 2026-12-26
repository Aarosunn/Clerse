use std::rc::Rc;
use std::time::Instant;

use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use clerse_math::flow::{Look, Sizes, set};
use clerse_math::font::MathFont;
use clerse_math::math::{Ink, Placed, Ruler};
use clerse_math::node::Slot;
use clerse_math::page::Page;

struct Even;

impl Ruler for Even {
    fn text(&self, text: &str) -> Vec<f32> {
        (0..=text.chars().count()).map(|n| n as f32 * 8.).collect()
    }
    fn breaks(&self, before: char, _: char) -> bool {
        before == ' '
    }
    fn code(&self, text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.6
    }
    fn other(&self, _: char, size: f32) -> f32 {
        size
    }
}

const LOOK: Look = Look {
    width: 700.,
    line: 22.,
    text_up: 14.,
    text_down: 4.,
    text_size: 15.,
    math_size: 16.,
    least_size: 9.,
};

fn page(editor: &Editor, look: &Look) -> Page {
    set(
        editor.doc(),
        &MathFont::new().unwrap(),
        &Even,
        look,
        &Sizes::default(),
    )
}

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
fn a_power_is_smaller_and_higher() {
    let page = page(&Editor::load("so \\(x^2\\)"), &LOOK);
    let [x, two] = glyphs(&page)[..] else {
        panic!()
    };
    assert!(two.3 < 0.8 * x.3 && two.1 > x.1 && two.2 < x.2 - 4.);
}

#[test]
fn the_bar_is_at_the_height_of_a_minus() {
    let page = page(&Editor::load("\\(\\frac{a}{b} - 1\\)"), &LOOK);
    let (_, bar, w) = rules(&page)[0];
    let axis = MathFont::new()
        .unwrap()
        .constant(ttf_parser::math::Constants::axis_height)
        * 16.;
    assert!((bar + axis).abs() < 0.01 && w > 6.);
}

#[test]
fn a_line_grows_only_when_it_must() {
    let height = |text: &str| page(&Editor::load(text), &LOOK).height();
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
        let page = page(&Editor::load(text), &LOOK);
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
    let size = |text: &str| glyphs(&page(&Editor::load(text), &LOOK))[0].3;
    assert_eq!(size("\\(\\frac{1}{2}\\)"), 16.);
    assert!(size("a \\(\\frac{1}{2}\\)") < 12.);
    assert_eq!(size("a\n\\(\\frac{1}{2}\\) \nb"), 16.);
}

#[test]
fn brackets_grow_with_what_they_hold() {
    let brackets = |text: &str| glyphs(&page(&Editor::load(text), &LOOK));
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
    let words = page(&Editor::load("one two three four five six"), &look);
    assert_eq!(words.lines.len(), 3);
    let formula = page(
        &Editor::load("\\(x^2 + x^2 + x^2 + x^2 + x^2 = 0\\)"),
        &look,
    );
    assert!(formula.lines.len() >= 2);
    assert!(formula.inks.iter().all(|(_, i)| i.x < 100.));
    let word = page(
        &Editor::load("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        &look,
    );
    assert_eq!(word.lines.len(), 4);
}

#[test]
fn every_stop_has_a_place_and_a_click_there_finds_it() {
    let text = "so \\(\\frac{x^2 + 1}{\\sqrt{y}} = \\sum_{i=1}^n i\\) is\n\\(\\left(\\frac{a}{b}\\right)^2\\)\n\nend";
    let editor = Editor::load(text);
    let page = page(&editor, &LOOK);
    let stops = editor.stops();
    let mut missed = 0;
    for stop in &stops {
        let (_, spot) = page.spot(stop).unwrap();
        let found = page.hit(&stops, spot.x, spot.y - spot.size * 0.25).unwrap();
        let (_, there) = page.spot(&found).unwrap();
        assert!((there.x - spot.x).abs() < 0.1, "{stop:?} {found:?}");
        missed += usize::from(found != *stop);
    }
    assert!(missed <= stops.len() / 5, "{missed} of {}", stops.len());
}

#[test]
fn up_and_down_move_between_the_parts_of_a_fraction() {
    let mut editor = Editor::load("a\nso \\(\\frac{x}{y}\\)\nb");
    editor.go(Go::Start, false);
    let page = page(&editor, &LOOK);
    let stops = editor.stops();
    let num = Cursor::top(5).enter(5, Slot::Num, 1);
    let den = Cursor::top(5).enter(5, Slot::Den, 1);
    let go = |from: &Cursor, by| {
        page.above_or_below(editor.doc(), &stops, from, by, 0.)
            .unwrap()
    };
    assert_eq!(go(&num, 1), den);
    assert_eq!(go(&den, -1), num);
    assert!(go(&num, -1).top_index() < 2);
    assert_eq!(go(&den, 1).top_index(), 7);
}

fn long_message() -> Editor {
    let line = "The area y = 2x^2 + 1/2 pi of the shape is known, and so is sum_(i=1)^n i^2 for \
                every n we can think of, which is a rather long sentence about it. ";
    let mut editor = Editor::default();
    for _ in 0..10 {
        editor.type_text(line);
    }
    assert_eq!(editor.doc().runs().len(), 20);
    editor
}

#[test]
#[ignore = "a measurement, not a check: run with --release --nocapture"]
fn time_of_a_key() {
    let font: Rc<MathFont> = MathFont::new().unwrap();
    set(long_message().doc(), &font, &Even, &LOOK, &Sizes::default());
    let (mut keys, mut layouts, mut both) = (vec![], vec![], vec![]);
    for _ in 0..20 {
        let mut editor = long_message();
        for key in "so z = 3x^2 + 1/2 is it".chars() {
            let start = Instant::now();
            editor.type_char(key);
            std::hint::black_box(editor.text());
            let typed = start.elapsed();
            std::hint::black_box(set(editor.doc(), &font, &Even, &LOOK, &Sizes::default()));
            let all = start.elapsed();
            keys.push(typed);
            layouts.push(all - typed);
            both.push(all);
        }
    }
    for (name, mut times) in [("key", keys), ("layout", layouts), ("both", both)] {
        times.sort();
        let at = |q: f32| times[((times.len() - 1) as f32 * q) as usize].as_secs_f32() * 1000.;
        println!(
            "{name}: median {:.3} ms, 95% {:.3} ms, worst {:.3} ms",
            at(0.5),
            at(0.95),
            at(1.)
        );
    }
}
