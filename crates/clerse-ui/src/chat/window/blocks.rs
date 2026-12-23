//! Which blocks of a long reply a frame builds. Each top-level block keeps the height it was last
//! laid out at, with a hash of what it held then; a frame builds the blocks near the view and
//! stands the rest in as two blank boxes of their height. A streaming reply then lays out and
//! paints its tail per delta, not everything it has written so far.
//!
//! Heights are kept in design px: text wraps the same at every zoom, so a zoom step needs only
//! the blocks near the view laid out again, not the whole reply. They are not quite right there
//! (a border is 1 px at any zoom, and boxes end on whole px), and a block that turns out taller as
//! it comes into view from above would push down what shows. So once the zoom rests, the next
//! ones above are laid out again ahead of that, a few a frame ([`BlockHeights::beside`]).
//!
//! Pure: heights in, a `BlockSpan` out. Px are screen px at the current scale.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use clerse_theme::components::{Block, BlockSpan};

use super::heights::Basis;
use super::rows::RowId;

/// Replies with fewer top-level blocks are always built whole (a block box costs more than it
/// saves there).
pub(super) const MIN_BLOCKS: usize = 8;

/// What a block's height depends on in itself.
pub(super) fn block_hash(b: &Block) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

/// Blocks laid out again beside a reply in one frame: long paragraphs take a while to shape.
const BESIDE: usize = 4;

/// A block as last laid out.
#[derive(Clone, Copy, Debug)]
struct Known {
    hash: u64,
    /// Height in design px, and the scale it was laid out at.
    h: f32,
    scale: f32,
}

#[derive(Debug, Default)]
struct Reply {
    basis: Option<Basis>,
    /// Per top-level block.
    rows: Vec<Option<Known>>,
}

#[derive(Debug, Default)]
pub(super) struct BlockHeights {
    replies: HashMap<RowId, Reply>,
}

impl BlockHeights {
    /// Forget the replies no longer in the thread.
    pub fn retain(&mut self, keys: &[RowId]) {
        if self.replies.len() > keys.len() || self.replies.keys().any(|k| !keys.contains(k)) {
            let keep: std::collections::HashSet<&RowId> = keys.iter().collect();
            self.replies.retain(|k, _| keep.contains(k));
        }
    }

    pub fn forget(&mut self, key: RowId) {
        self.replies.remove(&key);
    }

    /// Block `i` of reply `key`, holding what hashes to `hash`, was laid out `h` px tall by
    /// `basis`. How much taller that is than it was held to be, if it was.
    pub fn laid(&mut self, basis: Basis, key: RowId, i: usize, hash: u64, h: f32) -> Option<f32> {
        let r = self.replies.entry(key).or_default();
        if !r.basis.is_some_and(|b| b.wraps_as(basis)) {
            r.rows.clear();
        }
        r.basis = Some(basis);
        if r.rows.len() <= i {
            r.rows.resize(i + 1, None);
        }
        let known = Known {
            hash,
            h: h / basis.scale,
            scale: basis.scale,
        };
        let was = r.rows[i].replace(known).filter(|k| k.hash == hash);
        was.map(|k| h - k.h * basis.scale)
    }

    /// The next blocks of reply `key` above the `shown` ones to lay out beside it: they have a
    /// height of another zoom and end within `reach` px of those (with `gap` px between two).
    pub fn beside(
        &self,
        basis: Basis,
        key: RowId,
        hashes: &[u64],
        gap: f32,
        shown: &Range<usize>,
        reach: f32,
    ) -> Range<usize> {
        let rows = self.replies.get(&key).map_or(&[][..], |r| &r.rows);
        let mut away = 0.;
        for i in (0..shown.start.min(rows.len())).rev() {
            let Some(k) = rows[i].filter(|k| k.hash == hashes[i]) else {
                break;
            };
            if away > reach {
                break;
            }
            if k.scale != basis.scale {
                return (i + 1).saturating_sub(BESIDE)..i + 1;
            }
            away += k.h * basis.scale + gap;
        }
        0..0
    }

