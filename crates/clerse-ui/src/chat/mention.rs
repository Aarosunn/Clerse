//! The composer's `@file` completion, the pure part. The daemon lists and ranks the files
//! (`project.files`).

use std::ops::Range;

pub const LIMIT: u32 = 50;

/// The `@word` just before the caret: the byte offset of its `@` and the letters after it. The `@`
/// starts the text or follows whitespace, so an e-mail's `@` is none.
pub fn query(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let at = before.rfind('@')?;
    let word = &before[at + 1..];
    let starts_word = before[..at]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    (starts_word && !word.contains(char::is_whitespace)).then_some((at, word))
}

/// Empty when `path` does not contain them: the daemon may rank a path by a looser match.
pub fn matched(path: &str, q: &str) -> Range<usize> {
    match path.to_ascii_lowercase().find(&q.to_ascii_lowercase()) {
        Some(at) if !q.is_empty() => at..at + q.len(),
        _ => 0..0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_after_an_at_that_starts_the_text_or_follows_a_space() {
        assert_eq!(query("@", 1), Some((0, "")));
        assert_eq!(query("@cr", 3), Some((0, "cr")));
        assert_eq!(query("see @cr", 7), Some((4, "cr")));
        assert_eq!(
            query("see\n@cr", 7),
            Some((4, "cr")),
            "a newline is whitespace"
        );
        assert_eq!(
            query("see @cr more", 7),
            Some((4, "cr")),
            "the caret ends the word"
        );
        assert_eq!(query("see @a/b.rs", 11), Some((4, "a/b.rs")));
    }

    #[test]
    fn an_at_inside_a_word_or_a_word_that_has_ended_is_no_query() {
        assert_eq!(query("me@host", 7), None, "an e-mail");
        assert_eq!(query("@a@b", 4), None, "a second @ inside the word");
        assert_eq!(query("@a b", 4), None, "a space ended it");
        assert_eq!(query("see @cr ", 8), None);
        assert_eq!(query("no at", 5), None);
        assert_eq!(query("@é", 2), None, "not on a char boundary");
        assert_eq!(query("see @a @b", 9), Some((7, "b")), "the last @ counts");
    }

    #[test]
    fn the_typed_letters_are_lit_where_the_path_has_them_whatever_their_case() {
        assert_eq!(matched("crates/clerse-ui/src/lib.rs", "UI"), 14..16);
        assert_eq!(matched("src/main.rs", ""), 0..0);
        assert_eq!(
            matched("src/main.rs", "zz"),
            0..0,
            "a looser match lights nothing"
        );
        assert_eq!(matched("src/main.rs", "src"), 0..3);
    }
}
