use std::rc::Rc;

use clerse_theme::components as ui;
use gpui::{
    AvailableSpace, Bounds, Pixels, Size, TestAppContext, VisualTestContext, point, px, size,
};

use super::tests::{draw_alone, found, one_turn};
use super::*;
use crate::chat::pane::WindowKind;
use crate::markdown::{parse, written};

fn sent(text: &str, cx: &mut TestAppContext) -> (Bounds<Pixels>, Option<Bounds<Pixels>>) {
    let mut win = one_turn(WindowKind::Chat);
    let Body::Thread { items, .. } = &mut win.body else {
        panic!("window 1 is a chat");
    };
    items[0] = Item::user(written(text));
    let (_, _, cx) = draw_alone(win, cx);
    let row = found(cx, "msg-1-0".into()).expect("your message is drawn");
    (row, found(cx, "formulas".into()))
}

#[gpui::test]
fn a_sent_formula_takes_the_room_of_what_is_drawn(cx: &mut TestAppContext) {
    let (words, plain) = sent("so x2 is", cx);
    assert!(plain.is_none());
    let (row, formula) = sent("so \\(x^2\\) is", cx);
    let width = f32::from(formula.expect("the engine draws it").size.width);
    assert!((40. ..90.).contains(&width), "{width}");
    let grown = f32::from(row.size.height - words.size.height);
    assert!((0. ..6.).contains(&grown), "{row:?} {words:?}");
    let (row, _) = sent("\\(\\frac{\\frac{a}{b}}{\\frac{c}{d}}\\)", cx);
    assert!(row.size.height > words.size.height + px(6.), "{row:?}");
}

#[gpui::test]
fn a_long_message_with_a_formula_breaks_like_one_without(cx: &mut TestAppContext) {
    let line = "a message of many words that has to break into lines of the bubble ".repeat(4);
    let (words, _) = sent(&format!("{line}\n{line}\nend"), cx);
    let (row, formula) = sent(&format!("{line}\n{line}\n\\(x^2\\)"), cx);
    assert!(formula.is_some());
    assert!(words.size.height > px(100.), "{words:?}");
    let grown = f32::from(row.size.height - words.size.height);
    assert!((0. ..6.).contains(&grown), "{row:?} {words:?}");
}

#[gpui::test]
fn a_formula_wider_than_the_bubble_stays_inside(cx: &mut TestAppContext) {
    let sum = "x + ".repeat(90);
    let (row, formula) = sent(&format!("\\(\\frac{{{sum}1}}{{2}}\\)"), cx);
    let formula = formula.unwrap();
    assert!(formula.left() >= row.left() && formula.right() <= row.right());
    let page = drawn(
        &format!("\\(\\frac{{{sum}1}}{{2}}\\)"),
        room(300.),
        0.,
        cx.add_empty_window(),
    );
    assert!(page.width() <= px(300.1), "{:?}", page.width());
}

fn room(width: f32) -> Size<AvailableSpace> {
    size(
        AvailableSpace::Definite(px(width)),
        AvailableSpace::MaxContent,
    )
}

fn drawn(
    text: &str,
    room: Size<AvailableSpace>,
    left: f32,
    cx: &mut VisualTestContext,
) -> Rc<ui::FormulaPage> {
    let (_, page) = cx.draw(point(px(left), px(0.)), room, |_, _| {
        ui::FormulaText::of("formula", text).unwrap()
    });
    page
}

#[gpui::test]
fn a_frame_lays_nothing_out_that_was_laid_out_in_the_last_one(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let text = "a message of many words and \\(x^2\\) that breaks into lines";
    let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
    let (whole, broken) = (drawn(text, free, 0., cx), drawn(text, room(200.), 0., cx));
    assert_eq!(whole.page.lines.len(), 1);
    assert!(broken.page.lines.len() > 1);
    for _ in 0..2 {
        assert!(Rc::ptr_eq(&drawn(text, free, 0., cx), &whole));
        assert!(Rc::ptr_eq(&drawn(text, room(200.), 0., cx), &broken));
    }
    let narrower = drawn(text, room(100.), 0., cx);
    assert!(narrower.page.lines.len() > broken.page.lines.len());
}

#[gpui::test]
fn other_words_and_other_letters_are_laid_out_anew(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
    let long = drawn("so \\(x^2 = 4\\) is", free, 0., cx);
    let short = drawn("\\(y\\)", free, 0., cx);
    assert!(short.width() < long.width());
    let blocks = written("so \\(x^2 = 4\\) is").into();
    let mut width_at = |letters: f32| {
        cx.draw(point(px(0.), px(0.)), free, |_, _| {
            ui::words_with_formulas("sized", &blocks, letters, 0).unwrap()
        });
        f32::from(cx.debug_bounds("formulas").unwrap().size.width) - 3.
    };
    let (small, large) = (width_at(15.), width_at(30.));
    assert!((large - 2. * small).abs() < 2., "{small} {large}");
}

#[gpui::test]
fn the_last_word_stays_in_its_line_wherever_the_bubble_begins(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
    for text in [
        "so \\(x^2\\) is fine",
        "\\(x^2 = 9\\)",
        "\\(\\frac{a}{b}\\) it",
    ] {
        for tenths in 0..10 {
            let page = drawn(text, free, 100. + tenths as f32 / 10., cx);
            assert_eq!(page.page.lines.len(), 1, "{text} at {tenths}");
        }
    }
}

#[test]
fn only_a_message_with_formulas_is_drawn_by_the_engine() {
    let drawn = |blocks| ui::words_with_formulas("f", &blocks, 15., 0).is_some();
    assert!(drawn(written("so \\(x^2\\)").into()));
    assert!(!drawn(written("so x^2 costs $5").into()));
    assert!(!drawn(written("").into()));
    assert!(!drawn(parse("# \\\\(x\\\\)\n\n- a", false).into()));
}
