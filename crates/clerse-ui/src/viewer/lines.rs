use std::collections::HashMap;
use std::ops::Range;

use clerse_theme::components::same_ends;

const LINE_END: &str = "\n";
const LINE_END_WITH_RETURN: &str = "\r\n";

#[derive(Debug, Clone, PartialEq)]
struct Change {
    old: Range<usize>,
    new: Range<usize>,
}

fn lines(text: &str) -> Vec<&str> {
    text.split(LINE_END).collect()
}

fn changes(was: &[&str], now: &[&str]) -> Vec<Change> {
    let mut found = vec![];
    let mut open = vec![(0..was.len(), 0..now.len())];
    while let Some((mut old, mut new)) = open.pop() {
        let (head, tail) = same_ends(was[old.clone()].iter(), now[new.clone()].iter());
        old = old.start + head..old.end - tail;
        new = new.start + head..new.end - tail;
        if old.is_empty() && new.is_empty() {
            continue;
        }
        let fixed = fixed_points(&was[old.clone()], &now[new.clone()]);
        if fixed.is_empty() {
            found.push(Change { old, new });
            continue;
        }
        let mut from = (old.start, new.start);
        for (i, k) in fixed {
            let (i, k) = (old.start + i, new.start + k);
            open.push((from.0..i, from.1..k));
            from = (i + 1, k + 1);
        }
        open.push((from.0..old.end, from.1..new.end));
    }
    found.sort_by_key(|c| (c.old.start, c.new.start));
    found
}

pub(crate) fn unchanged(was: &[&str], now: &[&str]) -> Vec<(usize, usize)> {
    let mut pairs = vec![];
    let mut from = (0, 0);
    for Change { old, new } in changes(was, now) {
        pairs.extend((from.0..old.start).zip(from.1..new.start));
        from = (old.end, new.end);
    }
    pairs.extend((from.0..was.len()).zip(from.1..now.len()));
    pairs
}

#[derive(Default, Clone, Copy)]
struct Seen {
    times: usize,
    last: usize,
}

fn fixed_points(was: &[&str], now: &[&str]) -> Vec<(usize, usize)> {
    let mut seen: HashMap<&str, [Seen; 2]> = HashMap::new();
    for (side, lines) in [was, now].into_iter().enumerate() {
        for (last, line) in lines.iter().enumerate() {
            let of_line = &mut seen.entry(line).or_default()[side];
            *of_line = Seen {
                times: of_line.times + 1,
                last,
            };
        }
    }
    let mut once_in_both: Vec<_> = (seen.values())
        .filter(|sides| sides.iter().all(|s| s.times == 1))
        .map(|[old, new]| (old.last, new.last))
        .collect();
    once_in_both.sort_unstable();
    longest_rising(&once_in_both)
}

fn longest_rising(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut last_of_length: Vec<usize> = vec![];
    let mut before = vec![None; pairs.len()];
    for (i, (_, new)) in pairs.iter().enumerate() {
        let length = last_of_length.partition_point(|&last| pairs[last].1 < *new);
        before[i] = length.checked_sub(1).map(|shorter| last_of_length[shorter]);
        last_of_length.splice(length..last_of_length.len().min(length + 1), [i]);
    }
    let last = last_of_length.last().copied();
    let mut found: Vec<_> = std::iter::successors(last, |&i| before[i])
        .map(|i| pairs[i])
        .collect();
    found.reverse();
    found
}

pub(super) fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let (base, ours, theirs) = (lines(base), lines(ours), lines(theirs));
    let mut own = changes(&base, &ours).into_iter().peekable();
    let mut other = changes(&base, &theirs).into_iter().peekable();
    let mut merged: Vec<&str> = vec![];
    let mut done = 0;
    let place = |c: &Change| (c.old.start, c.old.end);
    loop {
        let own_is_next = match (own.peek(), other.peek()) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(a), Some(b)) if a.old == b.old => {
                if ours[a.new.clone()] != theirs[b.new.clone()] {
                    return None;
                }
                own.next();
                false
            }
            (Some(a), Some(b)) => {
                let own_is_first = place(a) < place(b);
                let (first, second) = if own_is_first { (a, b) } else { (b, a) };
                if second.old.start < first.old.end {
                    return None;
                }
                own_is_first
            }
        };
        let (change, text) = match own_is_next {
            true => (own.next()?, &ours),
            false => (other.next()?, &theirs),
        };
        merged.extend(&base[done..change.old.start]);
        merged.extend(&text[change.new]);
        done = change.old.end;
    }
    merged.extend(&base[done..]);
    Some(merged.join(LINE_END))
}

