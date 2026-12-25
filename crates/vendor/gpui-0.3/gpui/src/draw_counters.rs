use crate::scene::Scene;

/// What drawing a window has cost so far: running totals since it opened. The difference between
/// two readings is what the frames between them cost, counted in work and not in time, so it is
/// the same on every machine and under any load.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawCounters {
    /// Frames drawn.
    pub draws: u64,
    /// Cached views ([`AnyView::cached`](crate::AnyView::cached)) rendered, laid out and painted.
    pub views: u64,
    /// Cached views taken over from an earlier frame.
    pub reused_views: u64,
    /// Nodes added to the layout tree.
    pub layouts: u64,
    /// Lines of text shaped (the cache of shaped lines did not have them).
    pub shapes: u64,
    /// Pictures of glyphs made (no text had that glyph at that size before).
    pub glyphs: u64,
    /// Shapes, glyphs and images put into the scene.
    pub primitives: u64,
    /// Draw calls the scenes take: neighbours in the drawing order that are of one kind go together.
    /// Like [`Self::path_batches`] counted in builds for tests only.
    pub batches: u64,
    /// Those of them that draw paths. Each also interrupts the pass that draws all the others.
    pub path_batches: u64,
}

impl DrawCounters {
    /// A frame that shows `scene` was drawn.
    pub(crate) fn count_frame(&mut self, scene: &Scene) {
        self.draws += 1;
        self.primitives += scene.len() as u64;
        #[cfg(any(test, feature = "test-support"))]
        for batch in scene.batches() {
            self.batches += 1;
            self.path_batches += matches!(batch, crate::scene::PrimitiveBatch::Paths(_)) as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Bounds, ContentMask, PaintedPath, PathBuilder, Quad, ScaledPixels, black, point, px, size,
    };

    fn square(x: f32) -> Bounds<ScaledPixels> {
        Bounds::new(point(px(x), px(0.)), size(px(10.), px(10.))).scale(1.)
    }

    /// What is of one kind and does not overlap is one batch; a path over a quad is one more.
    #[test]
    fn batches_and_those_of_paths_are_counted() {
        let content_mask = ContentMask {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(500.), px(500.))),
        };
        let mut scene = Scene::default();
        for x in [0., 100.] {
            scene.insert_primitive(Quad {
                bounds: square(x),
                content_mask: content_mask.scale(1.),
                ..Quad::default()
            });
        }
        let mut path = PathBuilder::fill();
        path.move_to(point(px(2.), px(2.)));
        path.line_to(point(px(8.), px(2.)));
        path.line_to(point(px(8.), px(8.)));
        let path = path.build().unwrap();
        scene.insert_primitive(PaintedPath::new(path, 1., content_mask, black().into()));
        scene.finish();
        let mut counters = DrawCounters::default();
        counters.count_frame(&scene);
        counters.count_frame(&scene);
        let counted = (counters.draws, counters.primitives);
        assert_eq!((counted, counters.batches, counters.path_batches), ((2, 6), 4, 2));
    }
}
