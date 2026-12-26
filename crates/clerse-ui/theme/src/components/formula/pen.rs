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
        let mut ahead: Vec<(usize, Pixels)> = vec![];
        for glyph in line.runs.iter().flat_map(|run| &run.glyphs) {
            if ahead.last().is_none_or(|(index, _)| *index < glyph.index) {
                ahead.push((glyph.index, glyph.position.x));
            }
        }
        let mut ahead = ahead.into_iter().peekable();
        let starts = text.char_indices().map(|(at, _)| at);
        let ends = starts.chain([text.len()]);
        ends.map(|at| {
            while ahead.next_if(|(index, _)| *index < at).is_some() {}
            f32::from(ahead.peek().map_or(line.width, |(_, x)| *x))
        })
        .collect()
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
