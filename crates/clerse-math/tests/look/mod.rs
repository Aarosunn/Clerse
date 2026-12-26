use clerse_math::edit::Editor;
use clerse_math::flow::{Look, Sizes, set};
use clerse_math::font::MathFont;
use clerse_math::math::Ruler;
use clerse_math::page::Page;

pub(crate) struct Even;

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

pub(crate) const LOOK: Look = Look {
    width: 700.,
    line: 22.,
    text_up: 14.,
    text_down: 4.,
    text_size: 15.,
    math_size: 16.,
    least_size: 9.,
};

pub(crate) fn page_with(editor: &Editor, look: &Look, ruler: &dyn Ruler) -> Page {
    let font = MathFont::new().unwrap();
    set(editor.doc(), &font, ruler, look, &Sizes::default())
}

pub(crate) fn page(editor: &Editor, look: &Look) -> Page {
    page_with(editor, look, &Even)
}