pub(super) fn without_returns(raw: &str) -> String {
    raw.replace(LINE_END_WITH_RETURN, LINE_END)
}

pub(super) fn with_line_ends_of(raw: &str, text: &str) -> String {
    let mut ends: Vec<&str> = (raw.split_inclusive(LINE_END))
        .filter(|line| line.ends_with(LINE_END))
        .map(|line| match line.ends_with(LINE_END_WITH_RETURN) {
            true => LINE_END_WITH_RETURN,
            false => LINE_END,
        })
        .collect();
    let usual = ends.first().copied().unwrap_or(LINE_END);
    ends.push(usual);
    let was = without_returns(raw);
    let (was, now) = (lines(&was), lines(text));
    let mut ends_now = vec![];
    let mut done = 0;
    for Change { old, new } in changes(&was, &now) {
        ends_now.extend(&ends[done..old.start]);
        let kept = new.len().min(old.len());
        ends_now.extend(&ends[old.start..old.start + kept]);
        ends_now.resize(new.end, usual);
        done = old.end;
    }
    ends_now.extend(&ends[done..]);
    ends_now.pop();
    let ends_now = ends_now.into_iter().chain([""]);
    now.into_iter()
        .zip(ends_now)
        .flat_map(|(line, end)| [line, end])
        .collect()
}

