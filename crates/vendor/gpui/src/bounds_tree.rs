use crate::Bounds;
use std::{
    fmt::Debug,
    ops::{Add, Sub},
};

/// The boxes painted so far, to find the highest drawing order of those that overlap a new one.
///
/// They stay in the order they came in. Every [`FANOUT`] in a row are under one node, every so many
/// of these under the next, and so on. What is painted one after the other mostly lies side by side,
/// so a node covers a small part of the window. How deep the tree is depends on nothing but how many
/// boxes there are: lines painted from top to bottom do not make a chain of it.
#[derive(Debug)]
pub(crate) struct BoundsTree<U>
where
    U: Clone + Debug + Default + PartialEq,
{
    /// The boxes, then the nodes over them, level by level; the last has one node at most.
    levels: Vec<Vec<Node<U>>>,
}

/// A box with its order, or what is under a node: a box around it, and the highest order in it.
#[derive(Debug, Clone)]
struct Node<U>
where
    U: Clone + Debug + Default + PartialEq,
{
    bounds: Bounds<U>,
    max_order: u32,
}

const FANOUT: usize = 4;

impl<U> BoundsTree<U>
where
    U: Clone + Debug + PartialEq + PartialOrd + Add<U, Output = U> + Sub<Output = U> + Default,
{
    pub fn clear(&mut self) {
        // The levels keep their room for the next frame.
        self.levels.iter_mut().for_each(Vec::clear);
    }

    /// The highest order in the tree, 0 when it is empty.
    pub fn max_order(&self) -> u32 {
        let top = self.levels.iter().rfind(|level| !level.is_empty());
        top.map_or(0, |level| level[0].max_order)
    }

    /// The highest order of what overlaps `bounds`, 0 if nothing does.
    pub fn max_order_in(&self, bounds: &Bounds<U>) -> u32 {
        let top = self.levels.iter().rposition(|level| !level.is_empty());
        top.map_or(0, |top| self.max_order_under(top, 0, bounds, 0))
    }

    /// Inserts something whose order is known: what comes later and overlaps it is above `ordering`.
    pub fn insert_at(&mut self, new_bounds: Bounds<U>, ordering: u32) {
        let leaf = Node {
            bounds: new_bounds,
            max_order: ordering,
        };
        let (mut level, mut at) = (0, self.levels.first().map_or(0, Vec::len));
        loop {
            if level == self.levels.len() {
                self.levels.push(Vec::new());
            }
            match self.levels[level].get_mut(at) {
                Some(node) => {
                    node.bounds = node.bounds.union(&leaf.bounds);
                    node.max_order = node.max_order.max(ordering);
                }
                // The first of a level that begins has all of the level below under it.
                None if at == 0 && level > 0 => {
                    let under = self.levels[level - 1].iter().cloned();
                    let node = under.reduce(|a, b| Node {
                        bounds: a.bounds.union(&b.bounds),
                        max_order: a.max_order.max(b.max_order),
                    });
                    self.levels[level].extend(node);
                }
                None => self.levels[level].push(leaf.clone()),
            }
            if self.levels[level].len() == 1 {
                return;
            }
            (level, at) = (level + 1, at / FANOUT);
        }
    }

    /// The highest order of what overlaps `bounds` under node `at` of a level, or `known` if that is
    /// higher.
    fn max_order_under(&self, level: usize, at: usize, bounds: &Bounds<U>, known: u32) -> u32 {
        let node = &self.levels[level][at];
        if node.max_order <= known || !bounds.intersects(&node.bounds) {
            return known;
        }
        let Some(below) = level.checked_sub(1) else {
            return node.max_order;
        };
        let end = ((at + 1) * FANOUT).min(self.levels[below].len());
        // What came last is most often the highest.
        (at * FANOUT..end).rev().fold(known, |known, at| {
            self.max_order_under(below, at, bounds, known)
        })
    }
}

