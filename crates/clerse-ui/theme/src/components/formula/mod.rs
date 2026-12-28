mod pen;
mod still;

use std::ops::Range;
use std::rc::Rc;

use clerse_math::cursor::Cursor;
use clerse_math::doc::Doc;
use clerse_math::flow::{Look, Sizes, set};
use clerse_math::font::Stroke;
use clerse_math::math::{Ink, Placed};
use clerse_math::page::{Area, Page, Stand};
use gpui::{
    App, Bounds, Font, Hsla, PathBuilder, Pixels, Point, ShapedLine, TextAlign, Window, fill,
    point, px, size,
};

use super::*;
use crate::fonts::MONO_FAMILY;
pub use pen::MathGlyphs;
use pen::Pen;
pub use still::{FormulaText, words_with_formulas};

const LEAST_SIZE: f32 = 9.;
const DOT_EVERY: f32 = 4.;
const DOT: f32 = 1.5;
const DOTS_BELOW: f32 = 4.;
const INSIDE_A_PIXEL: f32 = 0.25;

#[derive(Clone, PartialEq)]
pub struct TextLook {
    pub font: Font,
    pub size: Pixels,
    pub line: Pixels,
    pub rem: Pixels,
}

impl TextLook {
    pub fn now(window: &Window) -> Self {
        let style = window.text_style();
        Self {
            font: style.font(),
            size: style.font_size.to_pixels(window.rem_size()),
            line: window.line_height(),
            rem: window.rem_size(),
        }
    }

    fn px(&self, at_default_size: f32) -> f32 {
        at_default_size * f32::from(self.rem) / 16.
    }
}

pub struct FormulaPage {
    pub page: Page,
    look: TextLook,
    glyphs: Rc<MathGlyphs>,
    ascent: Pixels,
    descent: Pixels,
    width: Pixels,
}

impl FormulaPage {
    pub fn new(
        doc: &Doc,
        sizes: &Sizes,
        look: TextLook,
        width: Pixels,
        window: &Window,
        cx: &mut App,
    ) -> Self {
        let glyphs = MathGlyphs::of(cx);
        let pen = Pen {
            look: &look,
            window,
        };
        let letter = pen.text_line("x", look.font.clone(), look.size, Hsla::default());
        let (ascent, descent) = (letter.ascent, letter.descent);
        let page = set(
            doc,
            &glyphs.font,
            &pen,
            &Look {
                width: f32::from(width),
                line: f32::from(look.line),
                text_up: f32::from(ascent),
                text_down: f32::from(descent).abs(),
                text_size: f32::from(look.size),
                math_size: pen.math_size(),
                least_size: look.px(LEAST_SIZE),
            },
            sizes,
        );
        let width = px(width_without_hanging_space(&page, doc, f32::from(width)));
        Self {
            page,
            look,
            glyphs,
            ascent,
            descent,
            width,
        }
    }

    pub fn width(&self) -> Pixels {
        self.width
    }

    pub fn height(&self) -> Pixels {
        px(self.page.height())
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        (ink, agent): (Hsla, AgentLook),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut brush = Brush {
            of: self,
            origin,
            ink,
            agent,
            window,
        };
        for words in &self.page.words {
            let line = brush.shape(&words.text, self.look.font.clone(), self.look.size, ink);
            let top = px(self.page.lines[words.line].text_top);
            brush.words(&line, origin + point(px(words.x), top), cx);
        }
        for (line, placed) in &self.page.inks {
            brush.placed(*line, placed, cx);
        }
    }

    pub fn boxes(&self, areas: &[Area], origin: Point<Pixels>, ink: Hsla, window: &mut Window) {
        for area in areas {
            let corner = origin + point(px(area.x), px(area.y));
            let bounds = Bounds::new(corner, size(px(area.w), px(area.h)));
            window.paint_quad(fill(bounds, ink));
        }
    }

    pub fn stand(&self, cursor: &Cursor, row: Option<usize>) -> Option<Stand> {
        let lowest = self.page.stand(cursor, row)?;
        let upper = lowest.line.checked_sub(1).filter(|_| row.is_none());
        upper.map_or(Some(lowest), |line| self.page.stand(cursor, Some(line)))
    }

    pub fn caret(&self, cursor: &Cursor, row: Option<usize>) -> Option<Bounds<Pixels>> {
        let stand = self.stand(cursor, row)?;
        let spot = self.page.spot_at(&stand)?;
        let (top, height) = match cursor.path.is_empty() {
            true => (
                self.page.lines[stand.line].text_top,
                f32::from(self.look.line),
            ),
            false => (spot.y - 0.85 * spot.size, 1.1 * spot.size),
        };
        let corner = point(px(spot.x), px(top));
        Some(Bounds::new(corner, size(px(0.), px(height))))
    }

    pub fn under(&self, range: &Range<usize>) -> Vec<Area> {
        let areas = self.page.areas(&[], range).into_iter();
        let below = self.look.px(DOTS_BELOW);
        areas
            .map(|area| Area {
                y: self.page.lines[area.line].base,
                h: 2. * below,
                ..area
            })
            .collect()
    }

    pub fn dots(
        &self,
        range: &Range<usize>,
        origin: Point<Pixels>,
        agent: AgentLook,
        window: &mut Window,
    ) {
        let ink = color(agent.grey(QUOTE_LINE));
        let (every, dot) = (self.look.px(DOT_EVERY), px(self.look.px(DOT)));
        for area in self.under(range) {
            for n in 0..=(area.w / every).floor() as usize {
                let at = point(px(area.x + n as f32 * every), px(area.y + area.h / 2.));
                let bounds = Bounds::new(origin + at, size(dot, dot));
                window.paint_quad(fill(bounds, ink).corner_radii(dot / 2.));
            }
        }
    }
}

