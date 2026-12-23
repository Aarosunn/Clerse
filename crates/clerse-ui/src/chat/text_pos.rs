//! Byte / UTF-16 / char-boundary arithmetic shared by the text editors: gpui's input handler speaks
//! UTF-16 offsets, the editors keep UTF-8 byte offsets.
//! Places in a text, for every field one types in. gpui's input handler speaks UTF-16 offsets; the
//! fields keep UTF-8 byte offsets.
//!
//! A caret stands between two characters as a reader counts them (graphemes: a flag, a family, a letter
//! with its accent). Each function here that finds such a place reads only the text beside it.

use std::ops::Range;

use unicode_segmentation::GraphemeCursor;

pub(crate) fn utf16_at(s: &str, utf8: usize) -> usize {
    s[..utf8].encode_utf16().count()
}

/// The end when past it.
pub(crate) fn utf8_at(s: &str, utf16: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= utf16 {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// Ordered: an IME may send start > end.
pub(crate) fn range8(s: &str, r: &Range<usize>) -> Range<usize> {
    let (a, b) = (utf8_at(s, r.start), utf8_at(s, r.end));
    a.min(b)..a.max(b)
}

/// Where the character that ends at `i` starts (0 at the start).
pub(crate) fn prev_boundary(s: &str, i: usize) -> usize {
    let mut cursor = GraphemeCursor::new(i, s.len(), true);
    let before = cursor.prev_boundary(s, 0).expect("the whole text is here");
    before.unwrap_or(0)
}

/// Where the character that starts at `i` ends (`i` at the end).
pub(crate) fn next_boundary(s: &str, i: usize) -> usize {
    let mut cursor = GraphemeCursor::new(i, s.len(), true);
    let after = cursor.next_boundary(s, 0).expect("the whole text is here");
    after.unwrap_or(i)
}

/// `i`, or the start of the character it is in (the end of `s` when past it).
pub(crate) fn floor_boundary(s: &str, i: usize) -> usize {
    let mut i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    let mut cursor = GraphemeCursor::new(i, s.len(), true);
    match cursor.is_boundary(s, 0).expect("the whole text is here") {
        true => i,
        false => prev_boundary(s, i),
    }
}

/// `i`, or the end of the character it is in: where the caret goes when what was put in or taken out
/// before `i` made one character with what follows.
pub(crate) fn ceil_boundary(s: &str, i: usize) -> usize {
    match floor_boundary(s, i) {
        start if start == i => i,
        start => next_boundary(s, start),
    }
}

/// As much of `s` as fits in `room` `char`s, without a part of a character.
pub(crate) fn fit(s: &str, room: usize) -> &str {
    match s.char_indices().nth(room) {
        Some((end, _)) => &s[..floor_boundary(s, end)],
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_convert_between_utf8_and_utf16_around_wide_chars() {
        let s = "aé😀b";
        assert_eq!(utf16_at(s, 1), 1);
        assert_eq!(utf16_at(s, 3), 2);
        assert_eq!(utf16_at(s, 7), 4);
        assert_eq!(utf8_at(s, 4), 7);
        assert_eq!(utf8_at(s, 99), s.len());
        assert_eq!(
            range8(s, &Range { start: 4, end: 1 }),
            1..7,
            "reversed IME range is ordered"
        );
    }

    const FAMILY: &str = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";

    #[test]
    fn boundaries_step_whole_characters_and_stop_at_the_ends() {
        let parts = [
            "é",
            "e\u{301}",
            FAMILY,
            "👍🏽",
            "🇩🇪",
            "🇫🇷",
            "1\u{fe0f}\u{20e3}",
            "b",
        ];
        let s = parts.concat();
        let mut at = 0;
        for part in parts {
            assert_eq!(next_boundary(&s, at), at + part.len(), "{part}");
            assert_eq!(prev_boundary(&s, at + part.len()), at, "{part}");
            for inside in at + 1..at + part.len() {
                assert_eq!(floor_boundary(&s, inside), at, "{part}");
            }
            at += part.len();
        }
        assert_eq!((next_boundary(&s, at), prev_boundary(&s, 0)), (at, 0));
        assert_eq!(floor_boundary(&s, at + 9), at);
        assert_eq!(ceil_boundary("ab", 1), 1);
        assert_eq!(ceil_boundary("🇩🇪", 4), 8);
    }

    #[test]
    fn a_text_is_cut_to_its_room_between_characters() {
        assert_eq!(fit("abc", 2), "ab");
        assert_eq!(fit("abc", 3), "abc");
        assert_eq!(fit(&format!("a{FAMILY}"), 4), "a");
        assert_eq!(fit("ae\u{301}", 2), "a");
    }

    proptest::proptest! {
        /// A place is found from the text beside it, and is one that a walk over all of the text finds.
        #[test]
        fn a_place_is_the_same_as_from_the_start(parts in proptest::collection::vec(0..11usize, 0..24)) {
            use unicode_segmentation::UnicodeSegmentation;
            let of = [
                "a", " ", "\r", "\n", "\u{301}", "\u{200d}", "👩", "🏽", "🇩", "\u{915}\u{94d}", "각",
            ];
            let s: String = parts.iter().map(|&k| of[k]).collect();
            let mut all: Vec<usize> = s.grapheme_indices(true).map(|(i, _)| i).collect();
            all.push(s.len());
            for i in 0..=s.len() {
                let start = *all.iter().rfind(|b| **b <= i).unwrap();
                proptest::prop_assert_eq!(floor_boundary(&s, i), start);
            }
            for two in all.windows(2) {
                proptest::prop_assert_eq!(next_boundary(&s, two[0]), two[1]);
                proptest::prop_assert_eq!(prev_boundary(&s, two[1]), two[0]);
            }
        }
    }
}
