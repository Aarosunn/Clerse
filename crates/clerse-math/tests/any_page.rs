mod common;
mod look;

use clerse_math::cursor::places;
use clerse_math::doc::Doc;
use clerse_math::edit::Editor;
use clerse_math::flow::Look;
use clerse_math::math::Placed;
use common::{TEXTS, keys, press};
use look::{LOOK, page};
use proptest::prelude::*;

fn is_same((l, a): &(usize, Placed), (m, b): &(usize, Placed)) -> bool {
    l == m && a.ink == b.ink && (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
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
        let saved = editor.text();
        if saved.contains('`') {
            return Ok(());
        }
        let (now, then) = (page(editor.doc(), &Look { width, ..LOOK }), page(&Doc::load(&saved), &Look { width, ..LOOK }));
        prop_assert_eq!(now.lines.len(), then.lines.len(), "{}", saved);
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