impl<U> Default for BoundsTree<U>
where
    U: Clone + Debug + Default + PartialEq,
{
    fn default() -> Self {
        BoundsTree { levels: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bounds, Point, Size};
    use rand::{Rng, SeedableRng};

    impl<U> BoundsTree<U>
    where
        U: Clone + Debug + PartialEq + PartialOrd + Add<U, Output = U> + Sub<Output = U> + Default,
    {
        fn insert(&mut self, new_bounds: Bounds<U>) -> u32 {
            self.insert_span(new_bounds, 1)
        }

        fn insert_span(&mut self, new_bounds: Bounds<U>, span: u32) -> u32 {
            let first = self.max_order_in(&new_bounds) + 1;
            self.insert_at(new_bounds, first + span - 1);
            first
        }
    }

    #[test]
    fn test_insert() {
        let mut tree = BoundsTree::<f32>::default();
        let bounds1 = Bounds {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        };
        let bounds2 = Bounds {
            origin: Point { x: 5.0, y: 5.0 },
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        };
        let bounds3 = Bounds {
            origin: Point { x: 10.0, y: 10.0 },
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        };

        // Insert the bounds into the tree and verify the order is correct
        assert_eq!(tree.insert(bounds1), 1);
        assert_eq!(tree.insert(bounds2), 2);
        assert_eq!(tree.insert(bounds3), 3);

        // Insert non-overlapping bounds and verify they can reuse orders
        let bounds4 = Bounds {
            origin: Point { x: 20.0, y: 20.0 },
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        };
        let bounds5 = Bounds {
            origin: Point { x: 40.0, y: 40.0 },
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        };
        let bounds6 = Bounds {
            origin: Point { x: 25.0, y: 25.0 },
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        };
        assert_eq!(tree.insert(bounds4), 1); // bounds4 does not overlap with bounds1, bounds2, or bounds3
        assert_eq!(tree.insert(bounds5), 1); // bounds5 does not overlap with any other bounds
        assert_eq!(tree.insert(bounds6), 2); // bounds6 overlaps with bounds4, so it should have a different order
    }

    #[test]
    fn a_span_takes_orders_in_a_row() {
        let square = |x: f32| Bounds {
            origin: Point { x, y: 0.0 },
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        };
        let mut tree = BoundsTree::<f32>::default();
        assert_eq!(tree.max_order(), 0);
        assert_eq!(tree.insert_span(square(0.0), 4), 1);
        assert_eq!(tree.max_order(), 4);
        assert_eq!(tree.insert(square(5.0)), 5);
        assert_eq!(tree.insert_span(square(30.0), 9), 1);
        assert_eq!(tree.insert(square(32.0)), 10);
        assert_eq!(tree.insert(square(12.0)), 6);
    }

    #[test]
    fn test_random_iterations() {
        let max_bounds = 100;
        for seed in 1..=1000 {
            // let seed = 44;
            let mut tree = BoundsTree::default();
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed as u64);
            let mut expected_quads: Vec<(Bounds<f32>, u32)> = Vec::new();

            // Insert a random number of random AABBs into the tree.
            let num_bounds = rng.random_range(1..=max_bounds);
            for _ in 0..num_bounds {
                let min_x: f32 = rng.random_range(-100.0..100.0);
                let min_y: f32 = rng.random_range(-100.0..100.0);
                let width: f32 = rng.random_range(0.0..50.0);
                let height: f32 = rng.random_range(0.0..50.0);
                let bounds = Bounds {
                    origin: Point { x: min_x, y: min_y },
                    size: Size { width, height },
                };

                let expected_ordering = expected_quads
                    .iter()
                    .filter_map(|quad| quad.0.intersects(&bounds).then_some(quad.1))
                    .max()
                    .unwrap_or(0)
                    + 1;
                expected_quads.push((bounds, expected_ordering));

                // Insert the AABB into the tree and collect intersections.
                let actual_ordering = tree.insert(bounds);
                assert_eq!(actual_ordering, expected_ordering);
            }
        }
    }

    /// Boxes as a window paints them, in rows and columns, sorted either way, over each other and at
    /// random: each query and each insertion gives what comparing with every box before gives.
    #[test]
    fn orders_are_those_of_a_comparison_with_all() {
        for seed in 0..600 {
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            let mut tree = BoundsTree::<f32>::default();
            // A tree that was in use before is as good as a new one.
            for round in 0..2 {
                tree.clear();
                assert_eq!(tree.max_order(), 0);
                let mut before: Vec<(Bounds<f32>, u32)> = Vec::new();
                for i in 0..rng.random_range(1..300) {
                    let mut any = |range: std::ops::Range<f32>| rng.random_range(range);
                    let (w, h) = (any(0.0..50.0), any(0.0..50.0));
                    let along = i as f32 * 10.0;
                    let (x, y) = match seed % 5 {
                        0 => (any(-100.0..100.0), any(-100.0..100.0)),
                        1 => (0.0, along),
                        2 => (0.0, -along),
                        3 => (along, any(-100.0..100.0)),
                        // Lines painted in two passes.
                        _ => (0.0, (i % 70) as f32 * 25.0),
                    };
                    let bounds = Bounds {
                        origin: Point { x, y },
                        size: Size {
                            width: w,
                            height: h,
                        },
                    };
                    let under = (before.iter())
                        .filter(|(other, _)| other.intersects(&bounds))
                        .map(|(_, order)| *order)
                        .max()
                        .unwrap_or(0);
                    let of = format!("seed {seed}, round {round}, box {i}");
                    assert_eq!(tree.max_order_in(&bounds), under, "{of}");
                    let order = match rng.random_range(0..4) {
                        0 => {
                            let span = rng.random_range(1..9);
                            assert_eq!(tree.insert_span(bounds, span), under + 1, "{of}");
                            under + span
                        }
                        1 => {
                            let order = rng.random_range(0..40);
                            tree.insert_at(bounds, order);
                            order
                        }
                        _ => {
                            assert_eq!(tree.insert(bounds), under + 1, "{of}");
                            under + 1
                        }
                    };
                    before.push((bounds, order));
                    let highest = before.iter().map(|(_, order)| *order).max();
                    assert_eq!(Some(tree.max_order()), highest, "{of}");
                }
            }
        }
    }

    /// Lines from top to bottom made a chain of the tree: 5,000 of them were 5,000 deep, and each new
    /// one went through all.
    #[test]
    fn sorted_boxes_make_no_chain() {
        let mut tree = BoundsTree::<f32>::default();
        for i in 0..5000 {
            tree.insert(Bounds {
                origin: Point {
                    x: 0.0,
                    y: i as f32 * 20.0,
                },
                size: Size {
                    width: 300.0,
                    height: 20.0,
                },
            });
        }
        assert_eq!(tree.levels.len(), 8, "4 to the 7th is over 5000");
        let nodes: usize = tree.levels.iter().map(Vec::len).sum();
        assert!(nodes < 6700, "{nodes}");
    }
}
