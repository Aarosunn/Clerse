//! Byte / UTF-16 / char-boundary arithmetic shared by the text editors (`input`, `note_editor`).
//! gpui's input handler speaks UTF-16 offsets; the editors keep UTF-8 byte offsets.
//! ponytail: char boundaries instead of graphemes (no unicode-segmentation dep).

use std::ops::Range;

/// UTF-16 offset of byte offset `utf8` in `s`.
pub fn utf16_at(s: &str, utf8: usize) -> usize {
    s[..utf8].encode_utf16().count()
}

/// Byte offset of UTF-16 offset `utf16` in `s` (the end when past it).
pub fn utf8_at(s: &str, utf16: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= utf16 {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// A UTF-16 range as an ordered byte range (an IME may send start > end).
pub fn range8(s: &str, r: &Range<usize>) -> Range<usize> {
    let (a, b) = (utf8_at(s, r.start), utf8_at(s, r.end));
    a.min(b)..a.max(b)
}

/// The char boundary before `i` (0 at the start).
pub fn prev_boundary(s: &str, i: usize) -> usize {
    s[..i].char_indices().last().map_or(0, |(j, _)| j)
}

/// The char boundary after `i` (`i` at the end).
pub fn next_boundary(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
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

    #[test]
    fn boundaries_step_whole_chars_and_stop_at_the_ends() {
        let s = "é😀";
        assert_eq!(next_boundary(s, 0), 2);
        assert_eq!(next_boundary(s, 2), 6);
        assert_eq!(next_boundary(s, 6), 6);
        assert_eq!(prev_boundary(s, 6), 2);
        assert_eq!(prev_boundary(s, 0), 0);
    }
}