fn width_without_hanging_space(page: &Page, doc: &Doc, room: f32) -> f32 {
    let is_behind_a_space = |cursor: &Cursor| {
        let before = cursor.at.checked_sub(1).and_then(|at| doc.cells.get(at));
        cursor.path.is_empty() && before.is_some_and(|cell| cell.text_char() == Some(' '))
    };
    let spots = page.spots.iter().map(|(_, spot)| spot);
    let inside = spots.filter(|spot| spot.x <= room || !is_behind_a_space(&spot.cursor));
    inside.map(|spot| spot.x).fold(0., f32::max)
}

struct Brush<'a> {
    of: &'a FormulaPage,
    origin: Point<Pixels>,
    ink: Hsla,
    agent: AgentLook,
    window: &'a mut Window,
}

impl Brush<'_> {
    fn shape(&self, text: &str, font: Font, size: Pixels, ink: Hsla) -> ShapedLine {
        let pen = Pen {
            look: &self.of.look,
            window: self.window,
        };
        pen.text_line(text, font, size, ink)
    }

    fn words(&mut self, line: &ShapedLine, top: Point<Pixels>, cx: &mut App) {
        if let Err(e) = line.paint(
            top,
            self.of.look.line,
            TextAlign::Left,
            None,
            self.window,
            cx,
        ) {
            eprintln!("clerse-theme: a line with a formula was not drawn: {e}");
        }
    }

    fn small(&mut self, line: &ShapedLine, base: Point<Pixels>, cx: &mut App) {
        let top = base - point(px(0.), line.ascent);
        if let Err(e) = line.paint(
            top,
            line.ascent + line.descent,
            TextAlign::Left,
            None,
            self.window,
            cx,
        ) {
            eprintln!("clerse-theme: a part of a formula was not drawn: {e}");
        }
    }

    fn base_of(&self, line: usize) -> Pixels {
        let FormulaPage {
            ascent, descent, ..
        } = self.of;
        let half = (self.of.look.line - *ascent - *descent) / 2.;
        let top = self.origin.y + px(self.of.page.lines[line].text_top);
        top + (half + *ascent)
    }

    fn y_from(&self, base: Pixels, away: f32) -> Pixels {
        if self.window.glyph_zoom() != 1. {
            return base + px(away);
        }
        let scale = self.window.scale_factor();
        let pixels = (f32::from(base) * scale - 0.5).ceil() + (away * scale).round();
        px((pixels + INSIDE_A_PIXEL) / scale)
    }

    fn placed(&mut self, line: usize, placed: &Placed, cx: &mut App) {
        let base = self.base_of(line);
        let x = self.origin.x + px(placed.x);
        let at = point(x, self.y_from(base, placed.y));
        match &placed.ink {
            Ink::Glyph {
                glyph,
                letter,
                size,
            } => self.glyph(*glyph, *letter, at, px(*size)),
            Ink::Rule { w, h } => {
                let scale = self.window.scale_factor();
                let thick = px((h * scale).round().max(1.) / scale);
                let corner = point(x, at.y - px(INSIDE_A_PIXEL / scale));
                let bounds = Bounds::new(corner, size(px(*w), thick));
                self.window.paint_quad(fill(bounds, self.ink));
            }
            Ink::Empty { w, h } => {
                let bounds = Bounds::new(at, size(px(*w), px(*h)));
                let empty = fill(bounds, color(self.agent.grey(QUOTE_LINE)));
                let round = px(self.of.look.px(2.));
                self.window.paint_quad(empty.corner_radii(round));
            }
            Ink::Code {
                text,
                size: letters,
                w,
                up,
                down,
            } => {
                let bounds = Bounds::new(at - point(px(0.), px(*up)), size(px(*w), px(up + down)));
                let back = fill(bounds, color(self.agent.grey(FORMULA_UNREAD)));
                let round = px(self.of.look.px(4.));
                self.window.paint_quad(back.corner_radii(round));
                let line = self.shape(
                    text,
                    gpui::font(MONO_FAMILY),
                    px(*letters),
                    color(TEXT_SECONDARY),
                );
                let side = (px(*w) - line.width) / 2.;
                self.small(&line, at + point(side, px(0.)), cx);
            }
            Ink::Other { letter, size } => {
                let font = self.of.look.font.clone();
                let line = self.shape(&letter.to_string(), font, px(*size), self.ink);
                self.small(&line, at, cx);
            }
        }
    }

    fn glyph(&mut self, glyph: u16, letter: Option<char>, at: Point<Pixels>, size: Pixels) {
        let known = letter.and_then(|c| self.of.glyphs.glyph(c, self.window));
        let Some((font, id)) = known else {
            return self.outline(glyph, at, size);
        };
        if let Err(e) = self.window.paint_glyph(at, font, id, size, self.ink) {
            eprintln!("clerse-theme: a sign of a formula was not drawn: {e}");
        }
    }

    fn outline(&mut self, glyph: u16, at: Point<Pixels>, size: Pixels) {
        let place = |x: f32, y: f32| at + point(size * x, size * y);
        let mut path = PathBuilder::fill();
        for stroke in self.of.glyphs.font.outline(glyph) {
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
            self.window.paint_path(path, self.ink);
        }
    }
}
