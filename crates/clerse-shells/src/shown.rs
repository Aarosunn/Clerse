use crate::Size;
use crate::before::Before;
use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;

const LINE_SOUGHT: u64 = 4096;
const FAR_BEHIND: u64 = 256 * 1024;
const LEFT_BY_A_SKIP: u64 = 64 * 1024;

pub struct Kept {
    bytes: VecDeque<u8>,
    sizes: VecDeque<(u64, Size)>,
    limit: usize,
    next: u64,
    before: Before,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Since {
    pub first: u64,
    pub next: u64,
    pub start: Option<Vec<u8>>,
    pub skipped: Option<u64>,
    pub pieces: Vec<Piece>,
}

#[derive(PartialEq, Eq)]
pub struct Piece {
    pub size: Size,
    pub bytes: Vec<u8>,
}

impl Kept {
    pub fn new(limit: usize, cols: u16, rows: u16) -> Self {
        Self {
            bytes: VecDeque::with_capacity(limit),
            sizes: VecDeque::from([(0, Size { cols, rows })]),
            limit,
            next: 0,
            before: Before::default(),
        }
    }

    pub fn add(&mut self, bytes: &[u8]) {
        let mut added = bytes;
        let end = self.next + bytes.len() as u64;
        let limit_at = end.saturating_sub(self.limit as u64);
        if limit_at > 0 {
            let too_many = limit_at.saturating_sub(self.first_held()) as usize;
            self.drop_first(too_many, &mut added);
            let sought = (limit_at + LINE_SOUGHT).saturating_sub(self.first_held()) as usize;
            let coming = self.bytes.iter().chain(added).copied();
            let more = self.before.to_the_cut(coming, sought);
            self.drop_first(more, &mut added);
        }
        self.bytes.extend(added);
        self.next = end;
    }

    pub fn resized(&mut self, cols: u16, rows: u16) {
        let size = Size { cols, rows };
        if self
            .sizes
            .back()
            .is_some_and(|&(start, _)| start == self.next)
        {
            self.sizes.pop_back();
        }
        if self.sizes.back().is_none_or(|&(_, last)| last != size) {
            self.sizes.push_back((self.next, size));
        }
        self.forget_sizes();
    }

    pub fn start(&self) -> Vec<u8> {
        self.before.start()
    }

    pub fn since(&self, from: u64) -> Since {
        self.part(from, usize::MAX, false)
    }

    pub fn part(&self, from: u64, most: usize, skip: bool) -> Since {
        let oldest = from.clamp(self.first_held(), self.next);
        let is_far_behind = self.next - oldest > FAR_BEHIND;
        let (first, start, skipped) = if skip && is_far_behind {
            let (first, before) = self.cut_near_the_end();
            (first, Some(before.start()), Some(first - oldest))
        } else {
            let start = (from < self.first_held()).then(|| self.start());
            (oldest, start, None)
        };
        let next = self.next.min(first.saturating_add(most as u64));
        Since {
            first,
            next,
            start,
            skipped,
            pieces: self.pieces(first..next),
        }
    }

    fn pieces(&self, range: Range<u64>) -> Vec<Piece> {
        let pieces = self.at_each_size().filter_map(|(size, stretch)| {
            let part = common(&stretch, &range);
            (!part.is_empty()).then(|| Piece {
                size,
                bytes: self.slices(part).concat(),
            })
        });
        pieces.collect()
    }

    fn cut_near_the_end(&self) -> (u64, Before) {
        let limit_at = self.next - LEFT_BY_A_SKIP;
        let mut before = self.before.clone();
        self.read(&mut before, self.first_held()..limit_at);
        let coming = self.slices(limit_at..self.next).into_iter().flatten();
        let more = before.to_the_cut(coming.copied(), LINE_SOUGHT as usize);
        let first = limit_at + more as u64;
        self.read(&mut before, limit_at..first);
        (first, before)
    }

    fn read(&self, before: &mut Before, range: Range<u64>) {
        for (size, stretch) in self.at_each_size() {
            for bytes in self.slices(common(&stretch, &range)) {
                before.read(bytes, size);
            }
            if range.start < stretch.end && stretch.end <= range.end && stretch.end < self.next {
                before.resized();
            }
        }
    }

    fn at_each_size(&self) -> impl Iterator<Item = (Size, Range<u64>)> {
        let ends = self.sizes.iter().skip(1).map(|&(start, _)| start);
        let sizes = self.sizes.iter().zip(ends.chain([self.next]));
        sizes.map(|(&(start, size), end)| (size, start..end))
    }

