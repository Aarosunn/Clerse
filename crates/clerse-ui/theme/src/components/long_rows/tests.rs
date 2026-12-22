use super::*;

/// The lines `text` takes with every character `1` wide.
fn lines(text: &str, width: f32) -> usize {
    let glyphs = text.chars().enumerate().map(|(i, c)| (c, i as f32));
    wrapped(glyphs, text.chars().count() as f32, width)
}

#[test]
fn a_line_breaks_at_its_spaces() {
    assert_eq!(lines("", 5.), 1);
    assert_eq!(lines("12345", 5.), 1);
    assert_eq!(
        lines("aaa bbb ccc", 7.),
        2,
        "the space after bbb hangs over"
    );
    assert_eq!(lines("aaa bbb ccc", 6.), 3);
    assert_eq!(lines("aaaa(bbbb)", 6.), 2, "a word that has no room");
    assert_eq!(lines(&"x".repeat(21), 5.), 5);
    assert_eq!(lines("    aaaa", 6.), 2, "after the indent");
}

#[test]
fn only_what_the_code_font_has_is_measured_by_counting() {
    let widths = Widths { char: 0.5, tab: 2. };
    assert_eq!(widths.of("a b"), Some(1.5));
    assert_eq!(widths.of("\ta"), Some(2.5));
    assert_eq!(widths.of("a\u{e4}"), None);
    assert_eq!(widths.of("a\r"), None);
}
