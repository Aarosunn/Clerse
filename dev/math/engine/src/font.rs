use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ttf_parser::math::{Constants, GlyphConstruction, Kern, KernInfo, MathValue};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

pub const FILE: &[u8] = include_bytes!("../fonts/STIXTwoMath-Regular.otf");
pub const FAMILY: &str = "STIX Two Math";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    pub advance: f32,
    pub up: f32,
    pub down: f32,
    pub right: f32,
    pub italic: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    TopRight,
    BottomRight,
    TopLeft,
    BottomLeft,
}

pub type Pick = fn(&Constants<'static>) -> MathValue<'static>;

pub struct MathFont {
    face: Face<'static>,
    em: f32,
    metrics: RefCell<HashMap<u16, Metrics>>,
    glyphs: RefCell<HashMap<char, Option<u16>>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub glyph: u16,
    pub from_bottom: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stroke {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

impl MathFont {
    pub fn new() -> Option<Rc<Self>> {
        let face = Face::parse(FILE, 0).ok()?;
        face.tables().math?.constants?;
        let em = f32::from(face.units_per_em());
        Some(Rc::new(Self {
            face,
            em,
            metrics: RefCell::default(),
            glyphs: RefCell::default(),
        }))
    }

    pub fn constant(&self, pick: Pick) -> f32 {
        let constants = self.face.tables().math.and_then(|m| m.constants);
        constants.map_or(0., |c| f32::from(pick(&c).value) / self.em)
    }

    pub fn script_scale(&self, level: u8) -> f32 {
        let constants = self.face.tables().math.and_then(|m| m.constants);
        let percent = constants.map_or(70, |c| match level {
            0 | 1 => 100,
            2 => c.script_percent_scale_down(),
            _ => c.script_script_percent_scale_down(),
        });
        f32::from(percent) / 100.
    }

    pub fn big_sign_height(&self) -> f32 {
        let constants = self.face.tables().math.and_then(|m| m.constants);
        constants.map_or(0., |c| {
            f32::from(c.display_operator_min_height()) / self.em
        })
    }

    pub fn glyph(&self, c: char) -> Option<u16> {
        let find = || self.face.glyph_index(c).map(|g| g.0);
        *self.glyphs.borrow_mut().entry(c).or_insert_with(find)
    }

    pub fn metrics(&self, glyph: u16) -> Metrics {
        let measure = || self.measure(glyph);
        *self
            .metrics
            .borrow_mut()
            .entry(glyph)
            .or_insert_with(measure)
    }

    fn measure(&self, glyph: u16) -> Metrics {
        let id = GlyphId(glyph);
        let em = |units: i16| f32::from(units) / self.em;
        let bounds = self.face.glyph_bounding_box(id);
        let info = self.face.tables().math.and_then(|m| m.glyph_info);
        let italic = info
            .and_then(|i| i.italic_corrections)
            .and_then(|i| i.get(id));
        Metrics {
            advance: self
                .face
                .glyph_hor_advance(id)
                .map_or(0., |a| f32::from(a) / self.em),
            up: bounds.map_or(0., |b| em(b.y_max)),
            down: bounds.map_or(0., |b| -em(b.y_min)),
            right: bounds.map_or(0., |b| em(b.x_max)),
            italic: italic.map_or(0., |v| em(v.value)),
        }
    }

    pub fn kern(&self, glyph: u16, corner: Corner, height: f32) -> f32 {
        let info = self.face.tables().math.and_then(|m| m.glyph_info);
        let kerns = info
            .and_then(|i| i.kern_infos)
            .and_then(|k| k.get(GlyphId(glyph)));
        let pick = |k: KernInfo<'static>| match corner {
            Corner::TopRight => k.top_right,
            Corner::BottomRight => k.bottom_right,
            Corner::TopLeft => k.top_left,
            Corner::BottomLeft => k.bottom_left,
        };
        let step = |k: Kern<'static>| {
            let below = |i: &u16| {
                (k.height(*i)).is_none_or(|h| height < f32::from(h.value) / self.em)
            };
            let found = (0..k.count()).find(below).unwrap_or(k.count());
            k.kern(found)
                .map_or(0., |v| f32::from(v.value) / self.em)
        };
        kerns.and_then(pick).map_or(0., step)
    }

    fn construction(&self, glyph: u16) -> Option<GlyphConstruction<'static>> {
        let variants = self.face.tables().math?.variants?;
        variants.vertical_constructions.get(GlyphId(glyph))
    }

    pub fn tall(&self, glyph: u16, height: f32) -> Vec<Part> {
        let one = |glyph: u16| {
            vec![Part {
                glyph,
                from_bottom: 0.,
            }]
        };
        let size = |glyph: u16| {
            let m = self.metrics(glyph);
            m.up + m.down
        };
        if size(glyph) >= height {
            return one(glyph);
        }
        let Some(construction) = self.construction(glyph) else {
            return one(glyph);
        };
        let variants = construction.variants.into_iter().map(|v| v.variant_glyph.0);
        let mut largest = glyph;
        for variant in variants {
            if size(variant) >= height {
                return one(variant);
            }
            largest = variant;
        }
        let built = self.assembled(&construction, height);
        if built.is_empty() { one(largest) } else { built }
    }

    fn assembled(&self, construction: &GlyphConstruction, height: f32) -> Vec<Part> {
        let Some(assembly) = construction.assembly else {
            return vec![];
        };
        let variants = self.face.tables().math.and_then(|m| m.variants);
        let overlap = variants.map_or(0., |v| f32::from(v.min_connector_overlap) / self.em);
        for repeats in 0..40 {
            let mut out = vec![];
            let mut top = 0.;
            for part in assembly.parts {
                let count = if part.part_flags.extender() {
                    repeats
                } else {
                    1
                };
                for _ in 0..count {
                    let from_bottom = if out.is_empty() { 0. } else { top - overlap };
                    out.push(Part {
                        glyph: part.glyph_id.0,
                        from_bottom,
                    });
                    top = from_bottom + f32::from(part.full_advance) / self.em;
                }
            }
            if top >= height {
                return out;
            }
        }
        vec![]
    }

    pub fn outline(&self, glyph: u16) -> Vec<Stroke> {
        let mut pen = Pen {
            em: self.em,
            strokes: vec![],
        };
        self.face.outline_glyph(GlyphId(glyph), &mut pen);
        pen.strokes
    }
}

struct Pen {
    em: f32,
    strokes: Vec<Stroke>,
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let em = self.em;
        self.strokes.push(Stroke::Move(x / em, -y / em));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let em = self.em;
        self.strokes.push(Stroke::Line(x / em, -y / em));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let em = self.em;
        let stroke = Stroke::Quad(x1 / em, -y1 / em, x / em, -y / em);
        self.strokes.push(stroke);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let em = self.em;
        let stroke = Stroke::Cubic(x1 / em, -y1 / em, x2 / em, -y2 / em, x / em, -y / em);
        self.strokes.push(stroke);
    }
    fn close(&mut self) {
        self.strokes.push(Stroke::Close);
    }
}
