//! Parsed Markdown, remembered per message and piece between derives.

use super::*;
use crate::markdown::Cut;

/// More pieces than the chats on screen have: each derive asks for every piece in turn, so with one
/// too many the oldest entry is always the next one asked for, and all are parsed again each time.
const PARSED_MAX_ENTRIES: usize = 16 * 1024;
/// Of source text; least recently used go first.
const PARSED_MAX_BYTES: usize = 8 * 1024 * 1024;

type ParseKey = (NodeId, usize);

const WRITTEN: usize = usize::MAX;

struct ParseEntry {
    streaming: bool,
    /// Of the source, in two parts, before and after `cut`.
    hash: (u64, u64),
    len: usize,
    /// Where the source was in memory when it was last read ([`ParseCache::untouched`]).
    at: usize,
    /// While it streams, what is before this is parsed for good.
    cut: Cut,
    blocks: Blocks,
    seq: u64,
    /// The derive that asked for it last ([`ParseCache::derives`]).
    seen: u64,
}

#[derive(Default)]
struct ParseCache {
    entries: IdMap<ParseKey, ParseEntry>,
    total_bytes: usize,
    seq: u64,
    /// How many derives there were: each ends with a sweep.
    derives: u64,
}

fn hash_of(text: &str) -> u64 {
    use std::hash::Hasher;
    let mut h = rustc_hash::FxHasher::default();
    h.write(text.as_bytes());
    h.finish()
}

impl ParseCache {
    /// For a message that nothing touched since the last derive (`Model::touches`), without reading
    /// the text again; the text has to be where it was, and as long.
    fn untouched(&mut self, key: ParseKey, text: &str, streaming: bool) -> Option<Blocks> {
        let e = self.entries.get_mut(&key)?;
        let same = (e.streaming, e.at, e.len) == (streaming, text.as_ptr() as usize, text.len());
        if !same {
            return None;
        }
        self.seq = self.seq.wrapping_add(1);
        (e.seq, e.seen) = (self.seq, self.derives);
        Some(e.blocks.clone())
    }

    fn get_or_parse(
        &mut self,
        id: NodeId,
        piece: usize,
        text: &str,
        streaming: bool,
        max_entries: usize,
        max_bytes: usize,
    ) -> Blocks {
        let key = (id, piece);
        #[cfg(test)]
        worked(|w| w.read += text.len());
        self.seq = self.seq.wrapping_add(1);
        let (seq, seen) = (self.seq, self.derives);
        let known = (self.entries.get(&key)).filter(|e| {
            let same = |start| hash_of(start) == e.hash.0;
            e.streaming && streaming && text.get(..e.cut.at).is_some_and(same)
        });
        let known = known.map(|e| (e.blocks.clone(), e.cut, e.hash.0));
        let from = known.as_ref().map_or(Cut::default(), |k| k.1);
        let hashed = |cut: Cut| (hash_of(&text[..cut.at]), hash_of(&text[cut.at..]));
        let start = known.as_ref().map_or_else(|| hash_of(""), |k| k.2);
        let hash = (start, hash_of(&text[from.at..]));
        if let Some(e) = self.entries.get_mut(&key)
            && e.streaming == streaming
            && (e.hash, e.len) == (hash, text.len())
            && (!e.blocks.is_empty() || text.is_empty())
        {
            (e.seq, e.seen, e.at) = (seq, seen, text.as_ptr() as usize);
            return e.blocks.clone();
        }
        #[cfg(test)]
        worked(|w| w.parsed += text.len() - from.at);
        let (blocks, cut) = if streaming {
            markdown::parse_on(text, known.as_ref().map(|(b, c, _)| (b, *c)))
        } else {
            let read = match piece {
                WRITTEN => markdown::written(text),
                _ => markdown::parse(text, false),
            };
            (read.into(), Cut::default())
        };
        let entry = ParseEntry {
            streaming,
            hash: if cut == from { hash } else { hashed(cut) },
            len: text.len(),
            at: text.as_ptr() as usize,
            cut,
            blocks: blocks.clone(),
            seq,
            seen,
        };
        let old = self.entries.insert(key, entry).map_or(0, |e| e.len);
        self.total_bytes = self.total_bytes.saturating_sub(old) + text.len();
        self.evict(max_entries, max_bytes, key);
        blocks
    }