pub(crate) fn place_after(at: usize, was: &str, now: &str) -> usize {
    let line = was[..at].matches(LINE_END).count();
    let column = at - was[..at].rfind(LINE_END).map_or(0, |end| end + 1);
    let (was, now) = (lines(was), lines(now));
    let mut line_now = line;
    for Change { old, new } in changes(&was, &now) {
        if old.end <= line {
            line_now = new.end + (line - old.end);
        } else if old.start <= line {
            line_now = (new.start + (line - old.start)).min(new.end);
        }
    }
    let line_now = line_now.min(now.len() - 1);
    let before: usize = (now[..line_now].iter())
        .map(|line| line.len() + LINE_END.len())
        .sum();
    before + column.min(now[line_now].len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn changes_of_other_lines_are_put_together() {
        let table = [
            ("a\nb\nc", "A\nb\nc", "a\nb\nC", Some("A\nb\nC")),
            ("a\nb\nc", "A\nb\nc", "a\nB\nc", Some("A\nB\nc")),
            ("a\nb\nc", "a\nB\nc", "A\nb\nc", Some("A\nB\nc")),
            ("a\nb\nc", "a\nB\nc", "a\nx\nC", None),
            ("a\nb\nc", "a\nB\nc", "a\nc", None),
            ("a\nb\nc", "a\nB\nc", "a\nB\nC", None),
            ("a\nb", "a\nx\nb", "a\ny\nb", None),
            ("a\nb", "a\nx\nb", "a\nx\nb", Some("a\nx\nb")),
            ("a\nb", "x\na\nb", "a\nb\ny", Some("x\na\nb\ny")),
            ("a\nb\n", "a\nb\nx", "a\nb\ny\n", Some("a\nb\ny\nx")),
            ("a\nb\nc\nd", "a\nd", "a\nb\nx\nc\nd", None),
            ("a\nb\nc", "a\nx\nb\nc", "a\nB\nc", Some("a\nx\nB\nc")),
            ("", "x", "", Some("x")),
            ("", "x", "y", None),
            ("a", "", "a", Some("")),
        ];
        for (base, ours, theirs, both) in table {
            let what = format!("{base:?} {ours:?} {theirs:?}");
            assert_eq!(merge(base, ours, theirs).as_deref(), both, "{what}");
        }
    }

    #[test]
    fn two_far_changes_beside_lines_that_repeat_leave_room_for_a_third() {
        let base = "one\n\ntwo\n\nthree\n\nfour\n\nfive";
        let theirs = base.replace("one", "ONE").replace("five", "FIVE");
        let ours = base.replace("three", "THREE");
        let both = theirs.replace("three", "THREE");
        assert_eq!(merge(base, &ours, &theirs), Some(both));
    }

    #[test]
    fn each_line_keeps_its_line_end_and_a_new_one_gets_that_of_the_first() {
        let table = [
            ("a\r\nb\r\n", "a\nx\nb\n", "a\r\nx\r\nb\r\n"),
            ("a\r\nb", "a\nb\nc", "a\r\nb\r\nc"),
            ("a\r\nb\r\n", "a\nb", "a\r\nb"),
            ("a\nb\r\nc\r\n", "a\nB\nc\n", "a\nB\r\nc\r\n"),
            ("a\nb\r\nc\r\n", "a\nB\nx\nc\n", "a\nB\r\nx\nc\r\n"),
            ("a\nb\r\nc\r\n", "a\nc\n", "a\nc\r\n"),
            ("a\r\r\nb\r", "a\r\nb\r", "a\r\r\nb\r"),
            ("a\r\n", "", ""),
            ("", "a\nb", "a\nb"),
        ];
        for (raw, text, new) in table {
            assert_eq!(with_line_ends_of(raw, text), new, "{raw:?} {text:?}");
        }
    }

    #[test]
    fn a_caret_stays_in_its_line() {
        let was = "one\ntwo\nthree";
        let table = [
            ("two", "new\none\ntwo\nthree", "two"),
            ("wo", "one\nx\ny\ntwo\nTHREE", "wo"),
            ("two", "one\ntwo\nmore\nthree", "two"),
            ("hree", "one\nthree", "hree"),
            ("wo", "one\nthree", "hree"),
            ("hree", "one\ntwo", "wo"),
            ("two", "", ""),
        ];
        for (at, now, then) in table {
            let at = was.find(at).unwrap();
            let place = place_after(at, was, now);
            assert!(now[place..].starts_with(then), "{now:?}: {place}");
            assert_eq!(then.is_empty(), place == now.len(), "{now:?}: {place}");
        }
    }

    fn text() -> impl Strategy<Value = String> {
        let line = prop::sample::select(vec!["a", "b", "", "", "c", "d", "ü"]);
        prop::collection::vec(line, 1..12).prop_map(|lines| lines.join("\n"))
    }

    proptest! {
        #[test]
        fn what_changed_makes_one_text_of_the_other(was in text(), now in text()) {
            let (was_lines, now_lines) = (lines(&was), lines(&now));
            let mut made: Vec<&str> = vec![];
            let mut done = 0;
            for c in changes(&was_lines, &now_lines) {
                prop_assert!(c.old.start >= done);
                made.extend(&was_lines[done..c.old.start]);
                made.extend(&now_lines[c.new]);
                done = c.old.end;
            }
            made.extend(&was_lines[done..]);
            prop_assert_eq!(made, now_lines);
            prop_assert_eq!(merge(&was, &now, &was), Some(now.clone()));
            prop_assert_eq!(merge(&was, &was, &now), Some(now.clone()));
            prop_assert_eq!(merge(&was, &now, &now), Some(now));
        }

        #[test]
        fn both_sides_are_put_together_alike(base in text(), a in text(), b in text()) {
            prop_assert_eq!(merge(&base, &a, &b), merge(&base, &b, &a));
        }

        #[test]
        fn a_text_with_other_line_ends_says_the_same(raw in text(), now in text(), at in 0..9usize) {
            let raw = raw.replacen('\n', "\r\n", at);
            prop_assert_eq!(without_returns(&with_line_ends_of(&raw, &now)), now);
            prop_assert_eq!(with_line_ends_of(&raw, &without_returns(&raw)), raw);
        }

        #[test]
        fn a_caret_has_a_place_in_every_text(was in text(), now in text(), at in 0..20usize) {
            let at = (0..=at.min(was.len())).rfind(|i| was.is_char_boundary(*i)).unwrap();
            prop_assert!(place_after(at, &was, &now) <= now.len());
        }
    }
}
