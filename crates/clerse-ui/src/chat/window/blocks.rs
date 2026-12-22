//! Which blocks of a long reply a frame builds. Each top-level block keeps the height it was last
//! laid out at, with a hash of what it held then; a frame builds the blocks near the view and
//! stands the rest in as two blank boxes of their height. A streaming reply then lays out and
//! paints its tail per delta, not everything it has written so far.
//!
//! Heights are kept in design px: text wraps the same at every zoom, so a zoom step needs only
//! the blocks near the view laid out again, not the whole reply.
//!
//! Pure: heights in, a `BlockSpan` out. Px are screen px at the current scale.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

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

#[derive(Debug, Default)]
struct Reply {
    basis: Option<Basis>,
    /// Per top-level block: (hash of the block, height in design px) as last laid out.
    rows: Vec<Option<(u64, f32)>>,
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

    /// Block `i` of reply `key`, holding what hashes to `hash`, was laid out `h` px tall by `basis`.
    pub fn laid(&mut self, basis: Basis, key: RowId, i: usize, hash: u64, h: f32) {
        let r = self.replies.entry(key).or_default();
        if !r.basis.is_some_and(|b| b.wraps_as(basis)) {
            r.rows.clear();
        }
        r.basis = Some(basis);
        if r.rows.len() <= i {
            r.rows.resize(i + 1, None);
        }
        r.rows[i] = Some((hash, h / basis.scale));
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
                Some((h, px)) if h == hashes[k] => Some(px * basis.scale),
                _ => None,
            }
        };
        let (mut first, mut end) = (None, 0);
        let mut top = 0.;
        // Past a block of unknown height nothing has a known place: all of it is built.
        let mut lost = false;
        for k in 0..hashes.len() {
            let build = match known(k) {
                Some(h) if !lost => {
                    let near = top + h >= lo && top <= hi;
                    top += h + gap;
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
        let first = first.unwrap_or(hashes.len());
        let end = end.max(first);
        if first == 0 && end == hashes.len() {
            return None;
        }
        // A blank stands for its blocks and the gaps between them (the column puts one more gap
        // between it and the first built block).
        let sum = |ks: std::ops::Range<usize>| -> f32 {
            let n = ks.len();
            let hs: f32 = ks.filter_map(known).sum();
            hs + n.saturating_sub(1) as f32 * gap
        };
        Some(BlockSpan {
            shown: first..end,
            above: sum(0..first),
            below: sum(end..hashes.len()),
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

    #[test]
    fn replies_that_left_the_thread_are_forgotten() {
        let (mut b, _) = laid(10);
        b.retain(&[(1, 1, 0)]);
        assert!(b.replies.is_empty());
    }
}
