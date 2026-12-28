use std::cell::RefCell;
use std::rc::Rc;

use clerse_math::font::MathFont;
use clerse_math::math::Ink;
use clerse_theme::components as ui;
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Size, TestAppContext, VisualTestContext, Window, point, px, size,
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

type Painted = Rc<RefCell<Option<(Bounds<Pixels>, Rc<ui::FormulaPage>)>>>;

struct TellsWhatItPaints {
    text: ui::FormulaText,
    painted: Painted,
}

impl Element for TellsWhatItPaints {
    type RequestLayoutState = <ui::FormulaText as Element>::RequestLayoutState;
    type PrepaintState = Rc<ui::FormulaPage>;

    fn id(&self) -> Option<ElementId> {
        self.text.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspected: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.text.request_layout(id, inspected, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspected: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let page = (self.text).prepaint(id, inspected, bounds, state, window, cx);
        *self.painted.borrow_mut() = Some((bounds, page.clone()));
        page
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

fn in_a_bubble(
    text: &str,
    chat: f32,
    cx: &mut VisualTestContext,
) -> (Bounds<Pixels>, Rc<ui::FormulaPage>) {
    let painted = Painted::default();
    let text = TellsWhatItPaints {
        text: ui::FormulaText::of("watched", text, ui::AgentLook::Claude)
            .unwrap()
            .tiny_ones_as_typed(),
        painted: painted.clone(),
    };
    cx.draw(point(px(0.), px(0.)), room(chat), |_, _| {
        let bubble = ui::bubble_fit(text, TYPE_BUBBLE, None, ui::AgentLook::Claude);
        gpui::div().w_full().flex().justify_end().child(bubble)
    });
    painted.take().unwrap()
}

#[gpui::test]
fn a_bubble_paints_the_page_it_was_measured_for(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    for scale in [1., 2.] {
        cx.simulate_scale(scale);
        for text in [
            "\\(x^3 + y = 9\\) ok",
            "\\(\\frac{a}{b} x\\) and words",
            "so \\(x^2\\) is fine",
        ] {
            let mut lines = vec![];
            for step in 0..1600 {
                let (bounds, page) = in_a_bubble(text, 80. + step as f32 / 8., cx);
                let off = bounds.size.height - page.height();
                assert!(off.abs() <= px(0.5), "{text} at {scale}, {step}: {off:?}");
                lines.push(page.page.lines.len());
            }
            assert_eq!(lines.last(), Some(&1), "{text}");
            assert!(lines[0] > 1, "{text}");
        }
    }
}

fn end_of_ink(page: &ui::FormulaPage, cx: &mut VisualTestContext) -> f32 {
    let font = MathFont::new().unwrap();
    let signs = page.page.inks.iter().map(|(_, placed)| {
        let w = match &placed.ink {
            Ink::Glyph { glyph, size, .. } => font.metrics(*glyph).advance * size,
            Ink::Rule { w, .. } | Ink::Empty { w, .. } | Ink::Code { w, .. } => *w,
            Ink::Other { size, .. } => *size,
        };
        placed.x + w
    });
    let words = page.page.words.iter().map(|words| {
        let text = words.text.trim_end().to_owned();
        let run = gpui::TextStyle {
            font_family: clerse_theme::fonts::UI_FAMILY.into(),
            ..Default::default()
        };
        let runs = [run.to_run(text.len())];
        let system = cx.update(|window, _| window.text_system().clone());
        let line = system.shape_line(text.into(), px(TYPE_BUBBLE), &runs, None);
        words.x + f32::from(line.width)
    });
    signs.chain(words).fold(0., f32::max)
}

const CODE_TO_SIGNS: f32 = 0.8;

fn least_letter(page: &ui::FormulaPage) -> f32 {
    let letters = (page.page.inks.iter()).filter_map(|(_, placed)| match placed.ink {
        Ink::Glyph { size, .. } | Ink::Other { size, .. } => Some(size),
        Ink::Code { size, .. } => Some(size / CODE_TO_SIGNS),
        Ink::Rule { .. } | Ink::Empty { .. } => None,
    });
    letters.fold(f32::MAX, f32::min)
}

#[gpui::test]
fn a_formula_wider_than_a_narrow_bubble_is_inside_it_and_can_be_read(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let words = "the speed of the car in metres";
    for text in [
        format!("\\(\\frac{{\\text{{{words}}}}}{{t}}\\)"),
        format!("\\(\\frac{{\\text{{{words}, {words}, {words}}}}}{{t}}\\)"),
        format!(
            "so \\(\\frac{{{}1}}{{2}}\\) and \\(y^2\\)",
            "x + ".repeat(90)
        ),
        format!("\\(\\operatorname{{{}}}\\)", "abcdefgh".repeat(20)),
        format!("\\(\\sqrt{{{}1}}\\)", "x^{2} + ".repeat(20)),
    ] {
        for chat in [200., 390., 700.] {
            let (bounds, page) = in_a_bubble(&text, chat, cx);
            let (end, letter) = (end_of_ink(&page, cx), least_letter(&page));
            let width = f32::from(bounds.size.width);
            assert!(width < chat * 0.9, "{text}: {width} of {chat}");
            assert!(end <= width + 1., "{text} at {chat}: {end} of {width}");
            assert!(letter >= 8., "{text} at {chat}: letters of {letter}");
        }
    }
}

#[gpui::test]
fn code_that_cannot_be_read_is_shown_whole(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let matrix = "\\begin{matrix} 1 & 2 \\end{matrix}";
    for (text, shown) in [
        ("so \\(a is", "so \\(a is".to_owned()),
        ("so \\(\\frac{1\\) is", "so \\(\\frac{1\\) is".to_owned()),
        ("`\\(x\\)` is", "`\\(x\\)` is".to_owned()),
        (&format!("so \\({matrix}\\) is"), format!("so  is{matrix}")),
    ] {
        let (_, page) = in_a_bubble(text, 900., cx);
        let words = page.page.words.iter().map(|w| w.text.as_str());
        let code = page.page.inks.iter().filter_map(|(_, p)| match &p.ink {
            Ink::Code { text, .. } => Some(text.as_str()),
            _ => None,
        });
        assert_eq!(String::from_iter(words.chain(code)), shown);
    }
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
        ui::FormulaText::of("formula", text, ui::AgentLook::Claude).unwrap()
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
            ui::words_with_formulas("sized", &blocks, letters, 0, ui::AgentLook::Claude).unwrap()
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

#[gpui::test]
fn a_short_message_has_the_room_of_the_one_line_it_is_drawn_in(cx: &mut TestAppContext) {
    let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
    for text in [
        "\\(x^3 + y = 9\\) ok",
        "\\(\\frac{a}{b} x\\) and words",
        "so \\(x^2\\) is fine",
        "\\(x^2 = 9\\)",
        "is \\(\\sqrt{y}\\) more than \\(z_1\\)",
        "\\(\\sum_{i=1}^n i\\) is it",
        "i \\(a\\) l",
    ] {
        for (scale, rem) in [(1., 16.), (2., 16.), (1., 11.3), (1.5, 23.7), (2., 3.2)] {
            let blocks = written(text).into();
            let alone = cx.add_empty_window();
            alone.update(|window, _| window.set_rem_size(px(rem)));
            alone.draw(point(px(0.), px(0.)), free, |_, _| {
                ui::words_with_formulas("alone", &blocks, TYPE_BUBBLE, 0, ui::AgentLook::Claude)
                    .unwrap()
            });
            let whole = found(alone, "formulas".into()).unwrap().size;
            let mut win = one_turn(WindowKind::Chat);
            let Body::Thread { items, .. } = &mut win.body else {
                panic!("window 1 is a chat");
            };
            items[0] = Item::user(written(text));
            let (_, _, cx) = draw_alone(win, cx);
            cx.simulate_scale(scale);
            cx.update(|window, _| window.set_rem_size(px(rem)));
            for width in 0..12 {
                let wide = (600. + width as f32 * 7.3) * rem / 16.;
                cx.simulate_resize(size(px(wide), px(900.)));
                cx.run_until_parked();
                let room = found(cx, "formulas".into()).unwrap().size;
                let off = [room.width - whole.width, room.height - whole.height];
                let is_same = off.iter().all(|by| by.abs() <= px(1.));
                assert!(is_same, "{text} at {scale}, {rem}: {room:?} {whole:?}");
            }
        }
    }
}

#[test]
fn only_a_message_with_formulas_is_drawn_by_the_engine() {
    let drawn =
        |blocks| ui::words_with_formulas("f", &blocks, 15., 0, ui::AgentLook::Claude).is_some();
    assert!(drawn(written("so \\(x^2\\)").into()));
    assert!(!drawn(written("so x^2 costs $5").into()));
    assert!(!drawn(written("").into()));
    assert!(!drawn(parse("# \\\\(x\\\\)\n\n- a", false).into()));
}

struct At(f32);

impl Render for At {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text =
            ui::FormulaText::of("formula", "no \\(x = 1\\) no", ui::AgentLook::Claude).unwrap();
        gpui::div().pt(px(self.0)).child(text)
    }
}

#[gpui::test]
fn words_and_signs_stand_on_one_line_wherever_it_is(cx: &mut TestAppContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(clerse_theme::fonts::register);
    let (page, cx) = cx.add_window_view(|_, _| At(0.));
    for scale in [1., 1.25, 1.5, 2.] {
        cx.simulate_scale(scale);
        for step in 0..32 {
            let top = 10. + step as f32 / 32.;
            page.update(cx, |page, cx| {
                page.0 = top;
                cx.notify();
            });
            cx.run_until_parked();
            let lines: Vec<_> = cx.glyphs().iter().map(|g| g.at.y).collect();
            assert_eq!(lines.len(), 7, "two words, three signs");
            let same = lines.iter().all(|y| *y == lines[0]);
            assert!(same, "at {top}, scale {scale}: {lines:?}");
        }
    }
}
