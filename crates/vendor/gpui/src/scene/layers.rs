//! Finished scenes placed inside another scene.
//!
//! A cached view is painted into a scene of its own. While nothing in the view changes, the scene
//! around it only says where that finished scene stands now, how it is clipped and how opaque it
//! is ([`Scene::insert_layer`]). [`Scene::finish`] then writes everything into one list per kind
//! of primitive, in drawing order, which is all the renderers see.
//!
//! The lists of a layer are sorted once, when it is finished, and cut into [`Run`]s of one draw
//! order. Merging sorts the runs and copies the primitives; it never compares two primitives, and
//! layers that do not overlap share their orders, so a hundred of them need no more draw calls
//! than one.

use super::{
    DrawOrder, MonochromeSprite, PaintSurface, Path, PathVertex, PolychromeSprite, Primitives,
    Quad, Scene, Shadow, Underline,
};
use crate::{Bounds, ContentMask, Point, ScaledPixels};
use std::rc::Rc;

/// A finished scene, and where it stands in the scene that holds it.
pub(crate) struct SceneLayer {
    scene: Rc<Scene>,
    offset: Point<ScaledPixels>,
    /// Set only when something in the layer reaches out of it.
    clip: Option<Bounds<ScaledPixels>>,
    opacity: f32,
    /// The draw order of the lowest primitive.
    order: DrawOrder,
}

/// Neighbours in a sorted list that have one draw order and, for sprites, one texture.
#[derive(Clone, Copy)]
pub(super) struct Run {
    order: DrawOrder,
    texture: u32,
    /// 0 is the scene's own list, `n` the list of its layer `n - 1`.
    source: u32,
    start: u32,
    end: u32,
}

/// The runs of a finished scene, per kind of primitive.
#[derive(Default)]
pub(super) struct Runs {
    shadows: Vec<Run>,
    quads: Vec<Run>,
    paths: Vec<Run>,
    underlines: Vec<Run>,
    monochrome_sprites: Vec<Run>,
    polychrome_sprites: Vec<Run>,
    surfaces: Vec<Run>,
}

impl Runs {
    /// The runs of `drawn`, in place of those before.
    pub(super) fn read(&mut self, drawn: &Primitives) {
        self.clear();
        push_runs(&drawn.shadows, &mut self.shadows);
        push_runs(&drawn.quads, &mut self.quads);
        push_runs(&drawn.paths, &mut self.paths);
        push_runs(&drawn.underlines, &mut self.underlines);
        push_runs(&drawn.monochrome_sprites, &mut self.monochrome_sprites);
        push_runs(&drawn.polychrome_sprites, &mut self.polychrome_sprites);
        push_runs(&drawn.surfaces, &mut self.surfaces);
    }

    pub(super) fn clear(&mut self) {
        self.shadows.clear();
        self.quads.clear();
        self.paths.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
    }
}

fn push_runs<P: Placed>(list: &[P], runs: &mut Vec<Run>) {
    let mut start = 0;
    for run in list.chunk_by(|a, b| (a.order(), a.texture()) == (b.order(), b.texture())) {
        let end = start + run.len() as u32;
        runs.push(Run {
            order: run[0].order(),
            texture: run[0].texture(),
            source: 0,
            start,
            end,
        });
        start = end;
    }
}

/// Buffers the merge keeps from frame to frame.
#[derive(Default)]
pub(super) struct MergeBuffers {
    runs: Vec<Run>,
    /// Vertex lists of paths that were drawn earlier.
    vertices: Vec<Vec<PathVertex<ScaledPixels>>>,
    /// How many vertex lists the last merge used.
    vertices_used: usize,
}

impl MergeBuffers {
    /// Keeps the vertex lists of `paths` for the next merge, but no more than the last one used.
    pub(super) fn recycle(&mut self, paths: &mut Vec<Path<ScaledPixels>>) {
        for path in paths.drain(..) {
            if self.vertices.len() < self.vertices_used {
                self.vertices.push(path.vertices);
            }
        }
    }
}