    /// The blocks of reply `key` (their `hashes`, `gap` px apart) to build when the view runs from
    /// `lo` to `hi` px below the reply's top. A block with no height for what it holds now is
    /// built, wherever it is (that is how it gets one). `None`: build them all.
    pub fn span(
        &self,
        basis: Basis,
        key: RowId,
        hashes: &[u64],
        gap: f32,
        lo: f32,
        hi: f32,
    ) -> Option<BlockSpan> {
        let wraps = |r: &&Reply| r.basis.is_some_and(|b| b.wraps_as(basis));
        let r = self.replies.get(&key).filter(wraps)?;
        let known = |k: usize| -> Option<f32> {
            match r.rows.get(k).copied().flatten() {
                Some(b) if b.hash == hashes[k] => Some(b.h * basis.scale),
                _ => None,
            }
        };
        let (mut first, mut end) = (None, 0);
        let (mut top, lo, hi) = (0., f64::from(lo), f64::from(hi));
        // Past a block of unknown height nothing has a known place: all of it is built.
        let mut lost = false;
        for k in 0..hashes.len() {
            let build = match known(k) {
                Some(h) if !lost => {
                    let near = top + f64::from(h) >= lo && top <= hi;
                    top += f64::from(h) + f64::from(gap);
                    near
                }
                _ => {
                    lost = true;
                    true
                }
            };
            if build {
                first.get_or_insert(k);
                end = k + 1;
            }
        }
        // None is near: the view is above them all, or below.
        let first = first.unwrap_or(if hi < 0. { 0 } else { hashes.len() });
        let end = end.max(first);
        if first == 0 && end == hashes.len() {
            return None;
        }
        // A blank stands for its blocks and the gaps between them (the column puts one more gap
        // between it and the first built block).
        let sum = |ks: std::ops::Range<usize>| -> f64 {
            let n = ks.len();
            let hs: f64 = ks.filter_map(known).map(f64::from).sum();
            hs + n.saturating_sub(1) as f64 * f64::from(gap)
        };
        Some(BlockSpan {
            shown: first..end,
            above: sum(0..first),
            below: sum(end..hashes.len()),
            beside: 0..0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASIS: Basis = Basis {
        scale: 1.,
        width: 500.,
        big: true,
        column: true,
    };
    const KEY: RowId = (7, 1, 0);

    /// `n` blocks, each laid out 40 px tall (50 px apart with the 10 px gap).
    fn laid(n: usize) -> (BlockHeights, Vec<u64>) {
        let hashes: Vec<u64> = (0..n as u64).collect();
        let mut b = BlockHeights::default();
        for (i, h) in hashes.iter().enumerate() {
            b.laid(BASIS, KEY, i, *h, 40.);
        }
        (b, hashes)
    }

    #[test]
    fn only_the_blocks_near_the_view_are_built_and_the_blanks_keep_the_height() {
        let (b, hashes) = laid(100);
        // The view: 1000..1200 px below the reply's top; block k sits at 50 k.
        let s = b.span(BASIS, KEY, &hashes, 10., 1000., 1200.).unwrap();
        assert_eq!(s.shown, 20..25);
        assert_eq!(s.above, 20. * 40. + 19. * 10.);
        assert_eq!(s.below, 75. * 40. + 74. * 10.);
        // Blank + gap + built blocks + gap + blank = the reply's whole height.
        let built = 5. * 40. + 4. * 10.;
        assert_eq!(
            s.above + 10. + built + 10. + s.below,
            100. * 40. + 99. * 10.
        );
    }

    #[test]
    fn a_streaming_tail_builds_only_the_tail_and_what_changed() {
        let (mut b, mut hashes) = laid(100);
        // The last block grew (new hash) and one more arrived: both built, the top is a blank.
        hashes[99] = 1000;
        hashes.push(1001);
        let s = b.span(BASIS, KEY, &hashes, 10., 4800., 5100.).unwrap();
        assert_eq!(s.shown, 96..101);
        assert_eq!(s.below, 0.);
        // Once laid out, the new block's height counts.
        b.laid(BASIS, KEY, 100, 1001, 80.);
        b.laid(BASIS, KEY, 99, 1000, 40.);
        let s = b.span(BASIS, KEY, &hashes, 10., 4800., 5100.).unwrap();
        assert_eq!(s.shown, 96..101);
    }

    #[test]
    fn unknown_heights_build_everything_from_there() {
        let (b, hashes) = laid(20);
        // Another width: nothing is known, all is built.
        let narrow = Basis {
            width: 400.,
            ..BASIS
        };
        assert_eq!(b.span(narrow, KEY, &hashes, 10., 0., 100.), None);
        // A block in the middle changed: it and every block after it are built.
        let mut changed = hashes.clone();
        changed[10] = 99;
        let s = b.span(BASIS, KEY, &changed, 10., 300., 400.).unwrap();
        assert_eq!(
            (s.shown, s.above, s.below),
            (6..20, 6. * 40. + 5. * 10., 0.)
        );
        assert_eq!(b.span(BASIS, (8, 1, 0), &hashes, 10., 0., 100.), None);
    }

    /// A zoom step builds what is near the view, at any zoom, and the blanks scale with it.
    #[test]
    fn another_zoom_keeps_the_heights() {
        let (mut b, hashes) = laid(100);
        let half = Basis {
            scale: 0.5,
            ..BASIS
        };
        let s = b.span(half, KEY, &hashes, 5., 500., 600.).unwrap();
        assert_eq!(
            (s.shown, s.above, s.below),
            (20..25, 20. * 20. + 19. * 5., 75. * 20. + 74. * 5.)
        );
        // What is laid out at the new zoom joins what was at the old one.
        b.laid(half, KEY, 20, 20, 21.);
        let s = b.span(BASIS, KEY, &hashes, 10., 0., 100.).unwrap();
        assert_eq!(s.shown, 0..3);
        assert_eq!(s.below, 96. * 40. + 42. + 96. * 10.);
    }

    /// After a zoom the next blocks above the view are laid out again beside the reply, those
    /// closest to it first, and no more than a scroll may show next.
    #[test]
    fn heights_of_another_zoom_are_taken_again_ahead_of_a_scroll_up() {
        let (mut b, hashes) = laid(200);
        let half = Basis {
            scale: 0.5,
            ..BASIS
        };
        let shown = 100..104;
        let next = |b: &BlockHeights, basis: Basis, reach: f32| {
            b.beside(basis, KEY, &hashes, 5., &shown, reach)
        };
        assert_eq!(next(&b, BASIS, 500.), 0..0, "all are of this zoom");
        assert_eq!(next(&b, half, -1.), 0..0, "not asked for");
        let mut turns = vec![];
        loop {
            // A block and its gap take 25 px, 26 once laid out again.
            let turn = next(&b, half, 200.);
            if turn.is_empty() {
                break;
            }
            for i in turn.clone() {
                assert_eq!(b.laid(half, KEY, i, hashes[i], 21.), Some(1.));
            }
            turns.push(turn);
        }
        assert_eq!(turns, [96..100, 92..96]);
        // One that holds something else by now has no height: it is built with the reply.
        let mut other = hashes.clone();
        other[99] = 999;
        assert_eq!(b.beside(half, KEY, &other, 5., &shown, 900.), 0..0);
    }

    #[test]
    fn replies_that_left_the_thread_are_forgotten() {
        let (mut b, _) = laid(10);
        b.retain(&[(1, 1, 0)]);
        assert!(b.replies.is_empty());
    }
}
