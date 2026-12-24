//! The draw order of what is painted: one more than the highest of what it overlaps. A quad over
//! nothing but quads may share theirs instead ([`Orders::join_quads`]): the quads of one order are
//! drawn as they were painted.

use super::DrawOrder;
use crate::{Bounds, ScaledPixels, bounds_tree::BoundsTree};

/// The tree has twice the order for a quad, and one more for all else.
#[derive(Default)]
pub(super) struct Orders(BoundsTree<ScaledPixels>);

impl Orders {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn max_order(&self) -> DrawOrder {
        self.0.max_order() / 2
    }

    pub fn max_order_in(&self, bounds: &Bounds<ScaledPixels>) -> DrawOrder {
        self.0.max_order_in(bounds) / 2
    }

    pub fn insert(&mut self, bounds: Bounds<ScaledPixels>) -> DrawOrder {
        self.insert_span(bounds, 1)
    }

    pub fn insert_quad(&mut self, bounds: Bounds<ScaledPixels>) -> DrawOrder {
        let order = self.max_order_in(&bounds) + 1;
        self.0.insert_at(bounds, order * 2);
        order
    }

    /// For a quad that comes between others which could be drawn together without it.
    pub fn join_quads(&mut self, bounds: Bounds<ScaledPixels>) -> DrawOrder {
        let order = self.0.max_order_in(&bounds).div_ceil(2).max(1);
        self.0.insert_at(bounds, order * 2);
        order
    }

    /// Inserts something that takes `span` orders in a row, and returns the first of them.
    pub fn insert_span(&mut self, bounds: Bounds<ScaledPixels>, span: u32) -> DrawOrder {
        debug_assert!(span > 0);
        let first = self.max_order_in(&bounds) + 1;
        self.insert_at(bounds, first + span - 1);
        first
    }

    pub fn insert_at(&mut self, bounds: Bounds<ScaledPixels>, order: DrawOrder) {
        self.0.insert_at(bounds, order * 2 + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{point, size};
    use rand::{Rng, SeedableRng};

    fn at(x: f32, width: f32) -> Bounds<ScaledPixels> {
        let px = ScaledPixels;
        Bounds::new(point(px(x), px(0.)), size(px(width), px(10.)))
    }

    #[test]
    fn a_quad_joins_the_quads_under_it_and_nothing_else() {
        let mut orders = Orders::default();
        assert_eq!(orders.join_quads(at(200., 10.)), 1, "over nothing");
        assert_eq!(orders.insert_quad(at(0., 100.)), 1);
        assert_eq!(orders.insert_quad(at(0., 50.)), 2, "it did not ask");
        assert_eq!(orders.join_quads(at(20., 10.)), 2);
        assert_eq!(orders.insert(at(0., 10.)), 3, "a path over quads");
        assert_eq!(orders.join_quads(at(5., 10.)), 4, "over the path");
        assert_eq!(orders.join_quads(at(12., 10.)), 4, "over that quad");
        assert_eq!(orders.insert_span(at(0., 100.), 3), 5, "a layer");
        assert_eq!(orders.max_order(), 7);
        assert_eq!(orders.join_quads(at(60., 10.)), 8, "over the layer");
    }
    #[test]
    fn what_overlaps_is_drawn_as_it_was_painted() {
        const SHADOW: u32 = 0;
        const QUAD: u32 = 1;
        const PATH: u32 = 2;
        for seed in 0..200 {
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            let mut orders = Orders::default();
            let mut painted: Vec<(Bounds<ScaledPixels>, (DrawOrder, u32, usize))> = vec![];
            for ix in 0..60 {
                let px = |v: f32| ScaledPixels(v);
                let corner = point(px(rng.random_range(0.0..90.)), px(rng.random_range(0.0..90.)));
                let extent = size(px(rng.random_range(1.0..50.)), px(rng.random_range(1.0..50.)));
                let bounds = Bounds::new(corner, extent);
                let kind = [SHADOW, QUAD, QUAD, PATH][rng.random_range(0..4)];
                let order = match kind {
                    QUAD if rng.random_bool(0.5) => orders.join_quads(bounds),
                    QUAD => orders.insert_quad(bounds),
                    _ => orders.insert(bounds),
                };
                let at = (order, kind, ix);
                for (under, before) in &painted {
                    assert!(!under.intersects(&bounds) || *before < at, "{seed}: {before:?} {at:?}");
                }
                painted.push((bounds, at));
            }
        }
    }
}
