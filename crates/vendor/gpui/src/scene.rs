// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AtlasTextureId, AtlasTile, Background, BackgroundTag, Bounds, ContentMask, Corners, Edges, Hsla, Pixels,
    Point, Radians, ScaledPixels, Size, point, px,
};
pub(crate) use layers::ScenePlace;
use layers::{Run, Runs, SceneLayer};
use orders::Orders;
use std::{
    fmt::Debug,
    iter::Peekable,
    ops::{Add, Sub},
    slice,
    sync::Arc,
};

mod layers;
mod orders;

#[allow(non_camel_case_types, unused)]
pub(crate) type PathVertex_ScaledPixels = PathVertex<ScaledPixels>;

pub(crate) type DrawOrder = u32;

/// One list per kind of primitive.
#[derive(Default)]
pub(crate) struct Primitives {
    pub(crate) shadows: Vec<Shadow>,
    pub(crate) quads: Vec<Quad>,
    pub(crate) paths: Vec<Path<ScaledPixels>>,
    pub(crate) underlines: Vec<Underline>,
    pub(crate) monochrome_sprites: Vec<MonochromeSprite>,
    pub(crate) polychrome_sprites: Vec<PolychromeSprite>,
    pub(crate) surfaces: Vec<PaintSurface>,
}

#[derive(Default)]
pub(crate) struct Scene {
    primitive_bounds: Orders,
    layer_stack: Vec<DrawOrder>,
    /// What is painted now goes into a place that was kept for it.
    in_reserved: bool,
    /// What was painted into this scene itself; empty once it is finished.
    painted: Primitives,
    layers: Vec<SceneLayer>,
    /// The finished scene, in drawing order.
    pub(crate) drawn: Primitives,
    /// What the visible part of everything in the scene covers.
    reach: Option<Bounds<ScaledPixels>>,
    /// The same with the blur of the shadows, which their bounds leave out.
    blurred_reach: Option<Bounds<ScaledPixels>>,
    /// Set by `finish_layer`.
    runs: Runs,
    /// Room for the runs of a merge, kept from frame to frame.
    merged: Vec<Run>,
}

impl Primitives {
    fn len(&self) -> usize {
        self.shadows.len()
            + self.quads.len()
            + self.paths.len()
            + self.underlines.len()
            + self.monochrome_sprites.len()
            + self.polychrome_sprites.len()
            + self.surfaces.len()
    }

    fn clear(&mut self) {
        self.shadows.clear();
        self.quads.clear();
        self.paths.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
    }

    /// Moves everything out of `other` to the end of these lists.
    fn append(&mut self, other: &mut Primitives) {
        self.shadows.append(&mut other.shadows);
        self.quads.append(&mut other.quads);
        self.paths.append(&mut other.paths);
        self.underlines.append(&mut other.underlines);
        self.monochrome_sprites
            .append(&mut other.monochrome_sprites);
        self.polychrome_sprites
            .append(&mut other.polychrome_sprites);
        self.surfaces.append(&mut other.surfaces);
    }

    fn sort(&mut self) {
        self.shadows.sort_by_key(|shadow| shadow.order);
        self.quads.sort_by_key(|quad| quad.order);
        self.paths.sort_by_key(|path| path.order);
        self.underlines.sort_by_key(|underline| underline.order);
        self.monochrome_sprites.sort_by_key(|sprite| {
            let tile = &sprite.tile;
            (sprite.order, tile.texture_id.index, tile.tile_id)
        });
        self.polychrome_sprites.sort_by_key(|sprite| {
            let tile = &sprite.tile;
            (sprite.order, tile.texture_id.index, tile.tile_id)
        });
        self.surfaces.sort_by_key(|surface| surface.order);
    }
}

impl Scene {
    pub fn clear(&mut self) {
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.painted.clear();
        self.layers.clear();
        self.drawn.clear();
        self.reach = None;
        self.blurred_reach = None;
        self.runs.clear();
    }

    /// Primitives in the finished scene.
    pub fn len(&self) -> usize {
        self.drawn.len()
    }

