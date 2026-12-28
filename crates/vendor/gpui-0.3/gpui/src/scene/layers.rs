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
    DrawOrder, MonochromeSprite, PaintNativeView, PaintSurface, PaintedPath, PolychromeSprite, Quad,
    Scene, Shadow, SpriteAnimation, SpriteAnimationId, SubpixelSprite, TransformationMatrix,
    Underline,
};
use crate::{Bounds, ContentMask, Point, ScaledPixels, point, size};
use std::rc::Rc;

/// A finished scene, and where it stands in the scene that holds it.
pub(crate) struct SceneLayer {
    scene: Rc<Scene>,
    stands: Standing,
    /// The draw order of the lowest primitive.
    order: DrawOrder,
}

/// How the primitives of a layer are drawn in the scene that holds it.
pub(super) struct Standing {
    place: ScenePlace,
    /// Set only when something in the layer reaches out of it.
    clip: Option<Bounds<ScaledPixels>>,
    opacity: f32,
    /// Where its shadows are drawn with it, if not everywhere ([`Scene::drop_shadows`]).
    shadows_in: Option<Bounds<ScaledPixels>>,
    /// How many animations of sprites come before its own.
    animations: u32,
}

/// Where a finished scene is drawn: what it has at `p` is at `p * scale + offset`.
#[derive(Clone, Copy)]
pub(crate) struct ScenePlace {
    pub offset: Point<ScaledPixels>,
    pub scale: f32,
    /// How wide a line of 1 px is, which has that width at every scale.
    pub hairline: ScaledPixels,
    /// Box edges go to the nearest whole pixel: a box is sharp, though the layout it is from was
    /// not rounded.
    pub snaps: bool,
}

impl From<Point<ScaledPixels>> for ScenePlace {
    fn from(offset: Point<ScaledPixels>) -> Self {
        ScenePlace {
            offset,
            scale: 1.,
            hairline: ScaledPixels(1.),
            snaps: false,
        }
    }
}

impl ScenePlace {
    fn point(&self, p: Point<ScaledPixels>) -> Point<ScaledPixels> {
        if self.scale == 1. {
            return p + self.offset;
        }
        p.map(|v| v * self.scale) + self.offset
    }

    fn bounds(&self, b: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        Bounds {
            origin: self.point(b.origin),
            size: b.size.map(|v| v * self.scale),
        }
    }

    /// As [`Self::bounds`], for a box: two that touch still do, and a line of 1 px keeps its width.
    pub fn snapped(&self, b: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        if self.scale == 1. && !self.snaps {
            return b + self.offset;
        }
        let side = |from: ScaledPixels, length: ScaledPixels, offset: ScaledPixels| {
            let start = from.0 * self.scale + offset.0;
            let long = length.0 * self.scale;
            let thin = self.is_hairline(length);
            if !self.snaps {
                let kept = if thin { length.0 } else { long };
                return (ScaledPixels(start + (long - kept) / 2.), ScaledPixels(kept));
            }
            if thin {
                let whole = length.0.floor().max(1.);
                return (ScaledPixels(nearest(start + (long - whole) / 2.)), ScaledPixels(whole));
            }
            let whole = (nearest(start + long) - nearest(start)).max(length.0.min(1.));
            (ScaledPixels(nearest(start)), ScaledPixels(whole))
        };
        let (x, width) = side(b.origin.x, b.size.width, self.offset.x);
        let (y, height) = side(b.origin.y, b.size.height, self.offset.y);
        Bounds {
            origin: point(x, y),
            size: size(width, height),
        }
    }

    /// What anything within `b` is drawn within.
    fn reach(&self, b: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        let reach = self.snapped(b);
        if self.scale == 1. && !self.snaps {
            return reach;
        }
        Bounds::from_corners(
            reach.origin.map(|v| v.floor()),
            reach.bottom_right().map(|v| v.ceil()),
        )
    }

    fn animation(&self, animation: &SpriteAnimation, opacity: f32) -> SpriteAnimation {
        let was = animation.scale_factor;
        let center = animation.center.scale(was);
        let scale_factor = was * self.scale;
        SpriteAnimation {
            center: self.point(center).map(|v| crate::px(v.0 / scale_factor)),
            scale_factor,
            base_color: animation.base_color.opacity(opacity),
            ..*animation
        }
    }