    fn evict(&mut self, max_entries: usize, max_bytes: usize, keep: ParseKey) {
        while self.entries.len() > 1
            && (self.entries.len() > max_entries || self.total_bytes > max_bytes)
        {
            let victim = self
                .entries
                .iter()
                .filter(|&(&k, _)| k != keep)
                .min_by_key(|(_, e)| e.seq)
                .map(|(&k, _)| k);
            let Some(k) = victim else {
                break;
            };
            if let Some(old) = self.entries.remove(&k) {
                self.total_bytes = self.total_bytes.saturating_sub(old.len);
            }
        }
    }

    /// Drop every entry not asked for since the last sweep (cleared epochs, closed chats, deleted
    /// nodes, switched projects).
    fn sweep(&mut self) {
        let now = self.derives;
        self.derives += 1;
        let mut bytes = 0usize;
        self.entries.retain(|_, e| {
            let keep = e.seen == now;
            if keep {
                bytes += e.len;
            }
            keep
        });
        self.total_bytes = bytes;
        if self.entries.is_empty() {
            self.entries.shrink_to_fit();
        }
    }
}

thread_local! {
    static PARSED: std::cell::RefCell<ParseCache> = Default::default();
}

pub(super) fn written_by_you(id: NodeId, text: &str, untouched: bool) -> Blocks {
    parsed(id, WRITTEN, text, false, untouched)
}

/// A streaming reply parses only the end of its last piece on each delta ([`Cut`]). `untouched`:
/// nothing changed the message since the last derive ([`Ctx::untouched`]).
pub(super) fn parsed(
    id: NodeId,
    piece: usize,
    text: &str,
    streaming: bool,
    untouched: bool,
) -> Blocks {
    PARSED.with(|c| {
        let c = &mut *c.borrow_mut();
        let kept = untouched.then(|| c.untouched((id, piece), text, streaming));
        if let Some(blocks) = kept.flatten() {
            return blocks;
        }
        c.get_or_parse(
            id,
            piece,
            text,
            streaming,
            PARSED_MAX_ENTRIES,
            PARSED_MAX_BYTES,
        )
    })
}