    /// Every primitive in drawing order, with positions rounded to a hundredth of a pixel.
    #[cfg(any(test, feature = "test-support"))]
    pub fn describe(&self) -> Vec<String> {
        fn at(bounds: &Bounds<ScaledPixels>) -> String {
            let round = |v: ScaledPixels| (v.0 * 100.).round() / 100. + 0.;
            format!(
                "{} {} {}x{}",
                round(bounds.origin.x),
                round(bounds.origin.y),
                round(bounds.size.width),
                round(bounds.size.height)
            )
        }
        // The visible part tells two masks apart where it matters.
        let line = |primitive: Primitive, look: String| {
            let bounds = primitive.bounds();
            let visible = bounds.intersect(&primitive.content_mask().bounds);
            format!("{} seen {} {look}", at(bounds), at(&visible))
        };
        let drawn = &self.drawn;
        let mut lines = Vec::new();
        for p in &drawn.shadows {
            let look = format!("shadow {} {:?} {:?}", p.order, p.blur_radius, p.color);
            lines.push((p.order, 0, line(p.clone().into(), look)));
        }
        for p in &drawn.quads {
            let look = format!(
                "quad {} {:?} {:?} {:?} {:?} {:?}",
                p.order,
                p.background,
                p.border_color,
                p.border_widths,
                p.border_style,
                p.corner_radii
            );
            lines.push((p.order, 1, line(p.clone().into(), look)));
        }
        for p in &drawn.paths {
            let first = p.placed_vertices().next().map(|v| Bounds {
                origin: v.xy_position,
                size: Size::default(),
            });
            let look = format!(
                "path {} {:?} {} from {:?}",
                p.order,
                p.color,
                p.vertex_count(),
                first.map(|first| at(&first))
            );
            lines.push((p.order, 2, line(p.clone().into(), look)));
        }
        for p in &drawn.underlines {
            let look = format!("underline {} {:?} {:?}", p.order, p.color, p.thickness);
            lines.push((p.order, 3, line(p.clone().into(), look)));
        }
        for p in &drawn.monochrome_sprites {
            let look = format!("sprite {} {:?} {:?}", p.order, p.color, p.tile.tile_id);
            lines.push((p.order, 4, line(p.clone().into(), look)));
        }
        for p in &drawn.polychrome_sprites {
            let look = format!("image {} {} {:?}", p.order, p.opacity, p.tile.tile_id);
            lines.push((p.order, 5, line(p.clone().into(), look)));
        }
        lines.sort();
        lines.into_iter().map(|(.., line)| line).collect()
    }

    pub fn push_layer(&mut self, bounds: Bounds<ScaledPixels>) {
        // A place that was kept is one order: another would lie over what was painted since.
        let order = match self.layer_stack.last() {
            Some(kept) if self.in_reserved => *kept,
            _ => self.primitive_bounds.insert(bounds),
        };
        self.layer_stack.push(order);
    }

    /// Keeps a place in the drawing order for what will be painted within `bounds` later.
    pub fn reserve(&mut self, bounds: Bounds<ScaledPixels>) -> DrawOrder {
        self.add_reach(bounds, bounds);
        (self.layer_stack.last().copied())
            .unwrap_or_else(|| self.primitive_bounds.insert(bounds))
    }

    /// Paints into a place that was kept, until [`Self::pop_reserved`].
    pub fn push_reserved(&mut self, order: DrawOrder) {
        self.layer_stack.push(order);
        self.in_reserved = true;
    }

    pub fn pop_reserved(&mut self) {
        self.layer_stack.pop();
        self.in_reserved = false;
    }

    /// Takes over what was painted into places of this scene in `other`.
    pub fn take_painted(&mut self, other: &mut Scene) {
        self.painted.append(&mut other.painted);
    }

    pub fn pop_layer(&mut self) {
        self.layer_stack.pop();
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        let primitive = primitive.into();
        let order_of = match primitive {
            Primitive::Quad(_) => Orders::insert_quad,
            _ => Orders::insert,
        };
        self.insert(primitive, order_of);
    }

    /// Draws a quad with the quads under it, if nothing else is between ([`Orders::join_quads`]).
    pub fn join_quads(&mut self, quad: Quad) {
        self.insert(Primitive::Quad(quad), Orders::join_quads);
    }

    fn insert(
        &mut self,
        primitive: Primitive,
        order_of: fn(&mut Orders, Bounds<ScaledPixels>) -> DrawOrder,
    ) {
        let clipped_bounds = primitive
            .bounds()
            .intersect(&primitive.content_mask().bounds);

        if clipped_bounds.is_empty() {
            return;
        }

        let blurred = match &primitive {
            Primitive::Shadow(shadow) => shadow.drawn_area(),
            _ => clipped_bounds,
        };
        self.add_reach(clipped_bounds, blurred);
        let order = self
            .layer_stack
            .last()
            .copied()
            .unwrap_or_else(|| order_of(&mut self.primitive_bounds, clipped_bounds));
        let painted = &mut self.painted;
        match primitive {
            Primitive::Shadow(shadow) => painted.shadows.push(Shadow { order, ..shadow }),
            Primitive::Quad(quad) => painted.quads.push(Quad { order, ..quad }),
            Primitive::Path(path) => painted.paths.push(Path {
                order,
                id: PathId(painted.paths.len()),
                ..path
            }),
            Primitive::Underline(underline) => {
                painted.underlines.push(Underline { order, ..underline })
            }
            Primitive::MonochromeSprite(sprite) => painted
                .monochrome_sprites
                .push(MonochromeSprite { order, ..sprite }),
            Primitive::PolychromeSprite(sprite) => painted
                .polychrome_sprites
                .push(PolychromeSprite { order, ..sprite }),
            Primitive::Surface(surface) => {
                painted.surfaces.push(PaintSurface { order, ..surface })
            }
        }
    }