impl Scene {
    /// Draws a finished scene above everything inserted so far that it overlaps: moved by
    /// `offset`, cut to `clip` (in the coordinates of this scene) and faded by `opacity`. Returns
    /// how much later than in `scene` itself everything in it is drawn; `None` if none of it shows.
    pub fn insert_layer(
        &mut self,
        scene: Rc<Scene>,
        offset: Point<ScaledPixels>,
        clip: Bounds<ScaledPixels>,
        opacity: f32,
    ) -> Option<DrawOrder> {
        let reach = scene.reach? + offset;
        let blurred = scene.blurred_reach? + offset;
        let visible = reach.intersect(&clip);
        if visible.is_empty() || opacity <= 0. {
            return None;
        }
        let order = self
            .primitive_bounds
            .insert_span(visible, scene.primitive_bounds.max_order());
        self.add_reach(visible, blurred.intersect(&clip));
        self.layers.push(SceneLayer {
            clip: (!blurred.is_contained_within(&clip)).then_some(clip),
            scene,
            offset,
            opacity,
            order,
        });
        Some(order - 1)
    }

    /// Moves the painted primitives and those of the layers into `drawn`, in drawing order.
    pub(super) fn merge_layers(&mut self) {
        self.buffers.vertices_used = 0;
        macro_rules! merge {
            ($($list:ident),*) => {
                $(merge(
                    &mut self.painted.$list,
                    &mut self.drawn.$list,
                    &self.layers,
                    |scene| (&scene.drawn.$list, &scene.runs.$list),
                    &mut self.buffers,
                );)*
            };
        }
        merge!(
            shadows,
            quads,
            paths,
            underlines,
            monochrome_sprites,
            polychrome_sprites,
            surfaces
        );
    }
}

fn merge<P: Placed>(
    painted: &mut Vec<P>,
    drawn: &mut Vec<P>,
    layers: &[SceneLayer],
    of: fn(&Scene) -> (&Vec<P>, &Vec<Run>),
    buffers: &mut MergeBuffers,
) {
    if layers.iter().all(|layer| of(&layer.scene).0.is_empty()) {
        std::mem::swap(painted, drawn);
        return;
    }
    let mut runs = std::mem::take(&mut buffers.runs);
    runs.clear();
    push_runs(painted, &mut runs);
    let mut len = painted.len();
    for (ix, layer) in layers.iter().enumerate() {
        let (list, layer_runs) = of(&layer.scene);
        len += list.len();
        runs.extend(layer_runs.iter().map(|run| Run {
            order: layer.order + run.order - 1,
            source: ix as u32 + 1,
            ..*run
        }));
    }
    runs.sort_unstable_by_key(|run| (run.order, run.texture, run.source, run.start));

    drawn.reserve(len);
    let mut painted = painted.drain(..);
    for run in &runs {
        if run.source == 0 {
            drawn.extend(painted.by_ref().take((run.end - run.start) as usize));
            continue;
        }
        let layer = &layers[run.source as usize - 1];
        let list = &of(&layer.scene).0[run.start as usize..run.end as usize];
        drawn.extend(
            list.iter()
                .filter_map(|primitive| primitive.placed(layer, run.order, buffers)),
        );
    }
    drop(painted);
    buffers.runs = runs;
}

impl SceneLayer {
    /// The mask of a primitive that now stands at `bounds`; `None` if the clip hides all of it.
    fn mask(
        &self,
        mask: &ContentMask<ScaledPixels>,
        bounds: &Bounds<ScaledPixels>,
    ) -> Option<ContentMask<ScaledPixels>> {
        let mut mask = mask.bounds + self.offset;
        if let Some(clip) = &self.clip {
            mask = mask.intersect(clip);
            if mask.intersect(bounds).is_empty() {
                return None;
            }
        }
        Some(ContentMask { bounds: mask })
    }
}

/// A primitive that can be drawn as part of a layer.
pub(super) trait Placed: Sized {
    fn order(&self) -> DrawOrder;

    /// Sprites of one texture are drawn together.
    fn texture(&self) -> u32 {
        0
    }

    /// A copy where the layer stands, or `None` if the layer's clip hides it.
    fn placed(
        &self,
        layer: &SceneLayer,
        order: DrawOrder,
        buffers: &mut MergeBuffers,
    ) -> Option<Self>;
}