pub(super) fn sweep_parsed() {
    PARSED.with(|c| c.borrow_mut().sweep());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cache_replaces_streaming_entry_sweeps_unvisited_and_bounds_by_entries_and_bytes() {
        let mut c = ParseCache::default();
        let a = c.get_or_parse(1, 0, "hello **world", true, 16, 1024);
        assert_eq!(c.entries.len(), 1);
        let b = c.get_or_parse(1, 0, "hello **world", false, 16, 1024);
        assert_eq!(c.entries.len(), 1);
        assert_ne!(
            a, b,
            "streaming=true auto-closes **, streaming=false keeps literal"
        );
        // Same key & text returns the exact same allocation.
        let b2 = c.get_or_parse(1, 0, "hello **world", false, 16, 1024);
        assert!(b.same(&b2));

        c.get_or_parse(2, 0, "second reply", false, 16, 1024);
        c.sweep();
        assert_eq!(c.entries.len(), 2);
        c.get_or_parse(2, 0, "second reply", false, 16, 1024);
        c.sweep();
        assert_eq!(c.entries.len(), 1);
        assert!(c.entries.contains_key(&(2, 0)));
        assert_eq!(c.total_bytes, "second reply".len());
        c.sweep();
        assert!(c.entries.is_empty());
        assert_eq!(c.total_bytes, 0);

        for id in 1..=5 {
            c.get_or_parse(id, 0, "short", false, 3, 1024);
        }
        assert_eq!(c.entries.len(), 3);
        assert!(!c.entries.contains_key(&(1, 0)) && !c.entries.contains_key(&(2, 0)));
        assert!(c.entries.contains_key(&(5, 0)));

        let mut by_bytes = ParseCache::default();
        let chunk = "x".repeat(60);
        for id in 1..=4 {
            by_bytes.get_or_parse(id, 0, &chunk, false, 100, 120);
        }
        assert!(by_bytes.total_bytes <= 120);
        assert_eq!(by_bytes.entries.len(), 2);
        assert!(by_bytes.entries.contains_key(&(4, 0)));
    }

    #[test]
    fn a_reply_on_its_way_is_parsed_from_its_last_blocks_on() {
        let part = "Some *words* of it.\n\n- one\n- two\n\n```rust\nfn a() {}\n```\n\n";
        let mut c = ParseCache::default();
        let mut text = part.repeat(800);
        c.get_or_parse(1, 0, &text, true, 16, PARSED_MAX_BYTES);
        for word in [
            "And",
            " more",
            " words\n",
            "\nA **new",
            " one**",
            "\n\n# Head",
        ] {
            text.push_str(word);
            WORK.take();
            let got = c.get_or_parse(1, 0, &text, true, 16, PARSED_MAX_BYTES);
            assert!(WORK.take().parsed < 2 * part.len(), "{word:?}");
            assert_eq!(got, markdown::parse(&text, true));
        }
        let other = text.replacen("Some", "Same", 1);
        let got = c.get_or_parse(1, 0, &other, true, 16, PARSED_MAX_BYTES);
        assert_eq!(got, markdown::parse(&other, true));
        let done = c.get_or_parse(1, 0, &other, false, 16, PARSED_MAX_BYTES);
        assert_eq!(done, markdown::parse(&other, false));
    }

    #[test]
    fn an_untouched_text_is_not_read_again() {
        let mut text = String::with_capacity(64);
        text.push_str("a *reply*");
        let read = |text: &str, streaming, untouched| {
            WORK.take();
            let got = parsed(1, 0, text, streaming, untouched);
            assert_eq!(got, markdown::parse(text, streaming));
            WORK.take().read
        };
        assert_eq!(read(&text, false, true), text.len(), "never seen");
        assert_eq!(read(&text, false, true), 0);
        assert_eq!(read(&text, false, false), text.len(), "it may have changed");
        assert_eq!(read(&text, true, true), text.len());
        text.push_str(" goes on");
        assert_eq!(read(&text, true, true), text.len());
        assert_eq!(read(&text.clone(), true, true), text.len());
        sweep_parsed();
        sweep_parsed();
    }

    #[test]
    fn a_long_chat_is_not_parsed_again_on_each_derive() {
        let derive = || -> Vec<Blocks> {
            let all = (1..=2000).map(|id| parsed(id, 0, "a *reply*", false, false));
            let all = all.collect();
            sweep_parsed();
            all
        };
        let (first, second) = (derive(), derive());
        let kept = |(a, b): (&Blocks, &Blocks)| a.same(b);
        assert!(first.iter().zip(&second).all(kept));
    }

    #[test]
    fn a_parsed_reply_has_no_copy_of_its_source_and_no_spare_room() {
        let text = "A plain paragraph of some length, as most of a reply is, over a line or two. \
                    It has a second sentence.\n\n- one item of a list\n- another item\n\n"
            .repeat(20);
        let mut c = ParseCache::default();
        let (_, bytes) = crate::app::allocs::held(|| {
            for id in 0..100 {
                c.get_or_parse(id, 0, &text, false, PARSED_MAX_ENTRIES, PARSED_MAX_BYTES);
            }
        });
        let each = bytes as f32 / 100. / text.len() as f32;
        assert!(each < 4.5, "{each} times its text");
    }
}