    fn add_reach(&mut self, bounds: Bounds<ScaledPixels>, blurred: Bounds<ScaledPixels>) {
        let with = |reach: Option<Bounds<ScaledPixels>>, more| {
            Some(reach.map_or(more, |reach| reach.union(&more)))
        };
        self.reach = with(self.reach, bounds);
        self.blurred_reach = with(self.blurred_reach, blurred);
    }

    /// Puts everything painted and every layer into `drawn`, in drawing order.
    pub fn finish(&mut self) {
        self.painted.sort();
        self.merge_layers();
    }

    /// Does an opaque quad of this finished scene, drawn later than `order`, lie over all of `area`?
    pub fn covers(&self, area: Bounds<ScaledPixels>, order: DrawOrder) -> bool {
        let quads = &self.drawn.quads;
        let later = quads.partition_point(|quad| quad.order <= order);
        quads[later..].iter().any(|quad| {
            let fill = &quad.background;
            let radii = &quad.corner_radii;
            let round = (radii.top_left.max(radii.top_right))
                .max(radii.bottom_left.max(radii.bottom_right));
            // The corners lie outside of both.
            let none = ScaledPixels(0.);
            let within = |x: ScaledPixels, y: ScaledPixels| {
                let (from, to) = (quad.bounds.origin, quad.bounds.bottom_right());
                from.x + x <= area.origin.x
                    && from.y + y <= area.origin.y
                    && area.bottom_right().x <= to.x - x
                    && area.bottom_right().y <= to.y - y
            };
            matches!(fill.tag, BackgroundTag::Solid)
                && fill.solid.is_opaque()
                && area.intersect(&quad.content_mask.bounds) == area
                && (within(round, none) || within(none, round))
        })
    }

    /// Finishes a scene that will be placed in others with [`Self::insert_layer`].
    pub fn finish_layer(&mut self) {
        self.finish();
        self.layers.clear();
        self.runs.read(&self.drawn);
    }

    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub(crate) fn batches(&self) -> impl Iterator<Item = PrimitiveBatch<'_>> {
        BatchIterator {
            shadows: &self.drawn.shadows,
            shadows_start: 0,
            shadows_iter: self.drawn.shadows.iter().peekable(),
            quads: &self.drawn.quads,
            quads_start: 0,
            quads_iter: self.drawn.quads.iter().peekable(),
            paths: &self.drawn.paths,
            paths_start: 0,
            paths_iter: self.drawn.paths.iter().peekable(),
            underlines: &self.drawn.underlines,
            underlines_start: 0,
            underlines_iter: self.drawn.underlines.iter().peekable(),
            monochrome_sprites: &self.drawn.monochrome_sprites,
            monochrome_sprites_start: 0,
            monochrome_sprites_iter: self.drawn.monochrome_sprites.iter().peekable(),
            polychrome_sprites: &self.drawn.polychrome_sprites,
            polychrome_sprites_start: 0,
            polychrome_sprites_iter: self.drawn.polychrome_sprites.iter().peekable(),
            surfaces: &self.drawn.surfaces,
            surfaces_start: 0,
            surfaces_iter: self.drawn.surfaces.iter().peekable(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Default)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveKind {
    Shadow,
    #[default]
    Quad,
    Path,
    Underline,
    MonochromeSprite,
    PolychromeSprite,
    Surface,
}

#[derive(Clone)]
pub(crate) enum Primitive {
    Shadow(Shadow),
    Quad(Quad),
    Path(Path<ScaledPixels>),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
}

impl Primitive {
    pub fn bounds(&self) -> &Bounds<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.bounds,
            Primitive::Quad(quad) => &quad.bounds,
            Primitive::Path(path) => &path.bounds,
            Primitive::Underline(underline) => &underline.bounds,
            Primitive::MonochromeSprite(sprite) => &sprite.bounds,
            Primitive::PolychromeSprite(sprite) => &sprite.bounds,
            Primitive::Surface(surface) => &surface.bounds,
        }
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
        }
    }
}