impl Placed for Shadow {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn placed(&self, layer: &SceneLayer, order: DrawOrder, _: &mut MergeBuffers) -> Option<Self> {
        let bounds = self.bounds + layer.offset;
        Some(Shadow {
            order,
            bounds,
            content_mask: layer.mask(&self.content_mask, &bounds)?,
            color: self.color.opacity(layer.opacity),
            ..self.clone()
        })
    }
}

impl Placed for Quad {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn placed(&self, layer: &SceneLayer, order: DrawOrder, _: &mut MergeBuffers) -> Option<Self> {
        let bounds = self.bounds + layer.offset;
        Some(Quad {
            order,
            bounds,
            content_mask: layer.mask(&self.content_mask, &bounds)?,
            background: self.background.opacity(layer.opacity),
            border_color: self.border_color.opacity(layer.opacity),
            ..self.clone()
        })
    }
}

impl Placed for Path<ScaledPixels> {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn placed(
        &self,
        layer: &SceneLayer,
        order: DrawOrder,
        buffers: &mut MergeBuffers,
    ) -> Option<Self> {
        let bounds = self.bounds + layer.offset;
        let content_mask = layer.mask(&self.content_mask, &bounds)?;
        buffers.vertices_used += 1;
        let mut vertices = buffers.vertices.pop().unwrap_or_default();
        vertices.clear();
        vertices.extend(self.vertices.iter().map(|vertex| PathVertex {
            xy_position: vertex.xy_position + layer.offset,
            st_position: vertex.st_position,
            content_mask: content_mask.clone(),
        }));
        Some(Path {
            id: self.id,
            order,
            bounds,
            content_mask,
            vertices,
            color: self.color.opacity(layer.opacity),
            start: self.start + layer.offset,
            current: self.current + layer.offset,
            contour_count: self.contour_count,
        })
    }
}

impl Placed for Underline {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn placed(&self, layer: &SceneLayer, order: DrawOrder, _: &mut MergeBuffers) -> Option<Self> {
        let bounds = self.bounds + layer.offset;
        Some(Underline {
            order,
            bounds,
            content_mask: layer.mask(&self.content_mask, &bounds)?,
            color: self.color.opacity(layer.opacity),
            ..self.clone()
        })
    }
}

impl Placed for MonochromeSprite {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn texture(&self) -> u32 {
        self.tile.texture_id.index
    }

    fn placed(&self, layer: &SceneLayer, order: DrawOrder, _: &mut MergeBuffers) -> Option<Self> {
        let bounds = self.bounds + layer.offset;
        // The transformation works on window coordinates, `p -> R p + t`. For the moved sprite to
        // land `offset` further on, `t` has to grow by `offset - R offset`.
        let mut transformation = self.transformation;
        let [[a, b], [c, d]] = transformation.rotation_scale;
        let (x, y) = (layer.offset.x.0, layer.offset.y.0);
        transformation.translation[0] += x - (a * x + b * y);
        transformation.translation[1] += y - (c * x + d * y);
        Some(MonochromeSprite {
            order,
            bounds,
            content_mask: layer.mask(&self.content_mask, &bounds)?,
            color: self.color.opacity(layer.opacity),
            transformation,
            ..self.clone()
        })
    }
}

impl Placed for PolychromeSprite {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn texture(&self) -> u32 {
        self.tile.texture_id.index
    }

    fn placed(&self, layer: &SceneLayer, order: DrawOrder, _: &mut MergeBuffers) -> Option<Self> {
        let bounds = self.bounds + layer.offset;
        Some(PolychromeSprite {
            order,
            bounds,
            content_mask: layer.mask(&self.content_mask, &bounds)?,
            opacity: self.opacity * layer.opacity,
            ..self.clone()
        })
    }
}

