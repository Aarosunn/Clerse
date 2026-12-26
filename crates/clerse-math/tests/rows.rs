mod look;

use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use clerse_math::flow::{Look, Sizes};
use clerse_math::math::Ruler;
use clerse_math::node::Slot;
use look::{Even, LOOK, page, page_of};

const SIX: &str = "one two three four five six";

struct Gpui;

impl Ruler for Gpui {
    fn text(&self, text: &str) -> Vec<f32> {
        Even.text(text)
    }
    fn breaks(&self, before: char, next: char) -> bool {
        before == ' ' || !next.is_ascii_alphanumeric()
    }
    fn code(&self, text: &str, size: f32) -> f32 {
        Even.code(text, size)
    }
    fn other(&self, c: char, size: f32) -> f32 {
        Even.other(c, size)
    }
}

fn wide(width: f32) -> Look {
    Look { width, ..LOOK }
}

#[test]
fn down_goes_from_row_to_row() {
    let editor = Editor::load(SIX);
    let page = page(editor.doc(), &wide(100.));
    let stops = editor.stops();
    let mut stand = page.stand(&Cursor::top(0), None).unwrap();
    let mut seen = vec![stand.line];
    while let Some(next) = page.above_or_below(editor.doc(), &stops, &stand, 1, 0.) {
        stand = next;
        seen.push(stand.line);
    }
    assert_eq!(seen, [0, 1, 2]);
    let up = page.above_or_below(editor.doc(), &stops, &stand, -1, 0.);
    assert_eq!(up.unwrap().line, 1);
}

#[test]
fn a_click_stays_in_the_row_it_was_in() {
    let editor = Editor::load(SIX);
    let page = page(editor.doc(), &wide(100.));
    let stops = editor.stops();
    for (line, row) in page.lines.iter().enumerate() {
        for x in [0., 95.] {
            let hit = page.hit(&stops, x, row.top + 5.).unwrap();
            assert_eq!(hit.line, line);
            assert_eq!(page.stand(&hit.cursor, Some(hit.line)), Some(hit));
        }
    }
    let (line, spot) = page.spot(&Cursor::top(8)).unwrap();
    assert_eq!((*line, spot.x), (1, 0.));
}

#[test]
fn the_place_between_a_letter_and_its_power_is_between_them() {
    for text in [
        "\\(x^{12345}\\)",
        "\\(x_1^{23}\\)",
        "\\(\\sum_{i=12345}^n x\\)",
    ] {
        let editor = Editor::load(text);
        let page = page(editor.doc(), &wide(700.));
        let x = |at: usize| page.spot(&Cursor::top(at)).unwrap().1.x;
        assert!(x(0) < x(1) && x(1) < x(2), "{text}");
    }
    let editor = Editor::load("\\(x^{12345}\\)");
    let page = page(editor.doc(), &wide(700.));
    let x = |c: &Cursor| page.spot(c).unwrap().1.x;
    let in_power = Cursor::top(1).enter(1, Slot::Sup, 0);
    assert!((x(&in_power) - x(&Cursor::top(1))).abs() < 4.);
}

#[test]
fn a_selected_formula_is_marked_in_all_its_rows() {
    let mut editor = Editor::typed("");
    editor.type_text("(x + y + z)");
    editor.select_all();
    let page = page(editor.doc(), &wide(50.));
    assert!(page.lines.len() > 1);
    let areas = page.areas(&[], &(0..1));
    assert_eq!(areas.len(), page.lines.len());
    for (line, area) in areas.iter().enumerate() {
        let inside = |x: f32| area.x - 0.1 <= x && x < area.x + area.w;
        let mut inks = page.inks.iter().filter(|(l, _)| *l == line).peekable();
        assert!(inks.peek().is_some());
        assert!(inks.all(|(_, i)| inside(i.x)), "row {line}: {area:?}");
    }
}

#[test]
fn nothing_is_marked_in_a_row_that_only_touches_the_selection() {
    let editor = Editor::load(SIX);
    let page = page(editor.doc(), &wide(100.));
    let areas = |range| page.areas(&[], &range);
    assert_eq!((areas(0..8).len(), areas(0..9).len()), (1, 2));
    assert_eq!(areas(0..8)[0].w, 64.);
    assert_eq!((areas(0..9)[1].x, areas(0..9)[1].w), (0., 8.));
    assert!(areas(8..8).is_empty());
}

#[test]
fn no_row_is_empty_when_a_long_word_follows_a_bracket() {
    for text in ["(aaaaaaaaaaaaaaaaaaaaaaaaaaaa", "中aaaaaaaaaaaaaaaaaaaaaa"] {
        let editor = Editor::load(text);
        let page = page_of(editor.doc(), &wide(100.), &Gpui, &Sizes::default());
        for (line, _) in page.lines.iter().enumerate() {
            let here = page.words.iter().filter(|w| w.line == line);
            let letters: usize = here.map(|w| w.text.chars().count()).sum();
            assert!((1..=12).contains(&letters), "row {line} of {text}");
        }
    }
}

#[test]
fn a_formula_wider_than_the_box_is_made_smaller() {
    let sum = "x + ".repeat(30);
    for text in [
        format!("\\(\\frac{{{sum}1}}{{2}}\\)"),
        format!("a \\(\\sqrt{{{sum}1}}\\) b"),
    ] {
        let mut editor = Editor::load(&text);
        editor.go(Go::End, false);
        let page = page(editor.doc(), &wide(120.));
        for (_, ink) in &page.inks {
            assert!((0. ..=120.).contains(&ink.x), "{text} {ink:?}");
        }
        let inside = page.spots.iter().filter(|(_, s)| !s.cursor.path.is_empty());
        for (_, spot) in inside {
            assert!(spot.x <= 120.1, "{spot:?}");
        }
        assert!(page.lines.iter().all(|l| l.bottom - l.top < 60.));
    }
}

#[test]
fn a_tie_takes_the_room_of_a_space() {
    let end = |text: &str| {
        let editor = Editor::load(text);
        let page = page(editor.doc(), &wide(700.));
        page.spot(editor.cursor()).unwrap().1.x
    };
    let room = end("a \\(b~c\\)") - end("a \\(bc\\)");
    assert!((2. ..8.).contains(&room), "{room}");
}

#[test]
fn a_formula_cut_by_a_new_line_is_two_with_their_own_sizes() {
    let mut editor = Editor::typed("");
    editor.type_text("so y^2 = 1/2 + 3/4");
    let cut = editor.doc().cells.len() - 1;
    editor.place(Cursor::top(cut), false);
    editor.type_char('\n');
    editor.go(Go::End, false);
    let mut sizes = Sizes::default();
    sizes.follow(editor.doc(), Some(&Cursor::top(cut + 2)));
    let height = |sizes: &Sizes| {
        let page = page_of(editor.doc(), &LOOK, &Even, sizes);
        page.lines[0].bottom - page.lines[0].top
    };
    assert_eq!(height(&sizes), height(&Sizes::default()));
}