#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
struct BatchIterator<'a> {
    shadows: &'a [Shadow],
    shadows_start: usize,
    shadows_iter: Peekable<slice::Iter<'a, Shadow>>,
    quads: &'a [Quad],
    quads_start: usize,
    quads_iter: Peekable<slice::Iter<'a, Quad>>,
    paths: &'a [Path<ScaledPixels>],
    paths_start: usize,
    paths_iter: Peekable<slice::Iter<'a, Path<ScaledPixels>>>,
    underlines: &'a [Underline],
    underlines_start: usize,
    underlines_iter: Peekable<slice::Iter<'a, Underline>>,
    monochrome_sprites: &'a [MonochromeSprite],
    monochrome_sprites_start: usize,
    monochrome_sprites_iter: Peekable<slice::Iter<'a, MonochromeSprite>>,
    polychrome_sprites: &'a [PolychromeSprite],
    polychrome_sprites_start: usize,
    polychrome_sprites_iter: Peekable<slice::Iter<'a, PolychromeSprite>>,
    surfaces: &'a [PaintSurface],
    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
}

impl<'a> Iterator for BatchIterator<'a> {
    type Item = PrimitiveBatch<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut orders_and_kinds = [
            (
                self.shadows_iter.peek().map(|s| s.order),
                PrimitiveKind::Shadow,
            ),
            (self.quads_iter.peek().map(|q| q.order), PrimitiveKind::Quad),
            (self.paths_iter.peek().map(|q| q.order), PrimitiveKind::Path),
            (
                self.underlines_iter.peek().map(|u| u.order),
                PrimitiveKind::Underline,
            ),
            (
                self.monochrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::MonochromeSprite,
            ),
            (
                self.polychrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::PolychromeSprite,
            ),
            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
        ];
        orders_and_kinds.sort_by_key(|(order, kind)| (order.unwrap_or(u32::MAX), *kind));

        let first = orders_and_kinds[0];
        let second = orders_and_kinds[1];
        let (batch_kind, max_order_and_kind) = if first.0.is_some() {
            (first.1, (second.0.unwrap_or(u32::MAX), second.1))
        } else {
            return None;
        };

        match batch_kind {
            PrimitiveKind::Shadow => {
                let shadows_start = self.shadows_start;
                let mut shadows_end = shadows_start + 1;
                self.shadows_iter.next();
                while self
                    .shadows_iter
                    .next_if(|shadow| (shadow.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    shadows_end += 1;
                }
                self.shadows_start = shadows_end;
                Some(PrimitiveBatch::Shadows(
                    &self.shadows[shadows_start..shadows_end],
                ))
            }
            PrimitiveKind::Quad => {
                let quads_start = self.quads_start;
                let mut quads_end = quads_start + 1;
                self.quads_iter.next();
                while self
                    .quads_iter
                    .next_if(|quad| (quad.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    quads_end += 1;
                }
                self.quads_start = quads_end;
                Some(PrimitiveBatch::Quads(&self.quads[quads_start..quads_end]))
            }
            PrimitiveKind::Path => {
                let paths_start = self.paths_start;
                let mut paths_end = paths_start + 1;
                self.paths_iter.next();
                while self
                    .paths_iter
                    .next_if(|path| (path.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    paths_end += 1;
                }
                self.paths_start = paths_end;
                Some(PrimitiveBatch::Paths(&self.paths[paths_start..paths_end]))
            }
            PrimitiveKind::Underline => {
                let underlines_start = self.underlines_start;
                let mut underlines_end = underlines_start + 1;
                self.underlines_iter.next();
                while self
                    .underlines_iter
                    .next_if(|underline| (underline.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    underlines_end += 1;
                }
                self.underlines_start = underlines_end;
                Some(PrimitiveBatch::Underlines(
                    &self.underlines[underlines_start..underlines_end],
                ))
            }
            PrimitiveKind::MonochromeSprite => {
                let texture_id = self.monochrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.monochrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.monochrome_sprites_iter.next();
                while self
                    .monochrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.monochrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    sprites: &self.monochrome_sprites[sprites_start..sprites_end],
                })
            }
            PrimitiveKind::PolychromeSprite => {
                let texture_id = self.polychrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.polychrome_sprites_start;
                let mut sprites_end = self.polychrome_sprites_start + 1;
                self.polychrome_sprites_iter.next();
                while self
                    .polychrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.polychrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    sprites: &self.polychrome_sprites[sprites_start..sprites_end],
                })
            }
            PrimitiveKind::Surface => {
                let surfaces_start = self.surfaces_start;
                let mut surfaces_end = surfaces_start + 1;
                self.surfaces_iter.next();
                while self
                    .surfaces_iter
                    .next_if(|surface| (surface.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    surfaces_end += 1;
                }
                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(
                    &self.surfaces[surfaces_start..surfaces_end],
                ))
            }
        }
    }
}

