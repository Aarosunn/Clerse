use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use clerse_math::flow::{Area, Look, Page};
use clerse_math::font::{FAMILY, MathFont, Stroke};
use clerse_math::math::{Ink, Placed, Ruler};
use clerse_theme::fonts::{MONO_FAMILY, UI_FAMILY};
use clerse_theme::tokens::{SEGMENT_SELECTED, TEXT, TEXT_FAINT, TEXT_SECONDARY, color};
use gpui::{
    App, Bounds, Font, FontId, GlyphId, Hsla, PathBuilder, Pixels, Point, ShapedLine, TextRun,
    Window, WindowTextSystem, fill, font, point, px, size,
};

const EMPTY_SPOT: u32 = TEXT_FAINT;
const DOT_EVERY: f32 = 4.;
const DOT: f32 = 1.5;
const KEPT_WIDTHS: usize = 20_000;

pub(crate) struct Pen {
    pub(crate) math: Rc<MathFont>,
    text_system: Arc<WindowTextSystem>,
    text_size: f32,
    widths: RefCell<HashMap<String, Vec<f32>>>,
    glyphs: RefCell<HashMap<char, Option<(FontId, GlyphId)>>>,
}

fn run(len: usize, font: Font, color: Hsla) -> TextRun {
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

impl Pen {
    pub(crate) fn new(math: Rc<MathFont>, text_size: f32, window: &Window) -> Self {
        Self {
            math,
            text_system: window.text_system().clone(),
            text_size,
            widths: RefCell::default(),
            glyphs: RefCell::default(),
        }
    }

    pub(crate) fn look(&self, width: f32, line: f32) -> Look {
        let ui = self.text_system.resolve_font(&font(UI_FAMILY));
        let math = self.text_system.resolve_font(&font(FAMILY));
        let size = px(self.text_size);
        let height = |id| f32::from(self.text_system.x_height(id, size));
        let math_size = self.text_size * (height(ui) / height(math)).clamp(1., 1.2);
        Look {
            width,
            line,
            text_up: f32::from(self.text_system.ascent(ui, size)),
            text_down: f32::from(self.text_system.descent(ui, size)).abs(),
            text_size: self.text_size,
            math_size,
            full_size: math_size,
        }
    }

    fn shape(&self, text: &str, family: &'static str, size: f32, color: Hsla) -> ShapedLine {
        let runs = [run(text.len(), font(family), color)];
        let text = text.to_owned().into();
        self.text_system.shape_line(text, px(size), &runs, None)
    }

    fn glyph(&self, letter: char) -> Option<(FontId, GlyphId)> {
        let find = || {
            let line = self.shape(&letter.to_string(), FAMILY, 16., color(TEXT));
            let run = line.runs.first()?;
            Some((run.font_id, run.glyphs.first()?.id))
        };
        *self.glyphs.borrow_mut().entry(letter).or_insert_with(find)
    }
}

impl Ruler for Pen {
    fn text(&self, text: &str) -> Vec<f32> {
        if let Some(widths) = self.widths.borrow().get(text) {
            return widths.clone();
        }
        let line = self.shape(text, UI_FAMILY, self.text_size, color(TEXT));
        let ends = text.char_indices().map(|(at, _)| at);
        let widths: Vec<f32> = ends
            .chain([text.len()])
            .map(|at| f32::from(line.x_for_index(at)))
            .collect();
        let mut kept = self.widths.borrow_mut();
        if kept.len() > KEPT_WIDTHS {
            kept.clear();
        }
        kept.insert(text.into(), widths.clone());
        widths
    }

    fn code(&self, text: &str, size: f32) -> f32 {
        f32::from(self.shape(text, MONO_FAMILY, size, color(TEXT)).width)
    }

    fn other(&self, letter: char, size: f32) -> f32 {
        let line = self.shape(&letter.to_string(), UI_FAMILY, size, color(TEXT));
        f32::from(line.width)
    }
}

pub(crate) struct Brush<'a> {
    pub(crate) pen: &'a Pen,
    pub(crate) origin: Point<Pixels>,
}

