mod common;

use clerse_math::cursor::places;
use clerse_math::doc::Doc;
use clerse_math::edit::Editor;
use clerse_math::flow::{Look, Page, set};
use clerse_math::font::MathFont;
use clerse_math::math::{Placed, Ruler};
use common::{TEXTS, keys, press};
use proptest::prelude::*;

struct Even;

impl Ruler for Even {
    fn text(&self, text: &str) -> Vec<f32> {
        (0..=text.chars().count()).map(|n| n as f32 * 8.).collect()
    }
    fn code(&self, text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.6
    }
    fn other(&self, _: char, size: f32) -> f32 {
        size
    }
}

fn page(doc: &Doc, width: f32) -> Page {
    let look = Look {
        width,
        line: 22.,
        text_up: 14.,
        text_down: 4.,
        text_size: 15.,
        math_size: 16.,
        full_size: 16.,
    };
    set(doc, &MathFont::new().unwrap(), &Even, &look)
}

fn is_same(a: &Placed, b: &Placed) -> bool {
    a.ink == b.ink && (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn outside_code_what_is_read_back_is_drawn_as_it_was(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        keys.iter().for_each(|key| press(&mut editor, key));
        let saved = editor.text();
        if saved.contains('`') {
            return Ok(());
        }
        let (now, then) = (page(editor.doc(), 5000.), page(&Doc::load(&saved), 5000.));
        prop_assert_eq!(now.inks.len(), then.inks.len(), "{}", saved);
        for (a, b) in now.inks.iter().zip(&then.inks) {
            prop_assert!(is_same(a, b), "{saved}\n{a:?}\n{b:?}");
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
        let page = page(editor.doc(), width);
        let stops = editor.stops();
        prop_assert!(page.spot(editor.cursor()).is_some(), "{:?}", editor.cursor());
        for stop in &stops {
            prop_assert!(page.spot(stop).is_some(), "{stop:?} of {}", editor.text());
        }
        for (x, y) in clicks {
            let hit = page.hit(&stops, x, y).unwrap();
            for to in [Some(hit.clone()), page.above_or_below(editor.doc(), &stops, &hit, 1), page.above_or_below(editor.doc(), &stops, &hit, -1)] {
                let to = to.unwrap();
                prop_assert!(places(editor.doc()).iter().any(|p| p.cursor == to), "{to:?}");
            }
        }
    }
}
