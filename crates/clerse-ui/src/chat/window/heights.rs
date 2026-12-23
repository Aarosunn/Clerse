//! Which of a thread's messages a frame builds. A message keeps the height it was last laid out at,
//! so everything out of view is one blank box; one not laid out yet has an estimate, and a few of
//! those are measured per frame.
//!
//! Px are screen px at the current scale. Heights are added up as `f64`: a long chat is a million
//! px tall, where the next `f32` is 0.06 px away.

use std::collections::HashMap;
use std::ops::Range;

use super::rows::RowId;

/// How far past each edge of the view messages are still built, as a share of its height.
pub(super) const OVERDRAW: f32 = 0.25;

/// Messages measured ahead per frame.
pub(super) const MEASURE_BATCH: usize = 16;

/// Block weight measured in one frame: gpui keeps the memory of its largest frame.
pub(super) const MEASURE_BUDGET: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Basis {
    /// Screen px per design px.
    pub scale: f32,
    /// In design px.
    pub width: f32,
    /// Main-thread type, and the text column beside the margin icons.
    pub big: bool,
    pub column: bool,
}

impl Basis {
    /// They differ in the zoom at most.
    pub fn wraps_as(self, other: Basis) -> bool {
        Basis { scale: 1., ..self } == Basis { scale: 1., ..other }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Height {
    Laid(f32),
    /// As laid out at another zoom, scaled to this one: laid out again when it is near the view,
    /// not measured before the zoom rests ([`Heights::rest`]).
    Scaled(f32),
    /// As laid out before the message changed out of view.
    Stale(f32),
    /// Never laid out like this: to be measured.
    Guess(f32),
}

impl Height {
    fn px(self) -> f32 {
        match self {
            Height::Laid(h) | Height::Scaled(h) | Height::Stale(h) | Height::Guess(h) => h,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Item(usize),
    /// The messages `range`, out of view: a blank box this tall.
    Blank(Range<usize>, f64),
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Plan {
    pub parts: Vec<Part>,
    /// Messages to measure beside the list, for the next frame.
    pub measure: Vec<usize>,
    /// The long reply to lay blocks out beside ([`Heights::in_parts`]).
    pub in_parts: Option<usize>,
    /// A message in view has only a guess and pushes what is below it: the next frame corrects
    /// that.
    pub pushes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Goal {
    /// 0 at the top, negative below.
    Stay(f32),
    Tail,
    /// Message `i` stands where the first one does at the top; at the tail if that comes first.
    Start(usize),
    /// Message `i` comes into view by the shortest way from this offset.
    Show(usize, f32),
}

/// Space above the first message, between two, and the view's height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub pad_top: f32,
    pub pad_bottom: f32,
    pub gap: f32,
    pub view: f32,
}

#[derive(Debug, Default)]
pub(super) struct Heights {
    basis: Option<Basis>,
    keys: Vec<RowId>,
    /// Parallel to `keys`.
    rows: Vec<Height>,
    /// The heights of the last frame's list, while its messages and basis are still these.
    drawn: Vec<f32>,
    /// Heights of another zoom are being measured: beside the list, however few, since only there a
    /// correction above the view does not move what shows.
    resettling: bool,
    in_parts: Option<usize>,
    /// The messages of the last frame with a guessed height above one already laid out in view.
    pushing: Vec<usize>,
    /// How much further down than planned the last frame showed what is below those.
    pushed: f64,
}

impl Heights {
    /// `changed(i)`: message `i` is not what it was when its height was taken; `guess(i)`: its
    /// height by the length of its text.
    pub fn update(
        &mut self,
        basis: Basis,
        keys: &[RowId],
        changed: impl Fn(usize) -> bool,
        guess: impl Fn(usize) -> f32,
    ) {
        let same_keys = self.keys == keys;
        if self.basis == Some(basis) && same_keys {
            for (i, row) in self.rows.iter_mut().enumerate() {
                if matches!(row, Height::Laid(_) | Height::Scaled(_)) && changed(i) {
                    *row = Height::Stale(row.px());
                }
            }
            return;
        }
        let ratio = match self.basis {
            Some(old) if old.scale > 0. => basis.scale / old.scale,
            _ => 1.,
        };
        let same_basis = self.basis == Some(basis);
        let same_wrap = self.basis.is_some_and(|b| b.wraps_as(basis));
        let old: HashMap<RowId, Height> = (self.keys.iter().copied())
            .zip(self.rows.drain(..))
            .collect();
        let last = (self.keys.last().copied(), keys.last().copied());
        self.rows = (keys.iter().enumerate())
            .map(|(i, k)| match old.get(k) {
                Some(h @ (Height::Laid(_) | Height::Scaled(_)))
                    if same_wrap
                        && !changed(i)
                        && (last.0 == last.1 || (Some(*k) != last.0 && Some(*k) != last.1)) =>
                {
                    match h {
                        Height::Laid(h) if same_basis => Height::Laid(*h),
                        h => Height::Scaled(h.px() * ratio),
                    }
                }
                Some(h @ (Height::Laid(_) | Height::Scaled(_) | Height::Stale(_)))
                    if same_wrap && same_keys =>
                {
                    Height::Stale(h.px() * ratio)
                }
                Some(h) => Height::Guess(h.px() * ratio),
                None => Height::Guess(guess(i)),
            })
            .collect();
        self.keys = keys.to_vec();
        self.basis = Some(basis);
        self.drawn.clear();
        self.pushing.clear();
        self.pushed = 0.;
    }

    /// Heights of another zoom are to be measured, of the messages `now(i)`.
    pub fn rest(&mut self, now: impl Fn(usize) -> bool) {
        for (i, row) in self.rows.iter_mut().enumerate() {
            if let Height::Scaled(h) = *row
                && now(i)
            {
                *row = Height::Guess(h);
                self.resettling = true;
            }
        }
    }

    /// Message `i`, a long reply, is in the next [`Self::plan`]'s list wherever it is, to lay
    /// blocks of it out beside it; nothing else is measured in that frame.
    pub fn in_parts(&mut self, i: usize) {
        self.in_parts = Some(i);
    }

    /// A part of message `key` that the last list left blank turned out `by` px taller.
    pub fn grow(&mut self, basis: Basis, key: RowId, by: f32) {
        if self.basis != Some(basis) {
            return;
        }
        if let Some(i) = self.place(key) {
            let (Height::Laid(h) | Height::Scaled(h) | Height::Stale(h) | Height::Guess(h)) =
                &mut self.rows[i];
            *h += by;
            if let Some(d) = self.drawn.get_mut(i) {
                *d += by;
            }
        }
    }

    pub fn px_of(&self, key: RowId) -> Option<f32> {
        Some(self.px_at(self.place(key)?))
    }

    pub fn px_at(&self, i: usize) -> f32 {
        self.rows.get(i).map_or(0., |r| r.px())
    }

    fn place(&self, key: RowId) -> Option<usize> {
        self.keys.iter().rposition(|k| *k == key)
    }

    pub fn laid(&mut self, basis: Basis, key: RowId, h: f32, in_list: bool) {
        if self.basis != Some(basis) {
            return;
        }
        if let Some(i) = self.place(key) {
            let pushing = self.pushing.iter().position(|p| *p == i);
            if in_list && let Some(at) = pushing {
                self.pushing.swap_remove(at);
                self.pushed += f64::from(h) - f64::from(self.rows[i].px());
            }
            self.rows[i] = Height::Laid(h);
            if in_list && let Some(d) = self.drawn.get_mut(i) {
                *d = h;
            }
        }
    }

    /// The list scrolls by this too, once: a message that came in from above was not as tall as
    /// guessed, and what was in view keeps its place.
    pub fn take_pushed(&mut self) -> f64 {
        std::mem::take(&mut self.pushed)
    }

    /// How much further down the message at the top of the view sits than in the last frame,
    /// because heights above it were corrected: the list scrolls by this.
    pub fn shift(&self, f: Frame, offset: f32) -> f64 {
        if self.drawn.len() != self.rows.len() {
            return 0.;
        }
        let (mut top, mut moved) = (f64::from(f.pad_top + offset), 0.);
        for (was, now) in self.drawn.iter().zip(&self.rows) {
            let (was, now) = (f64::from(*was), f64::from(now.px()));
            if top + was > 0. {
                break;
            }
            top += was + f64::from(f.gap);
            moved += now - was;
        }
        moved
    }

    fn content(&self, f: Frame) -> f64 {
        let rows: f64 = self.rows.iter().map(|r| f64::from(r.px())).sum();
        let gaps = self.rows.len().saturating_sub(1) as f64 * f64::from(f.gap);
        f64::from(f.pad_top) + rows + gaps + f64::from(f.pad_bottom)
    }

    pub fn offset(&self, f: Frame, goal: Goal) -> f32 {
        let end = (f64::from(f.view) - self.content(f)).min(0.) as f32;
        let above = |i| {
            let rows = self.rows.iter().take(i);
            rows.map(|r| f64::from(r.px()) + f64::from(f.gap))
                .sum::<f64>() as f32
        };
        match goal {
            Goal::Stay(at) => at.clamp(end, 0.),
            Goal::Tail => end,
            Goal::Start(i) => (-above(i)).max(end),
            Goal::Show(i, from) => {
                let top = f.pad_top + above(i);
                let h = self.rows.get(i).map_or(0., |r| r.px());
                let at = if top + from < 0. {
                    -top
                } else if top + h + from > f.view {
                    f.view - top - h
                } else {
                    from
                };
                at.clamp(end, 0.)
            }
        }
    }

    /// Each message's top, in px below the top of the view, by the heights the last `plan` went by.
    pub fn tops(&self, f: Frame, offset: f32) -> Vec<f32> {
        let mut top = f64::from(f.pad_top + offset);
        (self.rows.iter())
            .map(|r| {
                let at = top as f32;
                top += f64::from(r.px()) + f64::from(f.gap);
                at
            })
            .collect()
    }

    /// `keep`: a message built wherever it is, as a scroll lands on it. `weight(i)`: layout cost of
    /// message `i`.
    pub fn plan(
        &mut self,
        f: Frame,
        offset: f32,
        keep: Option<usize>,
        weight: impl Fn(usize) -> usize,
    ) -> Plan {
        let (margin, view, gap) = (
            f64::from(f.view * OVERDRAW),
            f64::from(f.view),
            f64::from(f.gap),
        );
        let (mut to_measure, mut guess_weight) = (0usize, 0usize);
        for (i, r) in self.rows.iter().enumerate() {
            if matches!(r, Height::Guess(_)) {
                to_measure += 1;
                guess_weight = guess_weight.saturating_add(weight(i).max(1));
            }
        }
        self.resettling &= to_measure > 0;
        let in_parts = self.in_parts.take();
        let at_once = to_measure <= MEASURE_BATCH
            && guess_weight <= MEASURE_BUDGET
            && !self.resettling
            && in_parts.is_none();
        let mut plan = Plan {
            in_parts,
            ..Default::default()
        };
        // At its tail gpui holds the list by its end, and at a message by that one.
        let by_offset = keep.is_none() && offset > self.offset(f, Goal::Tail);
        self.pushing.clear();
        // Guesses in view with nothing laid out below them so far.
        let mut last: Vec<usize> = vec![];
        let mut waiting: Vec<(f64, usize)> = vec![];
        let mut top = f64::from(f.pad_top + offset);
        for (i, row) in self.rows.iter().enumerate() {
            let h = f64::from(row.px());
            let bottom = top + h;
            let away = (-bottom).max(top - view);
            let guess = matches!(row, Height::Guess(_));
            let unseen_above = guess && by_offset && bottom <= 0.;
            if !unseen_above
                && (away <= margin || keep == Some(i) || in_parts == Some(i) || (guess && at_once))
            {
                plan.parts.push(Part::Item(i));
                if guess && by_offset && bottom > 0. {
                    last.push(i);
                } else if !guess && bottom > 0. && top < view {
                    self.pushing.append(&mut last);
                }
            } else {
                if guess {
                    waiting.push((away, i));
                }
                match plan.parts.last_mut() {
                    Some(Part::Blank(range, blank)) => {
                        range.end = i + 1;
                        *blank += gap + h;
                    }
                    _ => plan.parts.push(Part::Blank(i..i + 1, h)),
                }
            }
            top = bottom + gap;
        }
        plan.pushes = !self.pushing.is_empty();
        if in_parts.is_some() {
            waiting.clear();
        }
        waiting.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut budget = 0usize;
        for (_, i) in waiting {
            if plan.measure.len() >= MEASURE_BATCH {
                break;
            }
            let w = weight(i).max(1);
            if !plan.measure.is_empty() && budget + w > MEASURE_BUDGET {
                break;
            }
            budget += w;
            plan.measure.push(i);
        }
        self.drawn = self.rows.iter().map(|r| r.px()).collect();
        plan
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
    const FRAME: Frame = Frame {
        pad_top: 10.,
        pad_bottom: 10.,
        gap: 5.,
        view: 400.,
    };

    fn keys(n: i64) -> Vec<RowId> {
        (0..n).map(|i| (i, 0, 0)).collect()
    }

    fn measured(n: i64) -> Heights {
        let mut h = Heights::default();
        h.update(BASIS, &keys(n), |_| false, |_| 50.);
        for k in keys(n) {
            h.laid(BASIS, k, 95., false);
        }
        h
    }

    fn built(p: &Plan) -> Vec<usize> {
        (p.parts.iter())
            .filter_map(|p| match p {
                Part::Item(i) => Some(*i),
                Part::Blank(..) => None,
            })
            .collect()
    }

    #[test]
    fn a_measured_thread_builds_what_is_near_the_view_and_blanks_the_rest() {
        let mut h = measured(100);
        let p = h.plan(FRAME, -2010., None, |_| 1);
        assert_eq!(built(&p), (19..=25).collect::<Vec<_>>());
        assert!(p.measure.is_empty());
        assert_eq!(p.parts[0], Part::Blank(0..19, 19. * 95. + 18. * 5.));
        let below = Part::Blank(26..100, 74. * 95. + 73. * 5.);
        assert_eq!(p.parts.last(), Some(&below));
        assert!(built(&h.plan(FRAME, -2010., Some(90), |_| 1)).contains(&90));
    }

    #[test]
    fn a_long_unmeasured_thread_is_measured_a_batch_per_frame_nearest_first() {
        let mut h = Heights::default();
        h.update(BASIS, &keys(200), |_| false, |_| 95.);
        let mut frames = 0;
        loop {
            let at = h.offset(FRAME, Goal::Tail);
            let p = h.plan(FRAME, at, None, |_| 1);
            let b = built(&p);
            assert!(b.len() + p.measure.len() <= 2 * MEASURE_BATCH, "{b:?}");
            assert!(b.contains(&199), "the tail shows from the first frame");
            if p.measure.is_empty() {
                break;
            }
            let near = p.measure[0];
            assert!(
                p.measure.iter().all(|i| *i <= near),
                "nearest the view first"
            );
            for i in b.iter().chain(&p.measure) {
                h.laid(BASIS, (*i as i64, 0, 0), 120., b.contains(i));
            }
            frames += 1;
            assert!(frames < 20, "it ends");
        }
        let mut short = Heights::default();
        short.update(BASIS, &keys(16), |_| false, |_| 95.);
        assert_eq!(built(&short.plan(FRAME, 0., None, |_| 1)).len(), 16);
    }

    #[test]
    fn heavy_replies_are_measured_within_the_per_frame_block_budget() {
        let mut h = Heights::default();
        h.update(BASIS, &keys(12), |_| false, |_| 2000.);
        let at = h.offset(FRAME, Goal::Tail);
        let p = h.plan(FRAME, at, None, |_| 200);
        assert_eq!(built(&p), vec![11], "only the visible reply is in the list");
        assert_eq!(
            p.measure,
            vec![10],
            "at most one heavy reply beside per frame"
        );

        let mut mid = Heights::default();
        mid.update(BASIS, &keys(10), |_| false, |_| 2000.);
        let at = mid.offset(FRAME, Goal::Tail);
        let p = mid.plan(FRAME, at, None, |_| 20);
        assert_eq!(p.measure, vec![8, 7, 6]);
    }

    #[test]
    fn heights_of_another_zoom_are_measured_beside_the_list_at_rest() {
        let half = Basis {
            scale: 0.5,
            ..BASIS
        };
        let mut h = measured(12);
        h.plan(FRAME, 0., None, |_| 1);
        h.update(half, &keys(12), |_| false, |_| 50.);
        let at = h.offset(FRAME, Goal::Tail);
        assert!(
            h.plan(FRAME, at, None, |_| 1).measure.is_empty(),
            "it moves"
        );
        h.rest(|i| i > 0);
        h.in_parts(0);
        let p = h.plan(FRAME, at, None, |_| 1);
        assert!(built(&p).contains(&0) && p.measure.is_empty());
        h.grow(half, (0, 0, 0), 3.);
        assert_eq!(h.px_of((0, 0, 0)), Some(50.5));
        assert_eq!(h.shift(FRAME, at), 0., "the list corrects for it by itself");
        let p = h.plan(FRAME, at, None, |_| 1);
        assert!(!p.measure.is_empty() && !built(&p).contains(&p.measure[0]));
    }

    #[test]
    fn corrected_heights_above_the_view_do_not_move_what_shows() {
        let mut h = measured(100);
        h.plan(FRAME, -2010., None, |_| 1);
        assert_eq!(h.shift(FRAME, -2010.), 0.);
        h.laid(BASIS, (3, 0, 0), 125., false);
        h.laid(BASIS, (60, 0, 0), 195., false);
        assert_eq!(h.shift(FRAME, -2010.), 30.);
        h.plan(FRAME, -2040., None, |_| 1);
        h.laid(BASIS, (4, 0, 0), 145., true);
        assert_eq!(h.shift(FRAME, -2040.), 0.);
    }

    /// A wheel right after the start is faster than the measuring: each step moves the messages that
    /// were in view by itself and no more, in the end.
    #[test]
    fn a_message_that_comes_in_with_a_guess_does_not_move_the_ones_in_view() {
        for real in [340_f32, 20.] {
            let mut h = Heights::default();
            h.update(BASIS, &keys(200), |_| false, |_| 95.);
            let mut at = h.offset(FRAME, Goal::Tail);
            let frame = |h: &mut Heights, at: f32| {
                let p = h.plan(FRAME, at, None, |_| 60);
                let list = built(&p);
                for i in list.iter().chain(&p.measure) {
                    h.laid(BASIS, (*i as i64, 0, 0), real, list.contains(i));
                }
                h.shift(FRAME, at) + h.take_pushed()
            };
            for _ in 0..4 {
                frame(&mut h, at);
                at = h.offset(FRAME, Goal::Tail);
            }
            let mut held = 0;
            for step in 0..40 {
                let tops = h.tops(FRAME, at);
                let shown = |i: &usize| tops[*i] < 200. && matches!(h.rows[*i], Height::Laid(_));
                let seen = (0..200).rev().find(shown);
                at += 190.;
                at -= frame(&mut h, at) as f32;
                // A step can leave nothing in view that was there before.
                let Some(seen) = seen else { continue };
                let off = h.tops(FRAME, at)[seen] - tops[seen] - 190.;
                assert!(off.abs() < 0.1, "{real}, step {step}: {off} px too far");
                held += 1;
            }
            assert!(held > 20, "{real}: {held}");
        }
    }

    #[test]
    fn heights_outlive_new_messages_and_scale_with_the_zoom() {
        let mut h = measured(100);
        h.update(BASIS, &keys(101), |_| false, |_| 50.);
        let guesses = |h: &Heights| {
            (h.rows.iter().enumerate())
                .filter(|(_, r)| matches!(r, Height::Guess(_)))
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        assert_eq!(guesses(&h), vec![99, 100]);
        let half = Basis {
            scale: 0.5,
            ..BASIS
        };
        h.update(half, &keys(101), |_| false, |_| 50.);
        assert_eq!(h.rows[7], Height::Scaled(47.5));
        assert_eq!(guesses(&h), vec![99, 100], "only what never was laid out");
        h.laid(BASIS, (7, 0, 0), 95., false);
        assert_eq!(h.rows[7], Height::Scaled(47.5));
        let half_frame = Frame {
            view: 200.,
            ..FRAME
        };
        assert!(built(&h.plan(half_frame, -350., None, |_| 1)).contains(&7));
        h.laid(half, (7, 0, 0), 48., true);
        assert_eq!(h.rows[7], Height::Laid(48.));
        h.update(half, &keys(102), |_| false, |_| 50.);
        assert_eq!(
            (h.rows[7], h.rows[8]),
            (Height::Laid(48.), Height::Scaled(47.5))
        );
        let narrow = Basis {
            width: 400.,
            ..half
        };
        h.update(narrow, &keys(102), |_| false, |_| 50.);
        assert_eq!(h.rows[8], Height::Guess(47.5));
    }

    #[test]
    fn zooming_out_and_back_step_by_step_keeps_the_heights() {
        let mut h = measured(20);
        for pct in (100..200).chain((100..=200).rev()) {
            let scale = pct as f32 / 100.;
            h.update(Basis { scale, ..BASIS }, &keys(20), |_| false, |_| 50.);
        }
        assert!((h.rows[3].px() - 95.).abs() < 0.01, "{:?}", h.rows[3]);
        h.update(Basis { scale: 2., ..BASIS }, &keys(20), |i| i == 4, |_| 50.);
        assert!(matches!(h.rows[4], Height::Stale(_)), "{:?}", h.rows[4]);
    }

    #[test]
    fn a_message_that_changed_out_of_view_waits_until_it_is_near() {
        let mut h = measured(100);
        h.update(BASIS, &keys(100), |i| i == 2, |_| 50.);
        assert_eq!(h.rows[2], Height::Stale(95.));
        let p = h.plan(FRAME, -2010., None, |_| 1);
        assert!(p.measure.is_empty() && !built(&p).contains(&2));
        assert!(built(&h.plan(FRAME, 0., None, |_| 1)).contains(&2));
        h.update(BASIS, &keys(101), |_| false, |_| 50.);
        assert_eq!(h.rows[2], Height::Guess(95.));
    }

    #[test]
    fn tops_follow_the_heights_and_the_offset() {
        let h = measured(3);
        assert_eq!(h.tops(FRAME, -50.), vec![-40., 60., 160.]);
    }

    #[test]
    fn the_list_scrolls_to_a_message_by_the_shortest_way() {
        let h = measured(100);
        assert_eq!(h.offset(FRAME, Goal::Tail), 400. - 10_015.);
        assert_eq!(h.offset(FRAME, Goal::Stay(50.)), 0., "not past the top");
        assert_eq!(h.offset(FRAME, Goal::Show(20, -3000.)), -2010.);
        assert_eq!(h.offset(FRAME, Goal::Show(20, 0.)), 400. - 2105.);
        assert_eq!(h.offset(FRAME, Goal::Show(20, -1900.)), -1900.);
    }
}
