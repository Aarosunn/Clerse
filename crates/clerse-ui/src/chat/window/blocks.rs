use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use clerse_theme::components::{Block, BlockSpan, FormulaFix, fix_of, formulas_in};
use gpui::SharedString;

use super::heights::Basis;
use super::rows::RowId;

pub(super) const MIN_BLOCKS: usize = 8;

pub(super) fn block_hash(b: &Block) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    b.hash(&mut h);
    h.finish()
}

pub(super) fn block_look(b: &Block, fixes: &[(SharedString, FormulaFix)]) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    if !fixes.is_empty() {
        for source in formulas_in([b]) {
            fix_of(fixes, source).hash(&mut h);
        }
    }
    h.finish()
}

const BESIDE: usize = 4;

#[derive(Clone, Copy, Debug)]
struct Known {
    hash: u64,
    h: f32,
    scale: f32,
}

#[derive(Debug, Default)]
struct Reply {
    basis: Option<Basis>,
    rows: Vec<Option<Known>>,
    looks: Vec<u64>,
}

#[derive(Debug, Default)]
pub(super) struct BlockHeights {
    replies: HashMap<RowId, Reply>,
}

impl BlockHeights {
    pub(super) fn retain(&mut self, keys: &[RowId]) {
        if self.replies.len() > keys.len() || self.replies.keys().any(|k| !keys.contains(k)) {
            let keep: std::collections::HashSet<&RowId> = keys.iter().collect();
            self.replies.retain(|k, _| keep.contains(k));
        }
    }

    pub(super) fn forget(&mut self, key: RowId) {
        self.replies.remove(&key);
    }

    pub(super) fn laid(
        &mut self,
        basis: Basis,
        key: RowId,
        i: usize,
        hash: u64,
        h: f32,
    ) -> Option<f32> {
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

    pub(super) fn looks(&mut self, key: RowId, i: usize, look: u64) {
        let looks = &mut self.replies.entry(key).or_default().looks;
        if looks.len() <= i {
            looks.resize(i + 1, look);
        }
        looks[i] = look;
    }

    pub(super) fn changed_above(
        &self,
        basis: Basis,
        key: RowId,
        (hashes, looks): (&[u64], &[u64]),
        gap: f32,
        seen_from: f32,
    ) -> Option<(usize, f64)> {
        let wraps = |r: &&Reply| r.basis.is_some_and(|b| b.wraps_as(basis));
        let r = self.replies.get(&key).filter(wraps)?;
        let (mut found, mut bottom) = (None, -f64::from(gap));
        for (i, known) in r.rows.iter().enumerate().take(hashes.len()) {
            let Some(known) = known.filter(|k| k.hash == hashes[i]) else {
                break;
            };
            bottom += f64::from(gap) + f64::from(known.h * basis.scale);
            if bottom > f64::from(seen_from) {
                break;
            }
            if r.looks.get(i) != Some(&looks[i]) {
                found = Some((i, bottom));
            }
        }
        found
    }

    pub(super) fn beside(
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

    pub(super) fn span(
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
        let first = first.unwrap_or(if hi < 0. { 0 } else { hashes.len() });
        let end = end.max(first);
        if first == 0 && end == hashes.len() {
            return None;
        }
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
    use crate::chat::window::RowKind;

    const BASIS: Basis = Basis {
        scale: 1.,
        width: 500.,
        big: true,
        column: true,
    };
    const KEY: RowId = RowId::new(7, RowKind::Reply, 0);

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
        let s = b.span(BASIS, KEY, &hashes, 10., 1000., 1200.).unwrap();
        assert_eq!(s.shown, 20..25);
        assert_eq!(s.above, 20. * 40. + 19. * 10.);
        assert_eq!(s.below, 75. * 40. + 74. * 10.);
        let built = 5. * 40. + 4. * 10.;
        assert_eq!(
            s.above + 10. + built + 10. + s.below,
            100. * 40. + 99. * 10.
        );
    }

    #[test]
    fn a_streaming_tail_builds_only_the_tail_and_what_changed() {
        let (mut b, mut hashes) = laid(100);
        hashes[99] = 1000;
        hashes.push(1001);
        let s = b.span(BASIS, KEY, &hashes, 10., 4800., 5100.).unwrap();
        assert_eq!(s.shown, 96..101);
        assert_eq!(s.below, 0.);
        b.laid(BASIS, KEY, 100, 1001, 80.);
        b.laid(BASIS, KEY, 99, 1000, 40.);
        let s = b.span(BASIS, KEY, &hashes, 10., 4800., 5100.).unwrap();
        assert_eq!(s.shown, 96..101);
    }

    #[test]
    fn unknown_heights_build_everything_from_there() {
        let (b, hashes) = laid(20);
        let narrow = Basis {
            width: 400.,
            ..BASIS
        };
        assert_eq!(b.span(narrow, KEY, &hashes, 10., 0., 100.), None);
        let mut changed = hashes.clone();
        changed[10] = 99;
        let s = b.span(BASIS, KEY, &changed, 10., 300., 400.).unwrap();
        assert_eq!(
            (s.shown, s.above, s.below),
            (6..20, 6. * 40. + 5. * 10., 0.)
        );
        assert_eq!(
            b.span(
                BASIS,
                RowId::new(8, RowKind::Reply, 0),
                &hashes,
                10.,
                0.,
                100.
            ),
            None
        );
    }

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
        b.laid(half, KEY, 20, 20, 21.);
        let s = b.span(BASIS, KEY, &hashes, 10., 0., 100.).unwrap();
        assert_eq!(s.shown, 0..3);
        assert_eq!(s.below, 96. * 40. + 42. + 96. * 10.);
    }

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
        let mut other = hashes.clone();
        other[99] = 999;
        assert_eq!(b.beside(half, KEY, &other, 5., &shown, 900.), 0..0);
    }

    #[test]
    fn the_last_block_wholly_above_the_view_that_looks_other_is_found() {
        let (mut b, hashes) = laid(10);
        let was = vec![0; 10];
        for i in 0..10 {
            b.looks(KEY, i, 0);
        }
        let mut now = was.clone();
        (now[2], now[4]) = (1, 1);
        let seen = |looks: &[u64], from| b.changed_above(BASIS, KEY, (&hashes, looks), 10., from);
        assert_eq!(seen(&was, 1000.), None, "nothing looks other");
        assert_eq!(seen(&now, 1000.), Some((4, 5. * 40. + 4. * 10.)));
        assert_eq!(seen(&now, 240.), Some((4, 240.)), "it ends at the edge");
        assert_eq!(seen(&now, 239.), Some((2, 140.)), "the later one is seen");
        assert_eq!(seen(&now, 139.), None, "both are seen");
        let mut other = hashes.clone();
        other[3] = 99;
        let to_the_unknown = b.changed_above(BASIS, KEY, (&other, &now), 10., 1000.);
        assert_eq!(to_the_unknown, Some((2, 140.)), "no height from there on");
    }

    #[test]
    fn replies_that_left_the_thread_are_forgotten() {
        let (mut b, _) = laid(10);
        b.retain(&[RowId::new(1, RowKind::Reply, 0)]);
        assert!(b.replies.is_empty());
    }
}