#[derive(Debug)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveBatch<'a> {
    Shadows(&'a [Shadow]),
    Quads(&'a [Quad]),
    Paths(&'a [Path<ScaledPixels>]),
    Underlines(&'a [Underline]),
    MonochromeSprites {
        texture_id: AtlasTextureId,
        sprites: &'a [MonochromeSprite],
    },
    PolychromeSprites {
        texture_id: AtlasTextureId,
        sprites: &'a [PolychromeSprite],
    },
    Surfaces(&'a [PaintSurface]),
}

#[derive(Default, Debug, Clone)]
#[repr(C)]
pub(crate) struct Quad {
    pub order: DrawOrder,
    pub border_style: BorderStyle,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub background: Background,
    pub border_color: Hsla,
    pub corner_radii: Corners<ScaledPixels>,
    pub border_widths: Edges<ScaledPixels>,
}

impl From<Quad> for Primitive {
    fn from(quad: Quad) -> Self {
        Primitive::Quad(quad)
    }
}

#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Underline {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub thickness: ScaledPixels,
    pub wavy: u32,
}

impl From<Underline> for Primitive {
    fn from(underline: Underline) -> Self {
        Primitive::Underline(underline)
    }
}

#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Shadow {
    pub order: DrawOrder,
    pub blur_radius: ScaledPixels,
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
}

impl Shadow {
    /// Where the shaders draw it (`vs_shadow`): its bounds and the blur around them.
    fn drawn_area(&self) -> Bounds<ScaledPixels> {
        (self.bounds.dilate(self.blur_radius * 3.)).intersect(&self.content_mask.bounds)
    }
}

impl From<Shadow> for Primitive {
    fn from(shadow: Shadow) -> Self {
        Primitive::Shadow(shadow)
    }
}

/// The style of a border.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[repr(C)]
pub enum BorderStyle {
    /// A solid border.
    #[default]
    Solid = 0,
    /// A dashed border.
    Dashed = 1,
}

/// A data type representing a 2 dimensional transformation that can be applied to an element.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TransformationMatrix {
    /// 2x2 matrix containing rotation and scale,
    /// stored row-major
    pub rotation_scale: [[f32; 2]; 2],
    /// translation vector
    pub translation: [f32; 2],
}

impl Eq for TransformationMatrix {}

impl TransformationMatrix {
    /// The unit matrix, has no effect.
    pub fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    /// Move the origin by a given point
    pub fn translate(mut self, point: Point<ScaledPixels>) -> Self {
        self.compose(Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [point.x.0, point.y.0],
        })
    }

    /// Clockwise rotation in radians around the origin
    pub fn rotate(self, angle: Radians) -> Self {
        self.compose(Self {
            rotation_scale: [
                [angle.0.cos(), -angle.0.sin()],
                [angle.0.sin(), angle.0.cos()],
            ],
            translation: [0.0, 0.0],
        })
    }

    /// Scale around the origin
    pub fn scale(self, size: Size<f32>) -> Self {
        self.compose(Self {
            rotation_scale: [[size.width, 0.0], [0.0, size.height]],
            translation: [0.0, 0.0],
        })
    }

    /// Perform matrix multiplication with another transformation
    /// to produce a new transformation that is the result of
    /// applying both transformations: first, `other`, then `self`.
    #[inline]
    pub fn compose(self, other: TransformationMatrix) -> TransformationMatrix {
        if other == Self::unit() {
            return self;
        }
        // Perform matrix multiplication
        TransformationMatrix {
            rotation_scale: [
                [
                    self.rotation_scale[0][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][0],
                    self.rotation_scale[0][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][1],
                ],
                [
                    self.rotation_scale[1][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][0],
                    self.rotation_scale[1][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][1],
                ],
            ],
            translation: [
                self.translation[0]
                    + self.rotation_scale[0][0] * other.translation[0]
                    + self.rotation_scale[0][1] * other.translation[1],
                self.translation[1]
                    + self.rotation_scale[1][0] * other.translation[0]
                    + self.rotation_scale[1][1] * other.translation[1],
            ],
        }
    }

    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {
            for (k, input_cell) in input.iter().enumerate() {
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }
        }
        Point::new(output[0].into(), output[1].into())
    }
}