    /// The transformation works on window coordinates, `p -> R p + t`. What it gave at `p` has to be
    /// at `s p + o` now, so `t` becomes `s t + o - R o`.
    fn transformation(&self, matrix: &mut TransformationMatrix) {
        let [[a, b], [c, d]] = matrix.rotation_scale;
        let (x, y) = (self.offset.x.0, self.offset.y.0);
        let [t_x, t_y] = matrix.translation.map(|t| t * self.scale);
        matrix.translation = [t_x + x - (a * x + b * y), t_y + y - (c * x + d * y)];
    }

    fn is_hairline(&self, thickness: ScaledPixels) -> bool {
        (thickness.0 - self.hairline.0).abs() < 0.001
    }

    fn thickness(&self, thickness: ScaledPixels) -> ScaledPixels {
        if self.is_hairline(thickness) {
            return thickness;
        }
        thickness * self.scale
    }

    fn shadow(&self, shadow: &Shadow) -> Shadow {
        Shadow {
            bounds: self.bounds(shadow.bounds),
            content_mask: ContentMask {
                bounds: self.snapped(shadow.content_mask.bounds),
            },
            blur_radius: shadow.blur_radius * self.scale,
            corner_radii: shadow.corner_radii.map(|r| *r * self.scale),
            shape_bounds: self.bounds(shadow.shape_bounds),
            shape_corner_radii: shadow.shape_corner_radii.map(|r| *r * self.scale),
            ..*shadow
        }
    }
}

