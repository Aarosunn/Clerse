use std::ops::Range;

use clerse_theme::components::{Block, BlockSpan, Blocks, NOTE_BLOCK_GAP, NOTE_LINE, block_bytes};
use clerse_theme::tokens::TYPE_BODY;

use super::heights::MEASURE_BUDGET;

const LETTER_W: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    height: f32,
    laid: bool,
}

#[derive(Debug, Default)]
pub(super) struct PageRows {
    rows: Vec<Row>,
    width: f32,
}

impl PageRows {
    pub(super) fn wrap_at(&mut self, width: f32) {
        if self.width != width {
            self.width = width;
            self.rows.iter_mut().for_each(|r| r.laid = false);
        }
    }

    pub(super) fn follow(&mut self, was: &Blocks, now: &Blocks) {
        let same = |(a, b): &(&Block, &Block)| a == b;
        let head = was.iter().zip(now).take_while(same).count();
        let most = was.len().min(now.len()) - head;
        let ends = was.iter().rev().zip(now.iter().rev());
        let tail = ends.take(most).take_while(same).count();
        let letters = (self.width / (TYPE_BODY * LETTER_W)).max(1.);
        let new = now.iter().take(now.len() - tail).skip(head).map(|b| Row {
            height: (block_bytes(b) as f32 / letters).ceil().max(1.) * TYPE_BODY * NOTE_LINE,
            laid: false,
        });
        self.rows.splice(head..was.len() - tail, new);
    }

    pub(super) fn laid(&mut self, i: usize, height: f32) -> f32 {
        let was = std::mem::replace(&mut self.rows[i], Row { height, laid: true });
        height - was.height
    }

    pub(super) fn top(&self, i: usize) -> f64 {
        let above = self.rows.iter().take(i);
        above
            .map(|r| f64::from(r.height) + f64::from(NOTE_BLOCK_GAP))
            .sum()
    }

    pub(super) fn span(&self, seen: Range<f64>) -> BlockSpan {
        let gap = f64::from(NOTE_BLOCK_GAP);
        let step = |r: &Row| f64::from(r.height) + gap;
        let mut above = 0.;
        let start = (self.rows.iter())
            .take_while(|r| {
                let over = above + step(r) - gap < seen.start;
                above += if over { step(r) } else { 0. };
                over
            })
            .count();
        let mut top = above;
        let near = self.rows[start..].iter().take_while(|r| {
            let near = top <= seen.end;
            top += step(r);
            near
        });
        let shown = start..start + near.count();
        let below: f64 = self.rows[shown.end..].iter().map(step).sum();
        BlockSpan {
            beside: self.next_guesses(&shown),
            shown,
            above: (above - gap).max(0.),
            below: (below - gap).max(0.),
        }
    }