impl Placed for PaintSurface {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn placed(&self, layer: &SceneLayer, order: DrawOrder, _: &mut MergeBuffers) -> Option<Self> {
        let bounds = self.bounds + layer.offset;
        Some(PaintSurface {
            order,
            bounds,
            content_mask: layer.mask(&self.content_mask, &bounds)?,
            ..self.clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Background, bounds, hsla, point, size};

    fn px(v: f32) -> ScaledPixels {
        ScaledPixels(v)
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<ScaledPixels> {
        bounds(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn quad(x: f32, y: f32, hue: f32) -> Quad {
        Quad {
            bounds: rect(x, y, 10., 10.),
            content_mask: ContentMask {
                bounds: rect(-1000., -1000., 4000., 4000.),
            },
            background: Background::from(hsla(hue, 1., 0.5, 1.)),
            ..Quad::default()
        }
    }

    fn underline(x: f32, y: f32) -> Underline {
        Underline {
            order: 0,
            pad: 0,
            bounds: rect(x, y, 10., 2.),
            content_mask: ContentMask {
                bounds: rect(-1000., -1000., 4000., 4000.),
            },
            color: hsla(0., 0., 0., 1.),
            thickness: px(1.),
            wavy: 0,
        }
    }

    /// Two quads on top of each other with a line on the upper one.
    fn finished() -> Rc<Scene> {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(0., 0., 0.1));
        scene.insert_primitive(quad(5., 5., 0.2));
        scene.insert_primitive(underline(6., 7.));
        scene.finish_layer();
        Rc::new(scene)
    }

    const ALL: Bounds<ScaledPixels> = Bounds {
        origin: Point {
            x: ScaledPixels(0.),
            y: ScaledPixels(0.),
        },
        size: crate::Size {
            width: ScaledPixels(500.),
            height: ScaledPixels(500.),
        },
    };

    /// A shadow is drawn beyond its bounds, so a layer may need its clip though all bounds in it
    /// lie within that.
    #[test]
    fn the_blur_of_a_shadow_ends_at_the_clip() {
        let mut scene = Scene::default();
        scene.insert_primitive(Shadow {
            order: 0,
            blur_radius: px(10.),
            bounds: rect(5., 100., 50., 50.),
            corner_radii: Default::default(),
            content_mask: ContentMask {
                bounds: rect(-1000., -1000., 4000., 4000.),
            },
            color: hsla(0., 0., 0., 1.),
        });
        scene.finish_layer();
        let scene = Rc::new(scene);
        // At the edge, and in the middle, where nothing has to be cut.
        for (offset, cut) in [(0., true), (200., false)] {
            let mut around = Scene::default();
            around.insert_layer(scene.clone(), point(px(offset), px(0.)), ALL, 1.);
            around.finish();
            let mask = around.drawn.shadows[0].content_mask.bounds;
            assert_eq!(mask == ALL, cut, "{offset}: {mask:?}");
        }
    }

    fn at(q: &Quad) -> (f32, f32, u32) {
        (q.bounds.origin.x.0, q.bounds.origin.y.0, q.order)
    }

    #[test]
    fn a_layer_is_drawn_between_what_is_under_and_over_it() {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(102., 102., 0.5));
        scene.insert_layer(finished(), point(px(100.), px(100.)), ALL, 1.);
        scene.insert_primitive(quad(106., 106., 0.6));
        scene.finish();
        let quads: Vec<_> = scene.drawn.quads.iter().map(at).collect();
        assert_eq!(
            quads,
            [
                (102., 102., 1),
                (100., 100., 2),
                (105., 105., 3),
                (106., 106., 5)
            ]
        );
        assert_eq!(scene.drawn.underlines[0].order, 4);
        assert_eq!(scene.drawn.underlines[0].bounds, rect(106., 107., 10., 2.));
        assert_eq!(scene.len(), 5);
    }

    #[test]
    fn layers_side_by_side_share_their_batches() {
        let batches = |count: usize| {
            let mut scene = Scene::default();
            let layer = finished();
            for ix in 0..count {
                scene.insert_layer(layer.clone(), point(px(20. * ix as f32), px(0.)), ALL, 1.);
            }
            scene.finish();
            assert_eq!(scene.len(), 3 * count);
            scene.batches().count()
        };
        assert_eq!(batches(1), 2);
        assert_eq!(batches(20), 2);
    }

    #[test]
    fn the_clip_cuts_and_drops() {
        let mut scene = Scene::default();
        let clip = rect(0., 0., 104., 500.);
        scene.insert_layer(finished(), point(px(100.), px(0.)), clip, 1.);
        // Nothing of this one is visible.
        scene.insert_layer(finished(), point(px(200.), px(0.)), clip, 1.);
        scene.finish();
        assert_eq!(scene.len(), 1);
        let quad = &scene.drawn.quads[0];
        assert_eq!(quad.bounds, rect(100., 0., 10., 10.));
        assert_eq!(quad.content_mask.bounds.right(), px(104.));
    }

    #[test]
    fn opacity_reaches_every_color() {
        let mut scene = Scene::default();
        scene.insert_layer(finished(), Point::default(), ALL, 0.5);
        scene.insert_layer(finished(), point(px(50.), px(0.)), ALL, 0.);
        scene.finish();
        assert_eq!(scene.len(), 3, "a layer nobody can see is left out");
        assert_eq!(scene.drawn.quads[0].background.solid.a, 0.5);
        assert_eq!(scene.drawn.underlines[0].color.a, 0.5);
    }

    #[test]
    fn a_layer_in_a_layer_moves_with_it() {
        let mut middle = Scene::default();
        middle.insert_primitive(quad(1., 1., 0.3));
        middle.insert_layer(finished(), point(px(2.), px(2.)), ALL, 1.);
        middle.finish_layer();
        let mut scene = Scene::default();
        scene.insert_layer(Rc::new(middle), point(px(30.), px(0.)), ALL, 1.);
        scene.finish();
        let quads: Vec<_> = scene.drawn.quads.iter().map(at).collect();
        assert_eq!(quads, [(31., 1., 1), (32., 2., 2), (37., 7., 3)]);
    }

    #[test]
    fn a_rotated_sprite_turns_around_its_moved_center() {
        let turned = crate::TransformationMatrix::unit()
            .translate(point(px(20.), px(10.)))
            .rotate(crate::radians(1.))
            .translate(point(px(-20.), px(-10.)));
        let sprite = MonochromeSprite {
            order: 1,
            pad: 0,
            bounds: rect(15., 5., 10., 10.),
            content_mask: ContentMask { bounds: ALL },
            color: hsla(0., 0., 0., 1.),
            tile: crate::AtlasTile {
                texture_id: crate::AtlasTextureId {
                    index: 0,
                    kind: crate::AtlasTextureKind::Monochrome,
                },
                tile_id: crate::TileId(0),
                padding: 0,
                bounds: Default::default(),
            },
            transformation: turned,
        };
        let mut layer = Scene::default();
        layer.insert_primitive(sprite);
        layer.finish_layer();
        let mut scene = Scene::default();
        scene.insert_layer(Rc::new(layer), point(px(7.), px(-3.)), ALL, 1.);
        scene.finish();
        let moved = scene.drawn.monochrome_sprites[0].transformation;
        let corner = turned.apply(point(crate::px(15.), crate::px(5.)));
        let moved_corner = moved.apply(point(crate::px(22.), crate::px(2.)));
        assert!((moved_corner.x - corner.x - crate::px(7.)).abs() < crate::px(0.001));
        assert!((moved_corner.y - corner.y + crate::px(3.)).abs() < crate::px(0.001));
    }

    #[test]
    fn vertex_lists_are_used_again() {
        let mut path = crate::Path::new(point(crate::px(0.), crate::px(0.)));
        path.line_to(point(crate::px(10.), crate::px(0.)));
        path.line_to(point(crate::px(10.), crate::px(10.)));
        let mut layer = Scene::default();
        let mut path = path.scale(1.);
        path.content_mask = ContentMask { bounds: ALL };
        layer.insert_primitive(path);
        layer.finish_layer();
        let layer = Rc::new(layer);
        let mut scene = Scene::default();
        let mut frame = |x: f32| {
            scene.clear();
            scene.insert_layer(layer.clone(), point(px(x), px(0.)), ALL, 1.);
            scene.finish();
            let path = &scene.drawn.paths[0];
            assert_eq!(path.vertices[2].xy_position.x, px(10. + x));
            path.vertices.as_ptr()
        };
        assert_eq!(frame(1.), frame(2.));
    }
}