/// The whole pixel an edge at `v` is drawn at. Two boxes that share an edge have it worked out on two
/// ways, which differ in the last bits; so the limit is a little under the half.
fn nearest(v: f32) -> f32 {
    (v + 0.5 + 1. / 64.).floor()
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

/// Runs `$do!` with the names of the lists of a scene, one per kind of primitive.
macro_rules! each_list {
    ($do:ident) => {
        $do!(
            shadows,
            quads,
            paths,
            underlines,
            monochrome_sprites,
            subpixel_sprites,
            polychrome_sprites,
            surfaces,
            native_views
        )
    };
}

/// How many kinds of primitives there are.
const KINDS: usize = 9;

/// The runs of a finished scene, per kind of primitive.
#[derive(Default)]
pub(super) struct Runs {
    shadows: Vec<Run>,
    quads: Vec<Run>,
    paths: Vec<Run>,
    underlines: Vec<Run>,
    monochrome_sprites: Vec<Run>,
    subpixel_sprites: Vec<Run>,
    polychrome_sprites: Vec<Run>,
    surfaces: Vec<Run>,
    native_views: Vec<Run>,
}

/// Room for the primitives a scene painted itself while they are merged with those of its layers.
#[derive(Default)]
pub(super) struct Lists {
    shadows: Vec<Shadow>,
    quads: Vec<Quad>,
    paths: Vec<PaintedPath>,
    underlines: Vec<Underline>,
    monochrome_sprites: Vec<MonochromeSprite>,
    subpixel_sprites: Vec<SubpixelSprite>,
    polychrome_sprites: Vec<PolychromeSprite>,
    surfaces: Vec<PaintSurface>,
    native_views: Vec<PaintNativeView>,
}

impl Runs {
    /// The runs of the finished `scene`, in place of those before.
    pub(super) fn read(&mut self, scene: &Scene) {
        self.clear();
        macro_rules! read {
            ($($list:ident),*) => {
                $(push_runs(&scene.$list, &mut self.$list);)*
            };
        }
        each_list!(read);
    }

    pub(super) fn clear(&mut self) {
        macro_rules! clear {
            ($($list:ident),*) => {
                $(self.$list.clear();)*
            };
        }
        each_list!(clear);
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

impl Scene {
    /// Draws a finished scene above everything inserted so far that it overlaps: at `place`,
    /// cut to `clip` (in the coordinates of this scene) and faded by `opacity`. Returns
    /// how much later than in `scene` itself everything in it is drawn; `None` if none of it shows.
    pub(crate) fn insert_layer(
        &mut self,
        scene: Rc<Scene>,
        place: impl Into<ScenePlace>,
        clip: Bounds<ScaledPixels>,
        opacity: f32,
    ) -> Option<DrawOrder> {
        let place = place.into();
        let reach = place.reach(scene.reach?);
        let blurred = place.reach(scene.blurred_reach?);
        let visible = reach.intersect(&clip);
        if visible.is_empty() || opacity <= 0. {
            return None;
        }
        self.flush_open_layers();
        let order = self.primitive_bounds.insert_span(visible, scene.top);
        self.top = self.top.max(order + scene.top - 1);
        let drawn = blurred.intersect(&clip);
        self.add_reach(visible, drawn);
        let mut layer = SceneLayer {
            scene,
            stands: Standing {
                place,
                clip: (!within(&blurred, &clip)).then_some(clip),
                opacity,
                shadows_in: None,
                animations: 0,
            },
            order,
        };
        self.drop_shadows(&mut layer, visible, drawn);
        self.painted_native_views
            .extend_from_slice(&layer.scene.painted_native_views);
        self.placed.push(layer);
        Some(order - 1)
    }

    /// The blur of a shadow reaches further than the box a layer has its place in the order by
    /// (`visible`; `drawn` with the blur). Beside the box the shadow has to be over what was drawn
    /// before and under what comes later. Were the blur part of the box, no two windows near each
    /// other could share a draw call; so where the shadow falls on something above it, that piece
    /// alone is drawn later.
    ///
    /// In one order shadows are drawn first. So a shadow of order `n` has its place in the tree as
    /// `n - 1`: what comes later can be of order `n`, as the layer's neighbour mostly is.
    fn drop_shadows(
        &mut self,
        layer: &mut SceneLayer,
        visible: Bounds<ScaledPixels>,
        drawn: Bounds<ScaledPixels>,
    ) {
        let scene = layer.scene.clone();
        let cast = &scene.shadows;
        let Standing { place, opacity, .. } = layer.stands;
        // A pixel more than the box: the outline of a path is drawn up to there, and is the layer's.
        let around = visible.dilate(ScaledPixels(1.));
        if within(&drawn, &around) {
            return;
        }
        let (from, to) = (around.origin, around.bottom_right());
        // What is left for the layer itself. It stays a box, as whole sides are cut off.
        let mut rest = drawn;
        for side in 0..4 {
            let (start, end) = (rest.origin, rest.bottom_right());
            let (strip, left) = match side {
                0 => (
                    Bounds::from_corners(start, point(from.x, end.y)),
                    Bounds::from_corners(point(from.x, start.y), end),
                ),
                1 => (
                    Bounds::from_corners(point(to.x, start.y), end),
                    Bounds::from_corners(start, point(to.x, end.y)),
                ),
                2 => (
                    Bounds::from_corners(start, point(end.x, from.y)),
                    Bounds::from_corners(point(start.x, from.y), end),
                ),
                _ => (
                    Bounds::from_corners(point(start.x, to.y), end),
                    Bounds::from_corners(start, point(end.x, to.y)),
                ),
            };
            let shadows = |piece: Bounds<ScaledPixels>| {
                (cast.iter().map(move |s| place.shadow(s)))
                    .filter(move |s| !s.drawn_area().intersect(&piece).is_empty())
            };
            let own = |s: Shadow| layer.order + s.order - 1;
            let Some(top) = shadows(strip).map(own).max() else {
                continue;
            };
            let low = shadows(strip).map(own).min().unwrap_or(top);
            if self.primitive_bounds.max_order_in(&strip) < low {
                self.primitive_bounds.insert_at(strip, top - 1);
                continue;
            }
            // The corners apart if they lie on more than the middle does: they reach over the
            // neighbours of neighbours, and what is drawn beside the layer next need not be above those.
            let (a, b) = (strip.origin, strip.bottom_right());
            let mut pieces = if side < 2 {
                let (y0, y1) = (from.y.max(a.y), to.y.min(b.y));
                [
                    Bounds::from_corners(a, point(b.x, y0)),
                    Bounds::from_corners(point(a.x, y0), point(b.x, y1)),
                    Bounds::from_corners(point(a.x, y1), b),
                ]
            } else {
                let (x0, x1) = (from.x.max(a.x), to.x.min(b.x));
                [
                    Bounds::from_corners(a, point(x0, b.y)),
                    Bounds::from_corners(point(x0, a.y), point(x1, b.y)),
                    Bounds::from_corners(point(x1, a.y), b),
                ]
            };
            let tree = &mut self.primitive_bounds;
            for corner in [0, 2] {
                if tree.max_order_in(&pieces[corner]) <= tree.max_order_in(&pieces[1]) {
                    pieces[1] = pieces[1].union(&pieces[corner]);
                    pieces[corner] = Bounds::default();
                }
            }
            for piece in pieces {
                if shadows(piece).next().is_none() {
                    continue;
                }
                let under = self.primitive_bounds.max_order_in(&piece);
                self.primitive_bounds.insert_at(piece, under);
                self.top = self.top.max(under + 1);
                self.shadows.extend(shadows(piece).map(|s| Shadow {
                    order: under + 1,
                    content_mask: ContentMask {
                        bounds: s.content_mask.bounds.intersect(&piece),
                    },
                    color: s.color.opacity(opacity),
                    ..s
                }));
            }
            rest = left;
        }
        layer.stands.shadows_in = (rest != drawn).then_some(rest);
    }

    /// Puts what was painted since `from` ([`Self::painted_so_far`]) at `place`, cut to `clip`.
    pub(crate) fn place_painted(
        &mut self,
        from: [usize; KINDS],
        place: ScenePlace,
        clip: Bounds<ScaledPixels>,
    ) {
        let at = Standing {
            place,
            clip: Some(clip),
            opacity: 1.,
            shadows_in: None,
            animations: 0,
        };
        let mut from = from.into_iter();
        macro_rules! place {
            ($($list:ident),*) => {
                $(place_from(&mut self.$list, from.next().unwrap_or(0), &at, None);)*
            };
        }
        each_list!(place);
    }

    /// How many primitives of each kind are painted.
    pub(crate) fn painted_so_far(&self) -> [usize; KINDS] {
        macro_rules! count {
            ($($list:ident),*) => {
                [$(self.$list.len()),*]
            };
        }
        each_list!(count)
    }

    /// Takes over what was painted into places of this scene in `other`.
    pub(crate) fn take_painted(&mut self, other: &mut Scene) {
        macro_rules! take {
            ($($list:ident),*) => {
                $(self.$list.append(&mut other.$list);)*
            };
        }
        each_list!(take);
    }

    /// Merges the layers' primitives into the sorted ones painted here.
    pub(super) fn merge_layers(&mut self) {
        let mut placed = std::mem::take(&mut self.placed);
        for layer in &mut placed {
            layer.stands.animations = self.animations.len() as u32;
            let (place, opacity) = (layer.stands.place, layer.stands.opacity);
            self.animations.extend(
                (layer.scene.animations.iter()).map(|a| place.animation(a, opacity)),
            );
        }
        macro_rules! merge {
            ($($list:ident),*) => {
                $(merge(
                    &mut self.$list,
                    &mut self.spare.$list,
                    &placed,
                    |scene| (&scene.$list, &scene.runs.$list),
                    &mut self.merged,
                );)*
            };
        }
        each_list!(merge);
        placed.clear();
        self.placed = placed;
    }
}

fn merge<P: Placed>(
    drawn: &mut Vec<P>,
    painted: &mut Vec<P>,
    layers: &[SceneLayer],
    of: fn(&Scene) -> (&Vec<P>, &Vec<Run>),
    runs: &mut Vec<Run>,
) {
    if layers.iter().all(|layer| of(&layer.scene).0.is_empty()) {
        return;
    }
    std::mem::swap(painted, drawn);
    runs.clear();
    push_runs(painted, runs);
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
    for run in runs.iter() {
        if run.source == 0 {
            drawn.extend(painted.by_ref().take((run.end - run.start) as usize));
            continue;
        }
        let layer = &layers[run.source as usize - 1];
        let list = &of(&layer.scene).0[run.start as usize..run.end as usize];
        // Copied in one go, then moved where they are.
        let start = drawn.len();
        drawn.extend_from_slice(list);
        place_from(drawn, start, &layer.stands, Some(run.order));
    }
}

/// Puts what is in `list` from `start` on where `at` says, in the `order` given or its own, and drops
/// what the clip hides.
fn place_from<P: Placed>(
    list: &mut Vec<P>,
    start: usize,
    at: &Standing,
    order: Option<DrawOrder>,
) {
    let mut kept = start;
    for ix in start..list.len() {
        let order = order.unwrap_or_else(|| list[ix].order());
        if list[ix].place(at, order) {
            if kept < ix {
                list.swap(kept, ix);
            }
            kept += 1;
        }
    }
    list.truncate(kept);
}

impl Standing {
    /// Moves the mask of a primitive that now stands at `bounds`, and cuts it to the clip; `false` if
    /// that hides all of it.
    fn cut(&self, mask: &mut ContentMask<ScaledPixels>, bounds: &Bounds<ScaledPixels>) -> bool {
        mask.bounds = self.place.snapped(mask.bounds);
        let Some(clip) = &self.clip else {
            return true;
        };
        mask.bounds = mask.bounds.intersect(clip);
        !mask.bounds.intersect(bounds).is_empty()
    }
}

/// A primitive that can be drawn as part of a layer.
pub(super) trait Placed: Clone {
    fn order(&self) -> DrawOrder;

    /// Sprites of one texture are drawn together.
    fn texture(&self) -> u32 {
        0
    }

    /// Puts a copy of one in the layer where the layer stands; `false` if its clip hides it.
    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool;
}

/// Edges may touch, which [`Bounds::is_contained_within`] does not take: a box is not within itself there.
fn within(inner: &Bounds<ScaledPixels>, outer: &Bounds<ScaledPixels>) -> bool {
    inner.intersect(outer) == *inner
}

impl Placed for Shadow {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        self.bounds = at.place.bounds(self.bounds);
        self.shape_bounds = at.place.bounds(self.shape_bounds);
        self.blur_radius = self.blur_radius * at.place.scale;
        self.corner_radii = self.corner_radii.map(|r| *r * at.place.scale);
        self.shape_corner_radii = self.shape_corner_radii.map(|r| *r * at.place.scale);
        if at.opacity < 1. {
            self.color = self.color.opacity(at.opacity);
        }
        let shows = at.cut(&mut self.content_mask, &self.bounds);
        if let Some(rest) = &at.shadows_in {
            self.content_mask.bounds = self.content_mask.bounds.intersect(rest);
        }
        shows
    }
}

impl Placed for Quad {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        self.bounds = at.place.snapped(self.bounds);
        self.corner_radii = self.corner_radii.map(|r| *r * at.place.scale);
        self.border_widths = self.border_widths.map(|w| at.place.thickness(*w));
        if at.opacity < 1. {
            self.background = self.background.opacity(at.opacity);
            self.border_color = self.border_color.opacity(at.opacity);
        }
        at.cut(&mut self.content_mask, &self.bounds)
    }
}

impl Placed for PaintedPath {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        self.bounds = at.place.bounds(self.bounds);
        self.paint.bounds = at.place.bounds(self.paint.bounds);
        self.scale *= at.place.scale;
        self.shift = at.place.point(self.shift.map(ScaledPixels)).map(|v| v.0);
        if at.opacity < 1. {
            self.paint.color = self.paint.color.opacity(at.opacity);
        }
        at.cut(&mut self.paint.content_mask, &self.bounds)
    }
}