impl Brush<'_> {
    pub(crate) fn page(&self, page: &Page, window: &mut Window, cx: &mut App) {
        for words in &page.words {
            let line = self
                .pen
                .shape(&words.text, UI_FAMILY, self.pen.text_size, color(TEXT));
            self.line(&line, words.x, words.y, window, cx);
        }
        for ink in &page.inks {
            self.ink(ink, window, cx);
        }
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(x), px(y))
    }

    fn line(&self, line: &ShapedLine, x: f32, base: f32, window: &mut Window, cx: &mut App) {
        let height = line.ascent + line.descent;
        let top = self.at(x, base) - point(px(0.), line.ascent);
        if let Err(e) = line.paint(top, height, window, cx) {
            eprintln!("math: a line of text was not drawn: {e}");
        }
    }

    fn on_pixels(&self, value: Pixels, window: &Window) -> Pixels {
        let scale = window.scale_factor();
        px((f32::from(value) * scale).round() / scale)
    }

    fn ink(&self, placed: &Placed, window: &mut Window, cx: &mut App) {
        let mut at = self.at(placed.x, placed.y);
        match &placed.ink {
            Ink::Glyph {
                glyph,
                letter,
                size,
            } => {
                at.y = self.on_pixels(at.y, window);
                if let Some((font, id)) = letter.and_then(|c| self.pen.glyph(c)) {
                    let drawn = window.paint_glyph(at, font, id, px(*size), color(TEXT));
                    if let Err(e) = drawn {
                        eprintln!("math: a sign was not drawn: {e}");
                    }
                } else {
                    self.outline(*glyph, at, *size, window);
                }
            }
            Ink::Rule { w, h } => {
                let pixel = 1. / window.scale_factor();
                let thick = self.on_pixels(px(*h), window).max(px(pixel));
                at.y = self.on_pixels(at.y, window);
                window.paint_quad(fill(Bounds::new(at, size(px(*w), thick)), color(TEXT)));
            }
            Ink::Empty { w, h } => {
                let bounds = Bounds::new(at, size(px(*w), px(*h)));
                window.paint_quad(fill(bounds, color(EMPTY_SPOT)).corner_radii(px(2.)));
            }
            Ink::Code {
                text,
                size: code_size,
                w,
                up,
                down,
            } => {
                let bounds = Bounds::new(at - point(px(0.), px(*up)), size(px(*w), px(up + down)));
                window.paint_quad(fill(bounds, color(SEGMENT_SELECTED)).corner_radii(px(4.)));
                let line = self
                    .pen
                    .shape(text, MONO_FAMILY, *code_size, color(TEXT_SECONDARY));
                let side = (w - f32::from(line.width)) / 2.;
                self.line(&line, placed.x + side, placed.y, window, cx);
            }
            Ink::Other {
                letter,
                size: letter_size,
            } => {
                let letter = letter.to_string();
                let line = self
                    .pen
                    .shape(&letter, UI_FAMILY, *letter_size, color(TEXT));
                self.line(&line, placed.x, placed.y, window, cx);
            }
        }
    }

    fn outline(&self, glyph: u16, at: Point<Pixels>, size: f32, window: &mut Window) {
        let place = |x: f32, y: f32| at + point(px(x * size), px(y * size));
        let mut path = PathBuilder::fill();
        for stroke in self.pen.math.outline(glyph) {
            match stroke {
                Stroke::Move(x, y) => path.move_to(place(x, y)),
                Stroke::Line(x, y) => path.line_to(place(x, y)),
                Stroke::Quad(x1, y1, x, y) => path.curve_to(place(x, y), place(x1, y1)),
                Stroke::Cubic(x1, y1, x2, y2, x, y) => {
                    path.cubic_bezier_to(place(x, y), place(x1, y1), place(x2, y2));
                }
                Stroke::Close => path.close(),
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color(TEXT));
        }
    }

    pub(crate) fn boxes(&self, areas: &[Area], fill_color: Hsla, window: &mut Window) {
        for area in areas {
            let bounds = Bounds::new(self.at(area.x, area.y), size(px(area.w), px(area.h)));
            window.paint_quad(fill(bounds, fill_color));
        }
    }

    pub(crate) fn dots(&self, page: &Page, range: &Range<usize>, window: &mut Window) {
        for (area, base) in dotted(page, range) {
            let count = (area.w / DOT_EVERY).floor() as usize;
            for dot in 0..=count {
                let at = self.at(area.x + dot as f32 * DOT_EVERY, base + 4.);
                let bounds = Bounds::new(at, size(px(DOT), px(DOT)));
                window.paint_quad(fill(bounds, color(TEXT_FAINT)).corner_radii(px(DOT / 2.)));
            }
        }
    }
}

pub(crate) fn dotted(page: &Page, range: &Range<usize>) -> Vec<(Area, f32)> {
    let areas = page.areas(&[], range).into_iter();
    areas
        .filter_map(|area| {
            let line = page.lines.iter().find(|l| l.top == area.y)?;
            Some((area, line.base))
        })
        .collect()
}
