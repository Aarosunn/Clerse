use clerse_theme::components as ui;
use gpui::{
    Bounds, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, Styled as _,
    TestAppContext, VisualTestContext, point, px, size,
};

use crate::markdown::{parse, written};

fn bubble(text: &str, width: f32, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let blocks = written(text).into();
    cx.draw(point(px(0.), px(0.)), size(px(900.), px(600.)), |_, _| {
        let words = ui::words_with_formulas("formulas", &blocks, 15., clerse_theme::tokens::TEXT);
        let said = match words {
            Some(words) => words.into_any_element(),
            None => ui::markdown_shared(blocks, 15.)
                .line(clerse_theme::tokens::BUBBLE_LINE)
                .into_any_element(),
        };
        let bubble = ui::bubble_capped(said, 15., None, width);
        let named = bubble.debug_selector(|| "said".into());
        gpui::div().w(px(900.)).flex().child(named)
    });
    cx.debug_bounds("said").expect("the bubble is drawn")
}

#[gpui::test]
fn a_sent_formula_takes_the_room_of_what_is_drawn(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let words = bubble("so x2 is", 800., cx);
    let formula = bubble("so \\(x^2\\) is", 800., cx);
    let away = f32::from(formula.size.width - words.size.width).abs();
    assert!(away < 20., "{formula:?} {words:?}");
    let grown = f32::from(formula.size.height - words.size.height);
    assert!((0. ..6.).contains(&grown), "{formula:?} {words:?}");
}

#[gpui::test]
fn a_long_message_with_a_formula_breaks_like_one_without(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let line = "a message of many words that has to break into lines of the bubble ";
    let words = bubble(&format!("{line}\n{line}\nend"), 200., cx);
    let formula = bubble(&format!("{line}\n{line}\n\\(x^2\\)"), 200., cx);
    assert_eq!(formula.size.width, words.size.width);
    let grown = f32::from(formula.size.height - words.size.height);
    assert!((0. ..15.).contains(&grown), "{formula:?} {words:?}");
}

#[test]
fn only_a_message_with_formulas_is_drawn_by_the_engine() {
    let drawn = |blocks| ui::words_with_formulas("f", &blocks, 15., 0).is_some();
    assert!(drawn(written("so \\(x^2\\)").into()));
    assert!(!drawn(written("so x^2 costs $5").into()));
    assert!(!drawn(written("").into()));
    assert!(!drawn(parse("# \\\\(x\\\\)\n\n- a", false).into()));
}
