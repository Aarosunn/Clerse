//! The parsed blocks of one text, shared by all who hold it.

use super::Block;
use std::iter::Chain;
use std::ops::{Index, Range};
use std::slice::Iter;
use std::sync::Arc;

/// The top-level blocks of a text; a clone copies none of them.
///
/// They are in two lists. A reply on its way changes at its end only: what stands before that is
/// `done`, one list that all later versions of the text share, and each word makes only `rest`
/// anew. A reply that is shown up to some word shares what shows whole in the same way.
#[derive(Clone, Debug, Default)]
pub struct Blocks {
    done: Option<Done>,
    rest: Option<Arc<[Block]>>,
}

/// The first `len` blocks of a list.
#[derive(Clone, Debug)]
struct Done {
    list: Arc<[Block]>,
    len: usize,
}

impl Blocks {
    fn parts(&self) -> (&[Block], &[Block]) {
        let done = self.done.as_ref().map_or(&[][..], |d| &d.list[..d.len]);
        (done, self.rest.as_deref().unwrap_or_default())
    }

    pub fn len(&self) -> usize {
        let (done, rest) = self.parts();
        done.len() + rest.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> Chain<Iter<'_, Block>, Iter<'_, Block>> {
        let (done, rest) = self.parts();
        done.iter().chain(rest)
    }

    pub fn get(&self, i: usize) -> Option<&Block> {
        let (done, rest) = self.parts();
        done.get(i).or_else(|| rest.get(i.checked_sub(done.len())?))
    }

    /// Both are the same lists in memory.
    pub fn same(&self, other: &Self) -> bool {
        let at = |blocks: &Self| {
            let (done, rest) = blocks.parts();
            (done.as_ptr_range(), rest.as_ptr_range())
        };
        let same =
            |a: Range<*const Block>, b: Range<*const Block>| a.is_empty() && b.is_empty() || a == b;
        let ((done, rest), (other_done, other_rest)) = (at(self), at(other));
        same(done, other_done) && same(rest, other_rest)
    }

    /// The first `keep` of these, then `more`, which no later version changes either, then `rest`.
    pub fn grown(&self, keep: usize, more: Vec<Block>, rest: Vec<Block>) -> Self {
        let known = self.done.as_ref().filter(|d| d.len == keep);
        let done = match known {
            Some(done) if more.is_empty() => Some(done.clone()),
            _ if keep + more.len() == 0 => None,
            _ => {
                let list: Arc<[Block]> = self.iter().take(keep).cloned().chain(more).collect();
                let len = list.len();
                Some(Done { list, len })
            }
        };
        Blocks {
            done,
            rest: (!rest.is_empty()).then(|| rest.into()),
        }
    }

    /// The first `whole` of these as they are, then the blocks `cut` makes of what follows.
    pub fn cut_after(&self, whole: usize, cut: impl FnOnce(&[Block]) -> Vec<Block>) -> Self {
        let (done, rest) = self.parts();
        let shared = |list: &Arc<[Block]>, len| Done {
            list: list.clone(),
            len,
        };
        let (kept, copied, after) = match (&self.done, &self.rest) {
            (Some(d), _) if whole < done.len() => {
                (Some(shared(&d.list, whole)), &[][..], &done[whole..])
            }
            (None, Some(list)) => (Some(shared(list, whole)), &[][..], &rest[whole..]),
            (d, _) => {
                let (before, after) = rest.split_at(whole - done.len());
                (d.clone(), before, after)
            }
        };
        let rest: Vec<Block> = copied.iter().cloned().chain(cut(after)).collect();
        Blocks {
            done: kept,
            rest: (!rest.is_empty()).then(|| rest.into()),
        }
    }
}

impl From<Vec<Block>> for Blocks {
    fn from(blocks: Vec<Block>) -> Self {
        Blocks {
            done: None,
            rest: (!blocks.is_empty()).then(|| blocks.into()),
        }
    }
}

impl<'a> IntoIterator for &'a Blocks {
    type Item = &'a Block;
    type IntoIter = Chain<Iter<'a, Block>, Iter<'a, Block>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Index<usize> for Blocks {
    type Output = Block;

    fn index(&self, i: usize) -> &Block {
        self.get(i).expect("a block of the text")
    }
}

/// `a` and `b` are equal; the same block in memory is not read.
pub(super) fn same_block(a: &Block, b: &Block) -> bool {
    std::ptr::eq(a, b) || a == b
}

impl PartialEq for Blocks {
    fn eq(&self, other: &Self) -> bool {
        let equal = || self.iter().zip(other).all(|(a, b)| same_block(a, b));
        self.same(other) || self.len() == other.len() && equal()
    }
}

impl Eq for Blocks {}

impl PartialEq<[Block]> for Blocks {
    fn eq(&self, other: &[Block]) -> bool {
        self.iter().eq(other)
    }
}

impl<const N: usize> PartialEq<[Block; N]> for Blocks {
    fn eq(&self, other: &[Block; N]) -> bool {
        *self == other[..]
    }
}

impl PartialEq<Vec<Block>> for Blocks {
    fn eq(&self, other: &Vec<Block>) -> bool {
        *self == other[..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Inline;

    fn paras(words: &[&str]) -> Vec<Block> {
        let para = |w: &&str| Block::Paragraph(vec![Inline::plain(*w)]);
        words.iter().map(para).collect()
    }

    fn at(blocks: &Blocks, i: usize) -> *const Block {
        &blocks[i]
    }

    #[test]
    fn a_text_that_grows_keeps_what_is_done_where_it_is() {
        let first = Blocks::default().grown(0, paras(&["a", "b"]), paras(&["c"]));
        assert_eq!(first, paras(&["a", "b", "c"]));
        let next = first.grown(2, vec![], paras(&["c d", "e"]));
        assert_eq!(next, paras(&["a", "b", "c d", "e"]));
        assert_eq!(at(&first, 1), at(&next, 1));
        // One more is done: from then on that one stays where it is too.
        let more = next.grown(2, paras(&["c d"]), paras(&["e"]));
        assert_eq!(more, next);
        assert!(!more.same(&next));
        let last = more.grown(3, vec![], vec![]);
        assert_eq!(last, paras(&["a", "b", "c d"]));
        assert_eq!(at(&more, 2), at(&last, 2));
        assert_eq!(last.get(3), None);
    }

    #[test]
    fn a_cut_text_shares_what_it_has_whole() {
        let words = ["a", "b", "c", "d"];
        let done = Blocks::from(paras(&words));
        let growing = Blocks::default().grown(0, paras(&words[..2]), paras(&words[2..]));
        for blocks in [done, growing] {
            for whole in 0..=4 {
                let cut = blocks.cut_after(whole, |after| {
                    assert_eq!(after.first(), blocks.get(whole));
                    paras(&["x"])
                });
                let mut want = paras(&words[..whole]);
                want.extend(paras(&["x"]));
                assert_eq!(cut, want);
                let shared = whole.min(if blocks.done.is_some() { 2 } else { 4 });
                assert!((0..shared).all(|i| at(&cut, i) == at(&blocks, i)));
            }
        }
    }
}