impl Default for TransformationMatrix {
    fn default() -> Self {
        Self::unit()
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct MonochromeSprite {
    pub order: DrawOrder,
    pub letter: u32, // 1 for a glyph, 0 for an icon
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub tile: AtlasTile,
    pub transformation: TransformationMatrix,
}

impl From<MonochromeSprite> for Primitive {
    fn from(sprite: MonochromeSprite) -> Self {
        Primitive::MonochromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct PolychromeSprite {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub grayscale: bool,
    pub opacity: f32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub tile: AtlasTile,
}

impl From<PolychromeSprite> for Primitive {
    fn from(sprite: PolychromeSprite) -> Self {
        Primitive::PolychromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PaintSurface {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    #[cfg(target_os = "macos")]
    pub image_buffer: core_video::pixel_buffer::CVPixelBuffer,
}

impl From<PaintSurface> for Primitive {
    fn from(surface: PaintSurface) -> Self {
        Primitive::Surface(surface)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PathId(pub(crate) usize);

/// A line made up of a series of vertices and control points.
#[derive(Clone, Debug)]
pub struct Path<P: Clone + Debug + Default + PartialEq> {
    pub(crate) id: PathId,
    pub(crate) order: DrawOrder,
    pub(crate) bounds: Bounds<P>,
    pub(crate) content_mask: ContentMask<P>,
    /// Shared by all the places and sizes it is painted at: they stand at `scale` times these, and then
    /// `shift` further on.
    vertices: Arc<Vec<PathVertex<f32>>>,
    scale: f32,
    shift: Point<f32>,
    pub(crate) color: Background,
    start: Point<P>,
    current: Point<P>,
    contour_count: usize,
}

impl Path<Pixels> {
    /// Create a new path with the given starting point.
    pub fn new(start: Point<Pixels>) -> Self {
        Self {
            id: PathId(0),
            order: DrawOrder::default(),
            vertices: Arc::default(),
            scale: 1.,
            shift: Point::default(),
            start,
            current: start,
            bounds: Bounds {
                origin: start,
                size: Default::default(),
            },
            content_mask: Default::default(),
            color: Default::default(),
            contour_count: 0,
        }
    }

    /// Clerse: filled by these triangles. `None` if one of them is.
    pub(crate) fn of_triangles(triangles: impl Iterator<Item = Option<[Point<Pixels>; 3]>>) -> Option<Self> {
        let mut vertices = Vec::with_capacity(3 * triangles.size_hint().0);
        for triangle in triangles {
            vertices.extend(triangle?.map(|corner| PathVertex {
                xy_position: corner.map(f32::from),
                st_position: point(0., 1.),
            }));
        }
        let first = vertices.first()?.xy_position;
        let (from, to) = (vertices.iter()).fold((first, first), |(from, to), v| {
            (from.min(&v.xy_position), to.max(&v.xy_position))
        });
        Some(Path {
            bounds: Bounds::from_corners(from.map(px), to.map(px)),
            vertices: Arc::new(vertices),
            ..Path::new(first.map(px))
        })
    }

    /// Clerse: the corners of its triangles, where they stand.
    pub fn corners(&self) -> impl Iterator<Item = Point<Pixels>> {
        let (scale, shift) = (self.scale, self.shift);
        (self.vertices.iter()).map(move |vertex| (vertex.xy_position * scale + shift).map(px))
    }

    /// Clerse: the same path `by` further on, for one that is cut into triangles once and painted
    /// in many places or frames. No triangle is copied.
    pub fn moved(&self, by: Point<Pixels>) -> Self {
        let mut path = self.clone();
        path.bounds.origin = path.bounds.origin + by;
        path.start = path.start + by;
        path.current = path.current + by;
        path.shift = path.shift + by.map(f32::from);
        path
    }

    /// Clerse: the same path `factor` times as large about (0, 0), for a shape of straight lines
    /// that is cut once and painted in many sizes. A curve would show the corners of its cut.
    pub fn resized(&self, factor: f32) -> Self {
        let mut path = self.clone();
        path.bounds = path.bounds.map(|v| v * factor);
        path.start = path.start * factor;
        path.current = path.current * factor;
        path.scale *= factor;
        path.shift = path.shift * factor;
        path
    }

    /// Scale this path by the given factor.
    pub fn scale(&self, factor: f32) -> Path<ScaledPixels> {
        Path {
            id: self.id,
            order: self.order,
            bounds: self.bounds.scale(factor),
            content_mask: self.content_mask.scale(factor),
            vertices: self.vertices.clone(),
            scale: self.scale * factor,
            shift: self.shift * factor,
            start: self.start.map(|start| start.scale(factor)),
            current: self.current.scale(factor),
            contour_count: self.contour_count,
            color: self.color,
        }
    }

    /// Move the start, current point to the given point.
    pub fn move_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        self.start = to;
        self.current = to;
    }

    /// Draw a straight line from the current point to the given point.
    pub fn line_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }
        self.current = to;
    }

    /// Draw a curve from the current point to the given point, using the given control point.
    pub fn curve_to(&mut self, to: Point<Pixels>, ctrl: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }

        self.push_triangle(
            (self.current, ctrl, to),
            (point(0., 0.), point(0.5, 0.), point(1., 1.)),
        );
        self.current = to;
    }

    /// Push a triangle to the Path.
    pub fn push_triangle(
        &mut self,
        xy: (Point<Pixels>, Point<Pixels>, Point<Pixels>),
        st: (Point<f32>, Point<f32>, Point<f32>),
    ) {
        self.bounds = self
            .bounds
            .union(&Bounds {
                origin: xy.0,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.1,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.2,
                size: Default::default(),
            });

        let (scale, shift) = (self.scale, self.shift);
        let vertices = Arc::make_mut(&mut self.vertices);
        if (scale, shift) != (1., Point::default()) {
            for vertex in vertices.iter_mut() {
                vertex.xy_position = vertex.xy_position * scale + shift;
            }
            (self.scale, self.shift) = (1., Point::default());
        }
        vertices.extend([(xy.0, st.0), (xy.1, st.1), (xy.2, st.2)].map(|(xy, st)| PathVertex {
            xy_position: xy.map(f32::from),
            st_position: st,
        }));
    }
}

impl<T> Path<T>
where
    T: Clone + Debug + Default + PartialEq + PartialOrd + Add<T, Output = T> + Sub<Output = T>,
{
    #[allow(unused)]
    pub(crate) fn clipped_bounds(&self) -> Bounds<T> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
}

impl Path<ScaledPixels> {
    pub(crate) fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Its vertices where it stands.
    pub(crate) fn placed_vertices(&self) -> impl Iterator<Item = PathVertex<ScaledPixels>> {
        let (scale, shift) = (self.scale, self.shift);
        self.vertices.iter().map(move |vertex| PathVertex {
            xy_position: (vertex.xy_position * scale + shift).map(ScaledPixels),
            st_position: vertex.st_position,
        })
    }

    /// Clerse: every pixel the path may colour. A pixel counts by its middle, so the soft pixels at
    /// an edge are lost where a path is cut at its own bounds; the mask cuts as it does elsewhere.
    pub(crate) fn drawn_area(&self) -> Bounds<ScaledPixels> {
        let corner = self.bounds.bottom_right();
        let from = self.bounds.origin.map(|v| v.floor());
        let whole = Bounds::from_corners(from, corner.map(|v| v.ceil()));
        whole.intersect(&self.content_mask.bounds)
    }
}

/// Clerse: areas that hold all of `paths`, which were painted into one picture, and do not overlap:
/// a pixel copied twice from there would show a see-through path twice as strong.
pub(crate) fn copied_areas(paths: &[Path<ScaledPixels>]) -> Vec<Bounds<ScaledPixels>> {
    let mut areas: Vec<Bounds<ScaledPixels>> = Vec::with_capacity(paths.len());
    for path in paths {
        let mut area = path.drawn_area();
        // What it joins with may reach over others.
        while let Some(i) = areas.iter().position(|other| other.intersects(&area)) {
            area = area.union(&areas.swap_remove(i));
        }
        areas.push(area);
    }
    areas
}

/// Clerse: batches of paths that are painted into one picture before any of them is copied from it.
/// Painting the picture means leaving the pass that draws the window, clearing a texture as large as
/// the window and resolving it, so batches that have no pixel in common share one.
pub(crate) struct PathPicture<'a> {
    pub(crate) paths: Vec<&'a [Path<ScaledPixels>]>,
    /// Per batch, what is copied where its turn comes ([`copied_areas`]).
    pub(crate) areas: Vec<Vec<Bounds<ScaledPixels>>>,
}

/// Clerse: the pictures that `batches` need, in drawing order; each has as many as it can take.
pub(crate) fn path_pictures<'a>(
    batches: impl Iterator<Item = &'a [Path<ScaledPixels>]>,
) -> Vec<PathPicture<'a>> {
    let mut pictures: Vec<PathPicture> = Vec::new();
    // The whole pixels of what the last picture has.
    let mut taken: Vec<Bounds<ScaledPixels>> = Vec::new();
    for paths in batches {
        let areas = copied_areas(paths);
        let pixels = areas.iter().map(|area| {
            let to = area.bottom_right().map(|v| v.ceil());
            Bounds::from_corners(area.origin.map(|v| v.floor()), to)
        });
        let pixels: Vec<_> = pixels.collect();
        let apart = |area: &Bounds<ScaledPixels>| !taken.iter().any(|other| other.intersects(area));
        match pictures.last_mut() {
            Some(picture) if pixels.iter().all(apart) => {
                picture.paths.push(paths);
                picture.areas.push(areas);
            }
            _ => {
                taken.clear();
                pictures.push(PathPicture {
                    paths: vec![paths],
                    areas: vec![areas],
                });
            }
        }
        taken.extend(pixels);
    }
    pictures
}

impl From<Path<ScaledPixels>> for Primitive {
    fn from(path: Path<ScaledPixels>) -> Self {
        Primitive::Path(path)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct PathVertex<P: Clone + Debug + Default + PartialEq> {
    pub(crate) xy_position: Point<P>,
    pub(crate) st_position: Point<f32>,
}

#[cfg(test)]
mod path_tests {
    use super::*;
    use crate::{ScaledPixels as Px, size};

    fn path(x: f32, y: f32, w: f32, h: f32, clip: f32) -> Path<Px> {
        let mut path = Path::new(point(crate::px(0.), crate::px(0.))).scale(1.);
        path.bounds = Bounds::new(point(Px(x), Px(y)), size(Px(w), Px(h)));
        path.content_mask.bounds = Bounds::new(point(Px(0.), Px(0.)), size(Px(clip), Px(clip)));
        path
    }

    #[test]
    fn a_path_shares_its_triangles_wherever_it_is_painted() {
        let at = |x: f32, y: f32| point(crate::px(x), crate::px(y));
        let mut path = Path::new(at(1., 1.));
        path.line_to(at(3., 1.));
        path.line_to(at(3., 2.));
        let corners = |p: &Path<Pixels>| -> Vec<_> {
            let placed = p.scale(2.);
            assert!(Arc::ptr_eq(&placed.vertices, &p.vertices));
            placed.placed_vertices().map(|v| (v.xy_position.x.0, v.xy_position.y.0)).collect()
        };
        assert_eq!(corners(&path), [(2., 2.), (6., 2.), (6., 4.)]);
        let mut other = path.resized(3.).moved(at(1., 0.));
        assert_eq!(corners(&other), [(8., 6.), (20., 6.), (20., 12.)]);
        // More of it is drawn from where it stands now; the first path has none of that.
        other.line_to(at(4., 9.));
        assert_eq!(corners(&other)[3..], [(8., 6.), (20., 12.), (8., 18.)]);
        assert_eq!(corners(&path).len(), 3);
    }

    #[test]
    fn a_path_reaches_to_whole_pixels_but_not_over_its_mask() {
        let area = |p: Path<Px>| {
            let (at, to) = (p.drawn_area().origin, p.drawn_area().bottom_right());
            [at.x.0, at.y.0, to.x.0, to.y.0]
        };
        assert_eq!(area(path(2.3, 4., 5.3, 2., 100.)), [2., 4., 8., 6.]);
        assert_eq!(area(path(2.3, 4.6, 5.3, 2., 7.5)), [2., 4., 7.5, 7.]);
    }

    #[test]
    fn no_pixel_is_copied_twice() {
        // Two that share a pixel column once rounded, one that only their union meets, one apart.
        let paths = [
            path(0.2, 0., 4.2, 10., 100.),
            path(3., 12., 3., 3., 100.),
            path(4.6, 0., 4., 14., 100.),
            path(20., 20., 5., 5., 100.),
        ];
        let areas = copied_areas(&paths);
        assert_eq!(areas.len(), 2);
        for path in &paths {
            let area = path.drawn_area();
            assert!(areas.iter().any(|a| area.is_contained_within(a)));
        }
        assert!(!areas[0].intersects(&areas[1]));
    }

    #[test]
    fn batches_of_paths_share_a_picture_unless_they_share_a_pixel() {
        let batches = [
            vec![path(0., 0., 10., 10., 100.), path(50., 0., 10., 10., 100.)],
            vec![path(20., 0., 10., 10., 100.)],
            // Its mask ends inside the pixel where the next one begins.
            vec![path(0., 20., 20., 10., 12.5)],
            vec![path(0., 40., 10.5, 10., 100.)],
            vec![path(10.6, 40., 5., 5., 100.)],
            vec![path(50., 5., 5., 5., 100.)],
        ];
        let pictures = path_pictures(batches.iter().map(Vec::as_slice));
        let shared: Vec<_> = pictures.iter().map(|p| p.paths.len()).collect();
        assert_eq!(shared, [4, 2]);
        for picture in &pictures {
            assert_eq!(picture.paths.len(), picture.areas.len());
            for (paths, areas) in picture.paths.iter().zip(&picture.areas) {
                assert_eq!(*areas, copied_areas(paths));
            }
        }
    }
}