    fn next_guesses(&self, shown: &Range<usize>) -> Range<usize> {
        let guess = |r: &Row| !r.laid;
        if let Some(last) = self.rows[..shown.start].iter().rposition(guess) {
            return (last + 1).saturating_sub(MEASURE_BUDGET)..last + 1;
        }
        match self.rows[shown.end..].iter().position(guess) {
            Some(i) => shown.end + i..self.rows.len().min(shown.end + i + MEASURE_BUDGET),
            None => 0..0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_theme::components::Inline;

    const LINE: f32 = TYPE_BODY * NOTE_LINE;
    const GAP: f32 = NOTE_BLOCK_GAP;

    fn paragraphs(words: impl IntoIterator<Item = String>) -> Blocks {
        let paragraph = |w| Block::Paragraph(vec![Inline::plain(w)]);
        words.into_iter().map(paragraph).collect::<Vec<_>>().into()
    }

    fn numbered(n: usize) -> Blocks {
        paragraphs((0..n).map(|i| i.to_string()))
    }

    fn rows_of(blocks: &Blocks, height: f32) -> PageRows {
        let mut rows = PageRows::default();
        rows.wrap_at(700.);
        rows.follow(&Blocks::default(), blocks);
        for i in 0..blocks.len() {
            rows.laid(i, height);
        }
        rows
    }

    #[test]
    fn only_what_is_near_the_view_is_built_and_blanks_stand_for_the_rest() {
        let rows = rows_of(&numbered(100), 40.);
        let span = |seen| {
            let s = rows.span(seen);
            assert_eq!(s.beside, 0..0);
            (s.shown, s.above, s.below)
        };
        assert_eq!(span(0. ..100.), (0..3, 0., 97. * 50. - 10.));
        assert_eq!(span(1000. ..1200.), (20..25, 990., 75. * 50. - 10.));
        assert_eq!(span(1041. ..1199.), (21..24, 1040., 76. * 50. - 10.));
        assert_eq!(span(4940. ..9000.), (98..100, 98. * 50. - 10., 0.));
        assert_eq!(span(9000. ..9100.), (100..100, 4990., 0.));
        let empty = PageRows::default().span(0. ..100.);
        assert_eq!((empty.shown, empty.above, empty.below), (0..0, 0., 0.));
    }

    #[test]
    fn guesses_above_the_view_are_measured_first_and_the_nearest_of_them() {
        let blocks = numbered(300);
        let mut rows = PageRows::default();
        rows.wrap_at(700.);
        rows.follow(&Blocks::default(), &blocks);
        let step = f64::from(LINE + GAP);
        let seen = 100. * step + 5. ..102. * step + 5.;
        let mut order = vec![];
        loop {
            let s = rows.span(seen.clone());
            assert_eq!(s.shown, 100..103);
            if s.beside.is_empty() {
                break;
            }
            order.push(s.beside.clone());
            for i in s.beside {
                assert_eq!(rows.laid(i, LINE), 0.);
            }
        }
        assert_eq!(
            order,
            [36..100, 0..36, 103..167, 167..231, 231..295, 295..300]
        );
    }

    #[test]
    fn a_change_forgets_only_the_blocks_that_changed() {
        let words = |list: &[&str]| paragraphs(list.iter().copied().map(String::from));
        let was = words(&["a", "b", "c", "b"]);
        let after = |now: &[&str]| {
            let mut rows = rows_of(&was, 40.);
            rows.follow(&was, &words(now));
            rows.rows.iter().map(|r| r.laid).collect::<Vec<_>>()
        };
        assert_eq!(after(&["a", "b", "c", "b"]), [true; 4]);
        assert_eq!(after(&["a", "x", "c", "b"]), [true, false, true, true]);
        assert_eq!(after(&["x", "a", "b", "c", "b"])[..2], [false, true]);
        assert_eq!(after(&["a", "b", "c", "b", "b"]).len(), 5);
        assert_eq!(after(&["a", "b"]), [true; 2]);
        assert_eq!(after(&[]), [true; 0]);
    }

    #[test]
    fn another_width_keeps_the_heights_as_guesses() {
        let mut rows = rows_of(&numbered(3), 40.);
        rows.wrap_at(700.);
        assert_eq!(rows.span(0. ..10.).beside, 0..0);
        rows.wrap_at(500.);
        let s = rows.span(0. ..10.);
        assert_eq!((s.shown, s.beside, s.below), (0..1, 1..3, 90.));
        assert_eq!(rows.laid(2, 60.), 20.);
    }

    #[test]
    fn a_long_block_is_guessed_taller() {
        let blocks = paragraphs([10, 100, 101, 0].map(|n| "a".repeat(n)));
        let mut rows = PageRows::default();
        rows.wrap_at(100. * TYPE_BODY * LETTER_W);
        rows.follow(&Blocks::default(), &blocks);
        let heights = rows.rows.iter().map(|r| r.height).collect::<Vec<_>>();
        assert_eq!(heights, [LINE, LINE, 2. * LINE, LINE]);
    }
}