impl Placed for Underline {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        let height = at.place.thickness(self.bounds.size.height);
        self.bounds = at.place.bounds(self.bounds);
        self.bounds.size.height = height;
        self.thickness = at.place.thickness(self.thickness);
        if at.opacity < 1. {
            self.color = self.color.opacity(at.opacity);
        }
        at.cut(&mut self.content_mask, &self.bounds)
    }
}

impl Placed for MonochromeSprite {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn texture(&self) -> u32 {
        self.tile.texture_id.index
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        if ![SpriteAnimationId::NONE, SpriteAnimationId::LETTER].contains(&self.animation) {
            self.animation.0 += at.animations;
        }
        self.bounds = at.place.bounds(self.bounds);
        at.place.transformation(&mut self.transformation);
        if at.opacity < 1. {
            self.color = self.color.opacity(at.opacity);
        }
        let reach = self.transformation.transform_bounds(self.bounds);
        at.cut(&mut self.content_mask, &reach)
    }
}

impl Placed for SubpixelSprite {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn texture(&self) -> u32 {
        self.tile.texture_id.index
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        self.bounds = at.place.bounds(self.bounds);
        at.place.transformation(&mut self.transformation);
        if at.opacity < 1. {
            self.color = self.color.opacity(at.opacity);
        }
        let reach = self.transformation.transform_bounds(self.bounds);
        at.cut(&mut self.content_mask, &reach)
    }
}

