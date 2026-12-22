//! Shapes that look the same frame after frame, cut into triangles once.
//!
//! Tessellating is most of what a still shape costs. A shape is kept at (0, 0) under all that its
//! triangles depend on (outline, size, pen) and moved to where it is painted; colours are no part
//! of it. A zoom makes a new size each frame, so the list is short and starts over when full.
//! (Not scaled: a curve is cut for its size, and a tab's width is rounded to device pixels, so it is
//! another shape at each step. The mark has no curves, and is.)

use gpui::{Path, Pixels};

const MOST: usize = 32;

pub(crate) struct Kept<K> {
    made: Vec<(K, Path<Pixels>)>,
}

impl<K> Kept<K> {
    pub(crate) const fn new() -> Self {
        Kept { made: Vec::new() }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.made.len()
    }

    /// The path that `is` finds by its key, else the one `make` gives, kept under its key.
    /// `None`: lyon could not cut it; that is tried again the next time.
    pub(crate) fn path(
        &mut self,
        is: impl Fn(&K) -> bool,
        make: impl FnOnce() -> Option<(K, Path<Pixels>)>,
    ) -> Option<&Path<Pixels>> {
        let i = match self.made.iter().position(|(k, _)| is(k)) {
            Some(i) => i,
            None => {
                let made = make()?;
                if self.made.len() == MOST {
                    self.made.clear();
                }
                self.made.push(made);
                self.made.len() - 1
            }
        };
        Some(&self.made[i].1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{PathBuilder, point, px};

    fn triangle(side: f32) -> Option<Path<Pixels>> {
        let mut b = PathBuilder::fill();
        b.move_to(point(px(0.), px(0.)));
        b.line_to(point(px(side), px(0.)));
        b.line_to(point(px(0.), px(side)));
        b.close();
        b.build().ok()
    }

    #[test]
    fn a_shape_is_made_once_per_key_and_the_list_stays_short() {
        let mut kept = Kept::new();
        let mut made = 0;
        for side in [5, 9, 5, 9, 5] {
            let got = kept.path(
                |k| *k == side,
                || {
                    made += 1;
                    Some((side, triangle(side as f32)?))
                },
            );
            assert!(got.is_some());
        }
        assert_eq!(made, 2);
        for side in 0..200 {
            kept.path(|k| *k == side, || Some((side, triangle(5.)?)));
            assert!(kept.made.len() <= MOST);
        }
    }

    #[test]
    fn a_shape_that_cannot_be_cut_is_not_kept() {
        let mut kept = Kept::<i32>::new();
        assert!(kept.path(|_| true, || None).is_none());
        assert!(kept.made.is_empty());
    }
}
