use crate::Size;
use std::collections::VecDeque;

#[derive(Debug)]
pub struct Kept {
    sizes: VecDeque<(u64, Size)>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Since {
    pub first: u64,
    pub next: u64,
    pub is_cut: bool,
    pub pieces: Vec<Piece>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Piece {
    pub size: Size,
    pub bytes: Vec<u8>,
}

impl Kept {
    pub fn new(_limit: usize, _cols: u16, _rows: u16) -> Self {
        Self {
            sizes: VecDeque::new(),
        }
    }

    pub fn add(&mut self, _bytes: &[u8]) {}

    pub fn resized(&mut self, _cols: u16, _rows: u16) {}

    pub fn since(&self, _from: u64) -> Since {
        Since {
            first: 0,
            next: 0,
            is_cut: false,
            pieces: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        0
    }

    pub fn is_empty(&self) -> bool {
        true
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
            is_cut: false,
            pieces: vec![piece(80, b"cd"), piece(90, b"ef")],
        };
        assert_eq!(kept.since(read.next), more);
        assert_eq!(kept.since(5).pieces, [piece(90, b"f")]);
    }

    #[test]
    fn a_reader_that_is_too_late_is_told_so() {
        let mut kept = kept(4);
        kept.add(b"abcdef");
        let late = Since {
            first: 2,
            next: 6,
            is_cut: true,
            pieces: vec![piece(80, b"cdef")],
        };
        assert_eq!(kept.since(1), late);
        assert!(!kept.since(2).is_cut);
    }

    #[test]
    fn a_number_beyond_the_end_gives_nothing() {
        let mut kept = kept(100);
        kept.add(b"ab");
        for from in [2, 3, u64::MAX] {
            let nothing = Since {
                first: 2,
                next: 2,
                is_cut: false,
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