    pub fn end(&self) -> u64 {
        self.next
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    fn drop_first(&mut self, mut count: usize, added: &mut &[u8]) {
        while count > 0 {
            let at_this_size = match self.sizes.get(1) {
                Some(&(end, _)) => count.min((end - self.first_held()) as usize),
                None => count,
            };
            let held = at_this_size.min(self.bytes.len());
            let (gone, rest) = added.split_at(at_this_size - held);
            let size = self.sizes[0].1;
            let [front, back] = slices(&self.bytes, 0..held);
            for bytes in [front, back, gone] {
                self.before.read(bytes, size);
            }
            self.bytes.drain(..held);
            self.next += (at_this_size - held) as u64;
            *added = rest;
            count -= at_this_size;
            self.forget_sizes();
        }
    }

    fn forget_sizes(&mut self) {
        let first = self.first_held();
        while self.sizes.get(1).is_some_and(|&(start, _)| start <= first) {
            self.sizes.pop_front();
            self.before.resized();
        }
    }

    fn first_held(&self) -> u64 {
        self.next - self.bytes.len() as u64
    }

    fn slices(&self, range: Range<u64>) -> [&[u8]; 2] {
        let at = |number: u64| (number - self.first_held()) as usize;
        slices(&self.bytes, at(range.start)..at(range.end))
    }
}

fn common(stretch: &Range<u64>, range: &Range<u64>) -> Range<u64> {
    let start = stretch.start.clamp(range.start, range.end);
    start..stretch.end.clamp(start, range.end)
}

fn slices(bytes: &VecDeque<u8>, range: Range<usize>) -> [&[u8]; 2] {
    let (front, back) = bytes.as_slices();
    let in_front = |at: usize| at.min(front.len());
    let in_back = |at: usize| at.saturating_sub(front.len());
    [
        &front[in_front(range.start)..in_front(range.end)],
        &back[in_back(range.start)..in_back(range.end)],
    ]
}

impl fmt::Debug for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kept")
            .field("held", &self.bytes.len())
            .field("limit", &self.limit)
            .field("next", &self.next)
            .field("sizes", &self.sizes.len())
            .finish()
    }
}

