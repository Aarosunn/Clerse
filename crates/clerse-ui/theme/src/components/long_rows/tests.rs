use super::*;
use crate::components::{CodeRun, DiffKind, DiffLines, Lines, diff_split, diff_stacked};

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
    assert_eq!(widths.of("a\tb"), Some(2.5), "on to the next stop");
    assert_eq!(widths.of("aaaa\t\tb"), Some(6.5));
    assert_eq!(widths.of("a\u{e4}"), None);
    assert_eq!(widths.of("a\r"), None);
}

struct Marked {
    kinds: Vec<DiffKind>,
    places: Vec<usize>,
}

impl Lines for Marked {
    fn count(&self) -> usize {
        self.kinds.len()
    }
    fn text(&self, _: usize) -> &str {
        ""
    }
    fn runs(&self, _: usize) -> Vec<CodeRun> {
        vec![]
    }
    fn same(&self, _: &Self) -> bool {
        false
    }
}

impl DiffLines for Marked {
    fn places(&self) -> &[usize] {
        &self.places
    }
    fn kind(&self, i: usize) -> DiffKind {
        self.kinds[i]
    }
    fn number(&self, _: usize) -> (Option<u32>, Option<u32>) {
        (None, None)
    }
}

fn stops_of<S: RowSource>(rows: LongRows<S>) -> Vec<usize> {
    let mut source = rows.source.unwrap();
    source.prepare();
    source.stops().to_vec()
}

#[test]
fn every_place_of_a_diff_has_a_row_of_its_own() {
    let files = || {
        let (gone, new) = ([DiffKind::Removed; 3], [DiffKind::Added; 4]);
        Marked {
            kinds: [&gone[..], &gone, &new].concat(),
            places: vec![0, 3, 6],
        }
    };
    let split = stops_of(diff_split("split", files()));
    let stacked = stops_of(diff_stacked("stacked", files()));
    assert_eq!((split, stacked), (vec![0, 3, 6], vec![0, 3, 6]));
}