impl Placed for PolychromeSprite {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn texture(&self) -> u32 {
        self.tile.texture_id.index
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        self.bounds = at.place.bounds(self.bounds);
        self.corner_radii = self.corner_radii.map(|r| *r * at.place.scale);
        self.opacity *= at.opacity;
        at.cut(&mut self.content_mask, &self.bounds)
    }
}

impl Placed for PaintSurface {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        self.bounds = at.place.bounds(self.bounds);
        at.cut(&mut self.content_mask, &self.bounds)
    }
}

impl Placed for PaintNativeView {
    fn order(&self) -> DrawOrder {
        self.order
    }

    fn place(&mut self, at: &Standing, order: DrawOrder) -> bool {
        self.order = order;
        self.bounds = at.place.bounds(self.bounds);
        if at.opacity < 1. {
            self.background = self.background.opacity(at.opacity);
        }
        at.cut(&mut self.content_mask, &self.bounds)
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
            wavy: false.into(),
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

    /// As `Window::paint_drop_shadows` makes them, with a blur of 10.
    fn shadow(shape: Bounds<ScaledPixels>) -> Shadow {
        Shadow {
            order: 0,
            blur_radius: px(10.),
            bounds: shape.dilate(px(30.)),
            corner_radii: Default::default(),
            content_mask: ContentMask {
                bounds: rect(-1000., -1000., 4000., 4000.),
            },
            color: hsla(0., 0., 0., 1.),
            shape_bounds: shape,
            shape_corner_radii: Default::default(),
            inset: false.into(),
            pad: 0,
        }
    }

    /// A shadow is drawn beyond its bounds, so a layer may need its clip though all bounds in it
    /// lie within that.
    #[test]
    fn the_blur_of_a_shadow_ends_at_the_clip() {
        let mut scene = Scene::default();
        scene.insert_primitive(shadow(rect(5., 100., 50., 50.)));
        scene.finish_layer();
        let scene = Rc::new(scene);
        // At the edge, and in the middle, where nothing has to be cut.
        for (offset, cut) in [(0., true), (200., false)] {
            let mut around = Scene::default();
            around.insert_layer(scene.clone(), point(px(offset), px(0.)), ALL, 1.);
            around.finish();
            let mask = around.shadows[0].content_mask.bounds;
            assert_eq!(mask == ALL, cut, "{offset}: {mask:?}");
        }
    }

    /// A shadow is seen beyond the box that casts it: beside one, over the layer that was there
    /// before. The layers themselves keep one place in the order, so they share their draw calls.
    #[test]
    fn the_shadow_of_a_layer_falls_on_the_layer_beside_it() {
        let mut casts = Scene::default();
        casts.insert_primitive(shadow(rect(0., 0., 10., 10.)));
        casts.insert_primitive(quad(0., 0., 0.1));
        casts.insert_primitive(quad(0., 0., 0.2));
        casts.finish_layer();
        let casts = Rc::new(casts);
        // Beside each other, and too far apart for a shadow to reach.
        for (gap, pieces) in [(5., 3), (200., 2)] {
            let mut around = Scene::default();
            for x in [50., 60. + gap] {
                around.insert_layer(casts.clone(), point(px(x), px(50.)), ALL, 1.);
            }
            around.finish();
            let orders: Vec<_> = around.quads.iter().map(|q| q.order).collect();
            assert_eq!(orders, [1; 4], "{gap}: side by side");
            let shadows = &around.shadows;
            assert_eq!(shadows.len(), pieces, "{gap}");
            // The piece of the right one's shadow over the left one is above that.
            let over = |s: &&Shadow| s.order > 1;
            let late: Vec<_> = shadows.iter().filter(over).collect();
            assert_eq!(late.len(), pieces - 2, "{gap}");
            for s in late {
                let seen = s.drawn_area();
                assert!(seen.intersects(&rect(50., 50., 10., 10.)));
                assert_eq!(seen.right(), px(59. + gap), "up to a pixel before its box");
                // Together with the piece drawn with its layer it is the whole shadow, once.
                let rest = shadows
                    .iter()
                    .find(|r| r.bounds == s.bounds && r.order < s.order);
                let rest = rest.unwrap().drawn_area();
                assert_eq!((rest.left(), rest.right()), (seen.right(), px(100. + gap)));
            }
        }
    }

    /// What is painted later lies over the shadow of a layer beside it, also when that layer stands
    /// on more than it does itself.
    #[test]
    fn what_comes_later_is_above_the_shadow_beside_it() {
        let mut casts = Scene::default();
        casts.insert_primitive(shadow(rect(0., 0., 10., 10.)));
        casts.insert_primitive(quad(0., 0., 0.1));
        casts.finish_layer();
        let mut around = Scene::default();
        for _ in 0..3 {
            around.insert_primitive(quad(50., 50., 0.5));
        }
        around.insert_layer(Rc::new(casts), point(px(50.), px(50.)), ALL, 1.);
        around.insert_primitive(quad(65., 50., 0.9));
        around.finish();
        let shadow = &around.shadows[0];
        let beside = (around.quads.iter())
            .find(|q| q.bounds.origin.x == px(65.))
            .unwrap();
        assert!(shadow.drawn_area().intersects(&beside.bounds));
        // Shadows are the first in an order, so the same one is above it.
        assert_eq!((shadow.order, beside.order), (2, 2));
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
        let quads: Vec<_> = scene.quads.iter().map(at).collect();
        assert_eq!(
            quads,
            [
                (102., 102., 1),
                (100., 100., 2),
                (105., 105., 2),
                (106., 106., 3)
            ]
        );
        assert_eq!(scene.underlines[0].order, 2);
        assert_eq!(scene.underlines[0].bounds, rect(106., 107., 10., 2.));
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
        let quad = &scene.quads[0];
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
        assert_eq!(scene.quads[0].background.solid.a, 0.5);
        assert_eq!(scene.underlines[0].color.a, 0.5);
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
        let quads: Vec<_> = scene.quads.iter().map(at).collect();
        assert_eq!(quads, [(31., 1., 1), (32., 2., 2), (37., 7., 2)]);
    }

    #[test]
    fn a_rotated_sprite_turns_around_its_moved_center() {
        let turned = crate::TransformationMatrix::unit()
            .translate(point(px(20.), px(10.)))
            .rotate(crate::radians(1.))
            .translate(point(px(-20.), px(-10.)));
        let sprite = MonochromeSprite {
            order: 1,
            animation: SpriteAnimationId::NONE,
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
        let moved = scene.monochrome_sprites[0].transformation;
        let corner = turned.apply(point(crate::px(15.), crate::px(5.)));
        let moved_corner = moved.apply(point(crate::px(22.), crate::px(2.)));
        assert!((moved_corner.x - corner.x - crate::px(7.)).abs() < crate::px(0.001));
        assert!((moved_corner.y - corner.y + crate::px(3.)).abs() < crate::px(0.001));
    }

    #[test]
    fn a_layer_that_moves_or_scales_copies_no_curve() {
        let mut path = crate::PathBuilder::fill();
        path.move_to(point(crate::px(0.), crate::px(0.)));
        path.line_to(point(crate::px(10.), crate::px(0.)));
        path.line_to(point(crate::px(10.), crate::px(10.)));
        let mask = ContentMask {
            bounds: Bounds::new(Point::default(), crate::size(crate::px(500.), crate::px(500.))),
        };
        let color = hsla(0., 0., 0., 1.).into();
        let path = PaintedPath::new(path.build().unwrap(), 1., mask, color);
        let mut layer = Scene::default();
        layer.insert_primitive(path);
        layer.finish_layer();
        let layer = Rc::new(layer);
        let mut scene = Scene::default();
        let mut frame = |x: f32, scale: f32| {
            scene.clear();
            let place = ScenePlace {
                offset: point(px(x), px(0.)),
                scale,
                hairline: px(1.),
                snaps: false,
            };
            scene.insert_layer(layer.clone(), place, ALL, 1.);
            scene.finish();
            let path = &scene.paths[0];
            let (mut paints, mut curves, mut tiles) = (vec![], vec![], vec![]);
            path.append_to(&mut paints, &mut curves, &mut tiles);
            let ends = curves.iter().flat_map(|curve| [curve.p0, curve.p1]);
            let corner = ends.reduce(|a, b| a.max(&b)).unwrap();
            assert_eq!(corner, point(10. * scale + x, 10. * scale));
            Rc::as_ptr(&path.tiles)
        };
        assert_eq!(frame(1., 1.), frame(2., 1.));
        assert_eq!(frame(1., 1.), frame(2.5, 0.75));
    }

    /// What is drawn at another scale: boxes that touch still do, on whole pixels, wherever they were
    /// laid out; a line of 1 px keeps that width. In a layer that is placed again nothing is rounded.
    #[test]
    fn a_scaled_layer_keeps_its_proportions() {
        // At 100% a layer only ever moves by whole pixels.
        for percent in (50..200).filter(|percent| *percent != 100) {
            let place = ScenePlace {
                offset: point(px(3.3), px(-7.6)),
                scale: percent as f32 / 100.,
                hairline: px(1.),
                snaps: true,
            };
            let upper = place.snapped(rect(10., 10., 30., 21.));
            let lower = place.snapped(rect(10., 31., 30., 9.));
            assert_eq!(upper.bottom(), lower.top(), "at {percent}%");
            assert_eq!(upper.bottom().0.fract(), 0.);
            let line = place.snapped(rect(10., 31., 30., 1.));
            assert_eq!(line.size.height, px(1.), "at {percent}%");
            assert_eq!(line.top().0.fract(), 0.);
            assert_eq!(place.thickness(px(1.)), px(1.));
            assert_eq!(place.thickness(px(2.)), px(2. * place.scale));
            let loose = rect(10.25, 31.5, 30.5, 9.);
            let (drawn, exact) = (place.snapped(loose), place.bounds(loose));
            let off = |a: ScaledPixels, b: ScaledPixels| (a - b).0.abs();
            assert!(off(drawn.top(), exact.top()).max(off(drawn.bottom(), exact.bottom())) < 0.52);
            assert_eq!((drawn.top().0.fract(), drawn.bottom().0.fract()), (0., 0.));
            let inner = ScenePlace { snaps: false, ..place };
            assert_eq!(inner.snapped(loose), inner.bounds(loose));
            assert!(within(&upper, &place.reach(rect(10., 10., 30., 21.))));
        }
    }

    /// Painted at another scale in a place that was kept: the same primitives, in the same order.
    #[test]
    fn what_was_painted_since_can_be_placed() {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(0., 0., 0.1));
        let before = scene.painted_so_far();
        scene.insert_primitive(quad(20., 40., 0.2));
        scene.insert_primitive(quad(90., 40., 0.3));
        let place = ScenePlace {
            offset: point(px(100.), px(0.)),
            scale: 0.5,
            hairline: px(1.),
            snaps: false,
        };
        scene.place_painted(before, place, rect(0., 0., 130., 100.));
        scene.finish();
        let places: Vec<_> = scene.quads.iter().map(|q| q.bounds).collect();
        assert_eq!(places, [rect(0., 0., 10., 10.), rect(110., 20., 5., 5.)], "the clip hides one");
    }
}
