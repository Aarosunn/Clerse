use std::collections::HashMap;
use std::convert::Infallible;
use std::ops::Range;
use std::time::Duration;

use clerse_theme::components::{Blocks, NewParts, Place, same_ends};
use clerse_theme::motion;
use gpui::AvailableSpace;

use super::*;
use crate::markdown::texts;

struct Line {
    place: Place,
    words: String,
}

fn lines(blocks: &Blocks) -> Vec<Line> {
    let texts = blocks.iter().flat_map(|b| texts(std::slice::from_ref(b)));
    let mut found = vec![];
    for (text, runs) in texts.enumerate() {
        let mut at = 0;
        for words in runs.concat().split('\n') {
            if !words.trim().is_empty() {
                found.push(Line {
                    place: Place { text, at },
                    words: words.into(),
                });
            }
            at += words.len() + 1;
        }
    }
    found
}

fn those_there_once(lines: &[Line], within: Range<usize>) -> HashMap<&str, usize> {
    let mut times: HashMap<&str, (usize, usize)> = HashMap::new();
    for i in within {
        times.entry(&lines[i].words).or_insert((i, 0)).1 += 1;
    }
    let once = times.into_iter().filter(|(_, (_, times))| *times == 1);
    once.map(|(words, (i, _))| (words, i)).collect()
}

fn longest_rising(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut ends: Vec<usize> = vec![];
    let mut before = vec![];
    for (n, (_, to)) in pairs.iter().enumerate() {
        let len = ends.partition_point(|end| pairs[*end].1 < *to);
        before.push(len.checked_sub(1).map(|shorter| ends[shorter]));
        match ends.get_mut(len) {
            Some(end) => *end = n,
            None => ends.push(n),
        }
    }
    let run = std::iter::successors(ends.last().copied(), |n| before[*n]);
    let mut run: Vec<_> = run.map(|n| pairs[n]).collect();
    run.reverse();
    run
}

fn same_lines(was: &[Line], now: &[Line]) -> Vec<(usize, usize)> {
    let (head, tail) = same_ends(was.iter().map(|l| &l.words), now.iter().map(|l| &l.words));
    let (was_tail, now_tail) = (was.len() - tail, now.len() - tail);
    let there_now = those_there_once(now, head..now_tail);
    let mut moved: Vec<_> = (those_there_once(was, head..was_tail).into_iter())
        .filter_map(|(words, from)| Some((from, *there_now.get(words)?)))
        .collect();
    moved.sort_unstable();
    (0..head)
        .map(|i| (i, i))
        .chain(longest_rising(&moved))
        .chain((0..tail).map(|i| (was_tail + i, now_tail + i)))
        .collect()
}

pub(super) struct Stays {
    pub(super) place: Place,
    pub(super) under_top: Pixels,
}

impl ThreadWindow {
    pub(super) fn is_scrolled(&self) -> bool {
        self.scroll.offset().y < px(0.)
    }

    pub(super) fn line_that_stays(
        &self,
        was: &Blocks,
        now: &Blocks,
        row_of: impl Fn(Place) -> Option<Range<Pixels>>,
    ) -> Option<Stays> {
        let card = self.scroll.bounds();
        let top = card.top() - self.scroll.offset().y;
        let (was, now) = (lines(was), lines(now));
        let mut last_above = None;
        for (from, to) in same_lines(&was, &now) {
            let Line { place, words } = &was[from];
            let end = Place {
                at: place.at + words.len(),
                ..*place
            };
            let (Some(first_row), Some(last_row)) = (row_of(*place), row_of(end)) else {
                continue;
            };
            let under_top = (first_row.start + first_row.end) / 2. - top;
            if under_top >= card.size.height {
                break;
            }
            last_above = Some(Stays {
                place: now[to].place,
                under_top,
            });
            if last_row.end > top {
                break;
            }
        }
        last_above
    }

    pub(super) fn scroll_back_to(&self, line: &Stays, middle: Pixels) {
        let scrolled = middle - self.scroll.bounds().top() - line.under_top;
        self.scroll.set_offset(point(px(0.), -scrolled.max(px(0.))));
    }

    pub(super) fn lay_out_note_page<R>(
        &mut self,
        read: impl FnOnce(&App) -> R,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> R {
        let card = self.scroll.bounds();
        let mut page = (div().w(card.size.width).flex().flex_col())
            .children(self.note_page())
            .into_any_element();
        let space = card.size.map(AvailableSpace::Definite);
        let Err(found) = window.transact(|window| {
            page.prepaint_as_root(card.origin, space, window, cx);
            Err::<Infallible, _>(read(cx))
        });
        self.take_heights();
        found
    }
}

pub(super) fn redraw_when_out(new: &NewParts, cx: &mut Context<ThreadWindow>) {
    if new.is_empty() {
        return;
    }
    let lit = Duration::from_millis(motion::NEW_PART.ms);
    cx.spawn(async move |t, cx| {
        cx.background_executor().timer(lit).await;
        t.update(cx, |_, cx| cx.notify()).ok();
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(was: &str, now: &str) -> Vec<(usize, usize)> {
        let lines = |text: &str| {
            let line = |c: char| Line {
                place: Place { text: 0, at: 0 },
                words: c.into(),
            };
            text.chars().map(line).collect::<Vec<_>>()
        };
        same_lines(&lines(was), &lines(now))
    }

    #[test]
    fn lines_are_found_again_in_their_order() {
        assert_eq!(same("", ""), []);
        assert_eq!(same("ab", ""), []);
        assert_eq!(same("ab", "ab"), [(0, 0), (1, 1)]);
        assert_eq!(same("ab", "xab"), [(0, 1), (1, 2)]);
        assert_eq!(same("abcd", "xabycdz"), [(0, 1), (1, 2), (2, 4), (3, 5)]);
        assert_eq!(same("abcd", "xbcdaz"), [(1, 1), (2, 2), (3, 3)], "a moved");
        assert_eq!(same("a--b", "x--a-b"), [(0, 3), (2, 4), (3, 5)]);
        let all_five = [(0, 2), (1, 3), (2, 4), (3, 5), (4, 6)];
        assert_eq!(same("a-b-c", "x-a-b-cz"), all_five);
        let between = [(0, 1), (1, 3), (2, 4), (3, 5), (4, 6)];
        assert_eq!(same("a---b", "xay---bz"), between);
        assert_eq!(same("--", "---"), [(0, 0), (1, 1)]);
    }

    #[test]
    fn a_line_knows_its_text_and_where_it_begins() {
        let blocks = crate::markdown::parse("a\n\n- b *c*\nd\n\n```\né\n\nf\n```", false).into();
        let found: Vec<_> = (lines(&blocks).into_iter())
            .map(|l| (l.place.text, l.place.at, l.words))
            .collect();
        let line = |text, at, words: &str| (text, at, words.to_string());
        let code = [line(2, 0, "é"), line(2, 4, "f")];
        assert_eq!(
            found[..3],
            [line(0, 0, "a"), line(1, 0, "b c"), line(1, 4, "d")]
        );
        assert_eq!(found[3..], code);
    }
}