impl fmt::Debug for Piece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Piece")
            .field("size", &self.size)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(cols: u16) -> Size {
        Size { cols, rows: 24 }
    }

    fn kept(limit: usize) -> Kept {
        Kept::new(limit, 80, 24)
    }

    fn piece(cols: u16, bytes: &[u8]) -> Piece {
        Piece {
            size: size(cols),
            bytes: bytes.to_vec(),
        }
    }

    fn held(kept: &Kept) -> Vec<u8> {
        kept.since(0)
            .pieces
            .into_iter()
            .flat_map(|p| p.bytes)
            .collect()
    }

    #[test]
    fn the_last_bytes_are_kept() {
        let mut kept = kept(10);
        assert!(kept.is_empty());
        kept.add(b"abcdefghij");
        kept.add(b"klmnopqrstuvwxy");
        assert_eq!(held(&kept), b"pqrstuvwxy");
        assert_eq!((kept.len(), kept.is_empty()), (10, false));
        assert_eq!((kept.since(0).first, kept.since(0).next), (15, 25));
    }

    #[test]
    fn the_cut_falls_behind_a_line_feed() {
        let mut inside_a_line = kept(10);
        inside_a_line.add(b"one\ntwo\nthree");
        assert_eq!(held(&inside_a_line), b"two\nthree");
        inside_a_line.add(b"\n4");
        assert_eq!(held(&inside_a_line), b"three\n4");

        let mut at_a_line_start = kept(6);
        at_a_line_start.add(b"one\ntwo\nx\n");
        assert_eq!(held(&at_a_line_start), b"two\nx\n");
    }

    #[test]
    fn a_long_line_is_cut_where_the_limit_is() {
        let after_the_cut = |letters: usize| {
            let mut kept = kept(5000);
            let mut bytes = vec![b'a'; 10 + letters];
            bytes.push(b'\n');
            bytes.resize(5010, b'b');
            kept.add(&bytes);
            kept.len()
        };
        assert_eq!(after_the_cut(4095), 5000 - 4096);
        assert_eq!(after_the_cut(4096), 5000);
    }

    #[test]
    fn one_add_larger_than_the_limit() {
        let mut kept = kept(4);
        kept.add(b"ab");
        kept.add(b"cdefghij");
        assert_eq!(held(&kept), b"ghij");
        assert_eq!((kept.since(0).first, kept.since(0).next), (6, 10));
    }

    #[test]
    fn each_piece_has_the_size_it_was_printed_at() {
        let mut kept = kept(100);
        kept.resized(90, 24);
        kept.add(b"ab");
        kept.resized(100, 24);
        kept.resized(110, 24);
        kept.add(b"cd");
        assert_eq!(kept.since(0).pieces, [piece(90, b"ab"), piece(110, b"cd")]);
    }

    #[test]
    fn the_same_size_twice_is_one_piece() {
        let mut kept = kept(100);
        kept.add(b"ab");
        kept.resized(80, 24);
        kept.add(b"cd");
        kept.resized(90, 24);
        kept.resized(80, 24);
        kept.add(b"ef");
        assert_eq!(kept.since(0).pieces, [piece(80, b"abcdef")]);
    }

    #[test]
    fn a_reader_that_goes_on_gets_only_what_is_new() {
        let mut kept = kept(100);
        kept.add(b"ab");
        let read = kept.since(0);
        kept.add(b"cd");
        kept.resized(90, 24);
        kept.add(b"ef");
        let more = Since {
            first: 2,
            next: 6,
            start: None,
            skipped: None,
            pieces: vec![piece(80, b"cd"), piece(90, b"ef")],
        };
        assert_eq!(kept.since(read.next), more);
        assert_eq!(kept.since(5).pieces, [piece(90, b"f")]);
    }

    #[test]
    fn a_part_ends_where_the_next_one_begins() {
        let mut kept = kept(6);
        kept.add(b"abcdef");
        kept.resized(90, 24);
        kept.add(b"gh");
        let part = |first, next, pieces| Since {
            first,
            next,
            start: (first == 2).then(Vec::new),
            skipped: None,
            pieces,
        };
        let pieces = vec![piece(80, b"cdef"), piece(90, b"g")];
        assert_eq!(kept.part(0, 5, true), part(2, 7, pieces));
        assert_eq!(kept.part(7, 5, true), part(7, 8, vec![piece(90, b"h")]));
        assert_eq!(kept.part(4, 1, false), part(4, 5, vec![piece(80, b"e")]));
        assert_eq!(kept.end(), 8);
    }

    #[test]
    fn a_reader_that_is_too_late_is_told_so() {
        let mut kept = kept(4);
        kept.add(b"abcdef");
        let late = Since {
            first: 2,
            next: 6,
            start: Some(vec![]),
            skipped: None,
            pieces: vec![piece(80, b"cdef")],
        };
        assert_eq!(kept.since(1), late);
        assert_eq!(kept.since(2).start, None);
    }

    #[test]
    fn a_number_beyond_the_end_gives_nothing() {
        let mut kept = kept(100);
        kept.add(b"ab");
        for from in [2, 3, u64::MAX] {
            let nothing = Since {
                first: 2,
                next: 2,
                start: None,
                skipped: None,
                pieces: vec![],
            };
            assert_eq!(kept.since(from), nothing);
        }
    }

    #[test]
    fn sizes_of_gone_bytes_are_forgotten() {
        let mut kept = kept(4);
        for cols in 1..=50 {
            kept.resized(cols, 24);
            kept.add(b"ab");
        }
        assert_eq!(kept.since(0).pieces, [piece(49, b"ab"), piece(50, b"ab")]);
        assert_eq!(kept.sizes.len(), 2);
        kept.add(b"c");
        assert_eq!(kept.since(0).pieces, [piece(49, b"b"), piece(50, b"abc")]);
        kept.add(b"d");
        assert_eq!(kept.sizes.len(), 1);
    }

    #[test]
    fn every_order_of_adds_and_sizes_keeps_the_last_bytes() {
        const STEPS: u32 = 6;
        for order in 0..5_u32.pow(STEPS) {
            let mut kept = kept(5);
            let mut all = Vec::new();
            let mut cols = 80;
            for step in 0..STEPS {
                match order / 5_u32.pow(step) % 5 {
                    0 => cols = 80,
                    1 => cols = 90,
                    add => {
                        let bytes = [&b"a"[..], b"b\nc", b"defghijk"][add as usize - 2];
                        kept.add(bytes);
                        all.extend(bytes.iter().map(|&b| (size(cols), b)));
                        continue;
                    }
                }
                kept.resized(cols, 24);
            }
            let since = kept.since(0);
            let got: Vec<_> = since
                .pieces
                .iter()
                .flat_map(|p| p.bytes.iter().map(|&b| (p.size, b)))
                .collect();
            assert!(all.ends_with(&got), "order {order}: {got:?} of {all:?}");
            assert_eq!(got.len(), kept.len(), "order {order}");
            assert_eq!(since.next, all.len() as u64, "order {order}");
            assert!(since.pieces.windows(2).all(|w| w[0].size != w[1].size));
            assert!(since.pieces.iter().all(|p| !p.bytes.is_empty()));
        }
    }

    const UNITS: [&str; 22] = [
        "a",
        "\n",
        "\x1b[1;38:2::1:2:3m",
        "ü",
        "漢",
        "😀",
        "\x1b[?1049h",
        "\x1b]0;a\nü\x07",
        "b",
        "\n",
        "\x1b]8;;c\n\x1b\\",
        "\x1bPq\n1\x07\x1b\\",
        "\x1b_G\n\x1b\\",
        "\x1b^d\n\x1b\\",
        "\x1bXe\n\x1b\\",
        "\x1b(0",
        "\x1b=",
        "\x1b[3\n q",
        "f",
        "g",
        "\x1b[>1u",
        "h",
    ];

    #[test]
    fn nothing_gone_needs_no_start() {
        let mut kept = kept(9);
        kept.add(b"\x1b[1mabcde");
        assert_eq!(kept.start(), b"");
        kept.add(b"f");
        assert_eq!(
            (kept.start(), held(&kept)),
            (b"\x1b[0m\x1b[1m".to_vec(), b"abcdef".to_vec())
        );
    }

    #[test]
    fn the_cut_never_falls_inside_a_sequence_or_a_letter() {
        let text = UNITS.concat();
        let (mut places, mut line_ends) = (vec![], vec![]);
        for count in 1..=UNITS.len() {
            places.push(UNITS[..count].concat().len());
            if UNITS[count - 1] == "\n" {
                line_ends.extend(places.last());
            }
        }
        for limit in 1..=200 {
            let mut kept = kept(limit);
            kept.add(text.as_bytes());
            let over = text.len().saturating_sub(limit);
            let next = |places: &[usize]| places.iter().copied().find(|&place| place >= over);
            let cut = next(&line_ends).or(next(&places)).filter(|_| over > 0);
            let first = kept.since(0).first as usize;
            assert_eq!(first, cut.unwrap_or(0), "limit {limit}");
        }
    }

    #[test]
    fn the_pieces_it_comes_in_change_nothing() {
        let text = UNITS.concat().repeat(3) + "\x1b]0;j\nk";
        for limit in 1..=200 {
            let result = |size: usize| {
                let mut kept = kept(limit);
                text.as_bytes()
                    .chunks(size)
                    .for_each(|piece| kept.add(piece));
                (kept.start(), kept.since(0))
            };
            let at_once = result(text.len());
            assert_eq!(result(1), at_once, "limit {limit}, one by one");
            assert_eq!(result(7), at_once, "limit {limit}, sevens");
        }
    }

    #[test]
    fn a_line_end_that_comes_later_is_still_the_place_to_cut() {
        let mut kept = kept(4);
        kept.add(b"\x1b[31m");
        assert_eq!((held(&kept), kept.since(0).first), (vec![], 5));
        kept.add(b"a\nb");
        assert_eq!(held(&kept), b"b");
    }

    #[test]
    fn a_very_long_sequence_is_cut_and_opened_again() {
        const PASSED_OVER: usize = 64 * 1024;
        let mut text = b"\x1b[31m\x1b]0;".to_vec();
        text.resize(100 * 1024, b'a');
        let mut kept = kept(text.len() - 6);
        kept.add(&text);
        assert_eq!(kept.since(0).first as usize, 6 + PASSED_OVER);
        assert_eq!(kept.start(), b"\x1b[0m\x1b[38;5;1m\x1b]x");

        kept.add(b"bc");
        assert_eq!(kept.since(0).first as usize, 6 + PASSED_OVER);
        kept.add(&vec![b'd'; PASSED_OVER]);
        assert_eq!(kept.since(0).first as usize, 8 + PASSED_OVER);
        assert_eq!(kept.start(), b"\x1b[0m\x1b[38;5;1m\x1b]x");

        kept.add(b"\x07e\nf");
        kept.add(&vec![b'g'; 100 * 1024 - 7]);
        assert!(held(&kept).starts_with(b"fg"));
        assert_eq!(kept.start(), b"\x1b[0m\x1b[38;5;1m");
    }

    fn assert_skips_like_a_small_keeper(what: &str, printed: &[(u16, Vec<u8>)]) {
        let small_limit = LEFT_BY_A_SKIP as usize;
        let [mut small, mut large] = [small_limit, 400 * 1024].map(kept);
        for (cols, bytes) in printed {
            for kept in [&mut small, &mut large] {
                kept.resized(*cols, 24);
                kept.add(bytes);
            }
        }
        let oldest = large.since(0).first;
        let skips = large.part(0, usize::MAX, true);
        let like = Since {
            start: Some(small.start()),
            skipped: Some(small.since(0).first - oldest),
            ..small.since(0)
        };
        assert!(skips == like, "{what}: {skips:?}, not {like:?}");
        let more = large.part(skips.first, 1, true);
        assert_eq!((more.start, more.skipped), (None, None), "{what}");
    }

    #[test]
    fn a_skip_starts_like_a_small_keeper() {
        const KB: usize = 1024;
        let letters = |count: usize| vec![b'a'; count];
        let long = |before: usize, text: usize| {
            [letters(before), b"\x1b]0;".to_vec(), letters(text)].concat()
        };
        let lines = |count: usize| "\x1b[3;4;31mwords 漢\n".repeat(count).into_bytes();
        let area = b"\x1b[3;9r".to_vec();
        for (what, printed) in [
            ("lines", vec![(80, lines(30_000))]),
            ("one line", vec![(80, letters(300 * KB))]),
            (
                "sizes",
                vec![(80, lines(9000)), (90, lines(9000)), (100, lines(9000))],
            ),
            (
                "a scroll area before a new size",
                vec![(80, area.clone()), (90, lines(20_000))],
            ),
            (
                "a scroll area at the size of the cut",
                vec![(80, lines(9000)), (90, area), (90, lines(20_000))],
            ),
            (
                "a new size at the cut",
                vec![(80, letters(300 * KB)), (90, letters(64 * KB))],
            ),
            (
                "a new size just behind the cut",
                vec![(80, lines(20_000)), (90, lines(3270)), (100, lines(1))],
            ),
            (
                "a sequence that ends",
                vec![(
                    80,
                    [
                        long(300 * KB, 30 * KB),
                        b"\x07b\nc".to_vec(),
                        letters(50 * KB),
                    ]
                    .concat(),
                )],
            ),
            (
                "a sequence without an end",
                vec![(80, long(300 * KB, 90 * KB))],
            ),
        ] {
            assert_skips_like_a_small_keeper(what, &printed);
        }
    }

    #[test]
    fn only_one_who_is_far_behind_skips() {
        let mut kept = kept(300 * 1024);
        kept.add(&[b'a'; 1 + FAR_BEHIND as usize]);
        assert_eq!(kept.part(1, 9, true).first, 1);
        let end = kept.end();
        let skips = kept.part(0, 9, true);
        let first = end - LEFT_BY_A_SKIP;
        assert_eq!((skips.first, skips.next), (first, first + 9));
        assert_eq!(skips.skipped, Some(first));
        assert_eq!(kept.part(0, 9, false).first, 0);
    }

    #[test]
    fn a_scroll_area_ends_with_the_size_it_was_set_at() {
        let mut kept = kept(4);
        kept.add(b"\x1b[3;9r");
        assert_eq!(kept.start(), b"\x1b[3;9r");
        kept.add(b"abcd");
        kept.resized(90, 24);
        assert_eq!(kept.start(), b"\x1b[3;9r");
        kept.add(b"\x1b[2;8r");
        assert_eq!(kept.start(), b"\x1b[2;8r");
        kept.resized(100, 24);
        assert_eq!(kept.start(), b"");
    }

    #[test]
    fn debug_shows_no_bytes() {
        let mut kept = kept(100);
        kept.add(b"secret");
        assert_eq!(
            format!("{kept:?}"),
            "Kept { held: 6, limit: 100, next: 6, sizes: 1 }"
        );
        assert_eq!(
            format!("{:?}", kept.since(0).pieces),
            "[Piece { size: Size { cols: 80, rows: 24 }, bytes: 6 }]"
        );
    }
}
