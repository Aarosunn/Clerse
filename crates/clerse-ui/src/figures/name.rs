use std::collections::HashMap;

use clerse_protocol::NodeId;
use clerse_theme::components::{Blocks, figures_in};

use super::Key;
use crate::chat::window::RowId;

pub(crate) type Repeats = HashMap<Key, usize>;

pub(super) fn name(source: &str, nth: usize) -> String {
    format!("{:016x}.{nth}", fnv_1a(source))
}

fn fnv_1a(source: &str) -> u64 {
    let lines = source.trim().lines().enumerate();
    let bytes = lines.flat_map(|(i, l)| (i > 0).then_some(b'\n').into_iter().chain(l.bytes()));
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub(crate) fn repeats<'a>(replies: impl Iterator<Item = (RowId, &'a Blocks)>) -> Repeats {
    let mut seen: HashMap<(NodeId, u64), usize> = HashMap::new();
    let mut repeats = Repeats::new();
    for (row, blocks) in replies {
        for (path, source) in figures_in(blocks.iter()) {
            let before = seen.entry((row.node, fnv_1a(source))).or_default();
            if *before > 0 {
                repeats.insert((row, path), *before);
            }
            *before += 1;
        }
    }
    repeats
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::window::RowKind;

    #[test]
    fn a_name_is_the_same_in_every_build_and_ignores_the_ends_of_lines() {
        assert_eq!(name("a", 0), "af63dc4c8601ec8c.0");
        assert_eq!(name("", 2), "cbf29ce484222325.2");
        assert_eq!(name("a\r\nb\r\n", 0), name("\na\nb", 0));
        assert_ne!(name("a\nb", 0), name("ab", 0));
    }

    #[test]
    fn equal_blocks_are_counted_over_all_pieces_of_a_reply_only() {
        let block = "```ui\na\n```\n";
        let nested = format!("{block}\n- one\n\n  ```ui\n  a\n  ```\n\n> ```ui\n> a\n> ```\n");
        let of = |text: &str| Blocks::from(crate::markdown::parse(text, false));
        let (first, then) = (of(&nested), of(block));
        let row = |node, n| RowId::new(node, RowKind::Reply, n);
        let rows = [(row(4, 0), &first), (row(4, 1), &then), (row(6, 0), &then)];
        let want = [
            ((row(4, 0), "1.0.1".into()), 1),
            ((row(4, 0), "2.0".into()), 2),
            ((row(4, 1), "0".into()), 3),
        ];
        assert_eq!(repeats(rows.into_iter()), want.into());
    }
}
