use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use clerse_math::font::{FAMILY, FILE, MathFont};
use clerse_math::math::Ruler;
use gpui::{
    App, Font, FontId, Global, GlyphId, Hsla, Pixels, ShapedLine, TextRun, Window, font, px,
};

use super::TextLook;
use crate::fonts::MONO_FAMILY;

const MOST_LARGER: f32 = 1.2;

pub struct MathGlyphs {
    pub(super) font: Rc<MathFont>,
    glyphs: RefCell<HashMap<char, Option<(FontId, GlyphId)>>>,
}

struct Shared(Rc<MathGlyphs>);
impl Global for Shared {}

impl MathGlyphs {
    pub(super) fn of(cx: &mut App) -> Rc<Self> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(FILE)]) {
            eprintln!("clerse-theme: could not register the font of formulas: {e}");
        }
        let glyphs = Rc::new(Self {
            font: MathFont::new().expect("the font in this program is whole"),
            glyphs: RefCell::default(),
        });
        cx.set_global(Shared(glyphs.clone()));
        glyphs
    }

    pub(super) fn glyph(&self, letter: char, window: &Window) -> Option<(FontId, GlyphId)> {
        let find = || {
            let text = letter.to_string();
            let line = shape(&text, font(FAMILY), px(16.), Hsla::default(), window);
            let run = line.runs.first()?;
            Some((run.font_id, run.glyphs.first()?.id))
        };
        *self.glyphs.borrow_mut().entry(letter).or_insert_with(find)
    }
}

fn shape(text: &str, font: Font, size: Pixels, color: Hsla, window: &Window) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = text.to_owned().into();
    window.text_system().shape_line(text, size, &[run], None)
}

pub(super) struct Pen<'a> {
    pub(super) look: &'a TextLook,
    pub(super) window: &'a Window,
}

impl Pen<'_> {
    pub(super) fn text_line(&self, text: &str, font: Font, size: Pixels, ink: Hsla) -> ShapedLine {
        shape(text, font, size, ink, self.window)
    }

    pub(super) fn math_size(&self) -> f32 {
        let system = self.window.text_system();
        let height = |font: &Font| {
            let id = system.resolve_font(font);
            f32::from(system.x_height(id, self.look.size))
        };
        let larger = height(&self.look.font) / height(&font(FAMILY));
        f32::from(self.look.size) * larger.clamp(1., MOST_LARGER)
    }

    fn width(&self, text: &str, font: Font, size: f32) -> f32 {
        let line = self.text_line(text, font, px(size), Hsla::default());
        f32::from(line.width)
    }
}

impl Ruler for Pen<'_> {
    fn text(&self, text: &str) -> Vec<f32> {
        let font = self.look.font.clone();
        let line = self.text_line(text, font, self.look.size, Hsla::default());
        let glyphs = line.runs.iter().flat_map(|run| &run.glyphs);
        places(text, glyphs.map(|g| (g.index, g.position.x)), line.width)
    }

    fn breaks(&self, before: char, next: char) -> bool {
        gpui::breaks_before(before, next)
    }

    fn code(&self, text: &str, size: f32) -> f32 {
        self.width(text, font(MONO_FAMILY), size)
    }

    fn other(&self, letter: char, size: f32) -> f32 {
        self.width(&letter.to_string(), self.look.font.clone(), size)
    }
}

fn places(
    text: &str,
    glyphs: impl Iterator<Item = (usize, Pixels)> + Clone,
    width: Pixels,
) -> Vec<f32> {
    let mut ahead: Vec<(usize, Pixels)> = vec![];
    for (index, x) in glyphs {
        if ahead.last().is_none_or(|(last, _)| *last < index) {
            ahead.push((index, x));
        }
    }
    let mut ahead = ahead.into_iter().peekable();
    let starts = text.char_indices().map(|(at, _)| at);
    let ends = starts.chain([text.len()]);
    ends.map(|at| {
        while ahead.next_if(|(index, _)| *index < at).is_some() {}
        f32::from(ahead.peek().map_or(width, |(_, x)| *x))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn the_places_of_a_long_line_are_read_in_one_pass_over_its_glyphs() {
        for letters in [10, 20_000] {
            let read = Cell::new(0);
            let glyphs = (0..letters).map(|n| {
                read.set(read.get() + 1);
                (n * 'é'.len_utf8(), px(n as f32))
            });
            let places = places(&"é".repeat(letters), glyphs, px(letters as f32));
            assert_eq!(read.get(), letters);
            assert_eq!(places, Vec::from_iter((0..=letters).map(|n| n as f32)));
        }
    }

    #[test]
    fn a_letter_without_a_glyph_of_its_own_is_where_the_next_one_begins() {
        let glyphs = [(0, px(0.)), (3, px(20.))].into_iter();
        assert_eq!(places("ffix", glyphs, px(30.)), [0., 20., 20., 20., 30.]);
    }
}
